//! Guest-local OverlayFS checkpoints with an optional dedicated layer volume.
mod diff;
mod storage;
pub use diff::{diff, summary};
pub use storage::{list, sync};

use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Error};
use std::os::unix::fs::{PermissionsExt, chown, symlink};
use std::process;

const ROOT: &str = "/run/agentos";
const FLAGS: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV;

fn layer(id: &str) -> String {
    format!("{ROOT}/layers/{id}")
}
fn view(id: &str) -> String {
    format!("{ROOT}/views/{id}")
}

fn validate(id: &str) -> io::Result<()> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(Error::other(
            "expected 1-64 letters, digits, underscores or hyphens",
        ));
    }
    Ok(())
}

fn active() -> io::Result<String> {
    let path = fs::read_link(storage::HEAD)?;
    let id = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| Error::other("invalid active view"))?;
    validate(id)?;
    if path != std::path::Path::new(&view(id)) {
        return Err(Error::other("invalid active view target"));
    }
    Ok(id.to_owned())
}

fn overlay(id: &str, extra: libc::c_ulong, options: &str) -> io::Result<()> {
    let target = CString::new(view(id))?;
    let data = CString::new(options)?;
    // SAFETY: all pointers reference live C strings until mount returns.
    let rc = unsafe {
        libc::mount(
            c"overlay".as_ptr(),
            target.as_ptr(),
            c"overlay".as_ptr(),
            FLAGS | extra,
            data.as_ptr().cast(),
        )
    };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

fn destroy(id: &str) -> io::Result<()> {
    let target = CString::new(view(id))?;
    // SAFETY: the view path is NUL terminated. Existing shell working directories may pin it.
    if unsafe { libc::umount2(target.as_ptr(), libc::MNT_DETACH) } != 0 {
        return Err(Error::last_os_error());
    }
    fs::remove_dir(view(id))?;
    fs::remove_dir_all(layer(id))
}

// Reconstruct only from validated IDs, never from stored mount options.
fn lower_dirs(parent: &str) -> io::Result<String> {
    let mut lower = String::new();
    let mut id = parent.to_owned();
    while !id.is_empty() {
        validate(&id)?;
        let base = layer(&id);
        lower.push_str(&format!("{base}/upper:"));
        if lower.len() > 4096 {
            return Err(Error::other("checkpoint ancestry too deep"));
        }
        id = fs::read_to_string(format!("{base}/parent"))?;
    }
    lower.push_str("/base");
    Ok(lower)
}

fn mount_view(id: &str, lower: &str, sealed: bool) -> io::Result<()> {
    let dir = layer(id);
    fs::create_dir(view(id))?;
    overlay(
        id,
        if sealed { libc::MS_RDONLY } else { 0 },
        &format!("lowerdir={lower},upperdir={dir}/upper,workdir={dir}/work,index=off"),
    )
}

fn create(parent: &str, index: usize) -> io::Result<String> {
    let lower = lower_dirs(parent)?;
    // PIDs repeat after a reboot. Claim a fresh directory before using the ID.
    let stem = format!("b{}-{index}", process::id());
    let mut id = stem.clone();
    let mut suffix = 0u64;
    loop {
        match fs::create_dir(layer(&id)) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                suffix += 1;
                id = format!("{stem}-{suffix}");
            }
            Err(e) => return Err(e),
        }
    }
    let dir = layer(&id);
    let setup = || -> io::Result<()> {
        fs::write(format!("{dir}/parent"), parent)?;
        fs::create_dir(format!("{dir}/upper"))?;
        chown(format!("{dir}/upper"), Some(1000), Some(1000))?;
        fs::create_dir(format!("{dir}/work"))?;
        mount_view(&id, &lower, false)
    };
    if let Err(error) = setup() {
        let _ = fs::remove_dir(view(&id));
        let _ = fs::remove_dir_all(dir);
        return Err(error);
    }
    Ok(id)
}

fn publish(id: &str, retired: Option<&str>) -> io::Result<()> {
    storage::save(id, retired)?;
    let next = format!("{ROOT}/layers/.next");
    if let Err(error) = fs::remove_file(&next) {
        if error.kind() != io::ErrorKind::NotFound {
            return Err(error);
        }
    }
    symlink(view(id), &next)?;
    fs::rename(&next, storage::HEAD).inspect_err(|_| {
        let _ = fs::remove_file(next);
    })
}

