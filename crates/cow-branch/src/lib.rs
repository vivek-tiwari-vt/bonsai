//! Guest-local OverlayFS checkpoints. All state is volatile and lives in /run.
mod diff;
pub use diff::diff;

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
    let path = fs::read_link(format!("{ROOT}/current"))?;
    path.file_name()
        .and_then(|s| s.to_str())
        .map(String::from)
        .ok_or_else(|| Error::other("invalid active view"))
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

fn create(parent: &str, index: usize) -> io::Result<String> {
    let id = format!("b{}-{index}", process::id());
    let dir = layer(&id);
    // Flatten the lower path list to avoid the kernel's nested overlay mount depth limit.
    let lower = if parent.is_empty() {
        String::from("/base")
    } else {
        let base = layer(parent);
        format!(
            "{base}/upper:{}",
            fs::read_to_string(format!("{base}/lower"))?
        )
    };
    fs::create_dir(&dir)?;
    let setup = || -> io::Result<()> {
        fs::write(format!("{dir}/lower"), &lower)?;
        fs::write(format!("{dir}/parent"), parent)?;
        fs::create_dir(format!("{dir}/upper"))?;
        chown(format!("{dir}/upper"), Some(1000), Some(1000))?;
        fs::create_dir(format!("{dir}/work"))?;
        fs::create_dir(view(&id))?;
        overlay(
            &id,
            0,
            &format!("lowerdir={lower},upperdir={dir}/upper,workdir={dir}/work,index=off"),
        )
    };
    if let Err(error) = setup() {
        let _ = fs::remove_dir(view(&id));
        let _ = fs::remove_dir_all(dir);
        return Err(error);
    }
    Ok(id)
}

fn publish(id: &str) -> io::Result<()> {
    let next = format!("{ROOT}/next");
    symlink(view(id), &next)?;
    fs::rename(&next, format!("{ROOT}/current")).inspect_err(|_| {
        let _ = fs::remove_file(next);
    })
}

pub fn init() -> io::Result<()> {
    for sub in ["layers", "views", "snapshots"] {
        fs::create_dir_all(format!("{ROOT}/{sub}"))?;
    }
    fs::set_permissions(format!("{ROOT}/layers"), fs::Permissions::from_mode(0o700))?;
    publish(&create("", 0)?)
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
    let sealed = format!("{}/sealed", layer(&old));
    overlay(&old, libc::MS_REMOUNT | libc::MS_RDONLY, "")?;
    let switch = || -> io::Result<()> {
        fs::write(&sealed, label)?;
        fs::write(&path, &old)?;
        let new = create(&old, 0)?;
        publish(&new).inspect_err(|_| {
            let _ = destroy(&new);
        })
    };
    if let Err(error) = switch() {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(sealed);
        overlay(&old, libc::MS_REMOUNT, "")?;
        return Err(error);
    }
    Ok(())
}

pub fn spawn(label: &str, count: usize) -> io::Result<Vec<String>> {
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

fn check_branch(id: &str) -> io::Result<()> {
    validate(id)?;
    let dir = layer(id);
    if active()? == id || !fs::exists(&dir)? || fs::exists(format!("{dir}/sealed"))? {
        return Err(Error::other("expected an uncommitted writable branch"));
    }
    Ok(())
}

pub fn discard(id: &str) -> io::Result<()> {
    check_branch(id)?;
    destroy(id)
}

pub fn commit(id: &str) -> io::Result<()> {
    check_branch(id)?;
    let old = active()?;
    publish(id)?;
    // Publication is atomic. A cleanup error must not cause the operator to retry a commit.
    if let Err(error) = destroy(&old) {
        eprintln!("retired {old} needs cleanup: {error}");
    }
    Ok(())
}

pub fn rollback(label: &str) -> io::Result<()> {
    let id = &spawn(label, 1)?[0];
    commit(id).inspect_err(|_| {
        let _ = discard(id);
    })
}