pub fn init(persistent: bool) -> io::Result<()> {
    for sub in ["layers", "views", "snapshots", "sealed"] {
        fs::create_dir_all(format!("{ROOT}/{sub}"))?;
    }
    fs::set_permissions(format!("{ROOT}/layers"), fs::Permissions::from_mode(0o700))?;
    symlink(storage::HEAD, format!("{ROOT}/current"))?;
    if persistent && storage::restore()? {
        return Ok(());
    }
    publish(&create("", 0)?, None)?;
    storage::flush()
}

/// Serialize metadata changes. Branch file writes remain independent.
pub fn lock() -> io::Result<File> {
    let lock = File::open(format!("{ROOT}/layers"))?;
    lock.try_lock().map_err(Error::other)?;
    Ok(lock)
}

/// Pin the chosen view while the child namespace uses it. Sessions may run concurrently.
pub fn session(id: Option<&str>) -> io::Result<(File, String)> {
    let lock = File::open(format!("{ROOT}/layers"))?;
    lock.lock_shared()?;
    let path = match id {
        Some(id) => {
            check_branch(id)?;
            view(id)
        }
        None => view(&active()?),
    };
    Ok((lock, path))
}

pub fn checkpoint(label: &str) -> io::Result<()> {
    validate(label)?;
    let path = format!("{ROOT}/snapshots/{label}");
    if fs::exists(&path)? {
        return Err(Error::other("snapshot already exists"));
    }
    let old = active()?;
    let sealed = format!("{ROOT}/sealed/{old}");
    overlay(&old, libc::MS_REMOUNT | libc::MS_RDONLY, "")?;
    let switch = || -> io::Result<()> {
        fs::write(&sealed, label)?;
        fs::write(&path, &old)?;
        let new = create(&old, 0)?;
        publish(&new, None).inspect_err(|_| {
            let _ = destroy(&new);
        })
    };
    if let Err(error) = switch() {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(sealed);
        overlay(&old, libc::MS_REMOUNT, "")?;
        return Err(error);
    }
    storage::flush()
}

fn spawn_layers(label: &str, count: usize) -> io::Result<Vec<String>> {
    validate(label)?;
    if !(1..=128).contains(&count) {
        return Err(Error::other("count must be 1..128"));
    }
    let base = fs::read_to_string(format!("{ROOT}/snapshots/{label}"))?;
    let mut ids = Vec::new();
    for index in 0..count {
        match create(&base, index) {
            Ok(id) => ids.push(id),
            Err(error) => {
                for id in &ids {
                    let _ = destroy(id);
                }
                return Err(error);
            }
        }
    }
    Ok(ids)
}

pub fn spawn(label: &str, count: usize) -> io::Result<Vec<String>> {
    let current = active()?;
    let ids = spawn_layers(label, count)?;
    storage::save(&current, None).inspect_err(|_| {
        for id in &ids {
            let _ = destroy(id);
        }
    })?;
    storage::flush()?;
    Ok(ids)
}

fn check_branch(id: &str) -> io::Result<()> {
    validate(id)?;
    if active()? == id || !fs::exists(view(id))? || fs::exists(format!("{ROOT}/sealed/{id}"))? {
        return Err(Error::other("expected an uncommitted writable branch"));
    }
    Ok(())
}

pub fn discard(id: &str) -> io::Result<()> {
    check_branch(id)?;
    storage::save(&active()?, Some(id))?;
    storage::flush()?;
    destroy(id)
}

pub fn commit(id: &str) -> io::Result<()> {
    check_branch(id)?;
    let old = active()?;
    publish(id, Some(&old))?;
    storage::flush()?;
    // Publication is atomic. A cleanup error must not cause the operator to retry a commit.
    if let Err(error) = destroy(&old) {
        eprintln!("retired {old} needs cleanup: {error}");
    }
    Ok(())
}

pub fn rollback(label: &str) -> io::Result<()> {
    let id = &spawn_layers(label, 1)?[0];
    commit(id).inspect_err(|_| {
        if active().is_ok_and(|current| current != *id) {
            let _ = destroy(id);
        }
    })
}
