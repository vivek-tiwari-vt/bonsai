//! The active layer owns the recovery catalog. Changing .head publishes the
//! new workspace and its catalog in the same rename. Agent sessions hide /run.
use super::{ROOT, active, layer, lower_dirs, mount_view, validate};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Error, Write};
use std::os::fd::AsRawFd;

const PERSISTENT: &str = "/run/agentos/persistent";
pub const HEAD: &str = "/run/agentos/layers/.head";

fn directory(parent: &str) -> io::Result<()> {
    if !fs::symlink_metadata(parent)?.is_dir() {
        return Err(Error::other("invalid workspace directory"));
    }
    Ok(())
}

fn views() -> io::Result<BTreeMap<String, String>> {
    let mut entries = BTreeMap::new();
    for entry in fs::read_dir(format!("{ROOT}/views"))? {
        let id = entry?
            .file_name()
            .into_string()
            .map_err(|_| Error::other("invalid layer ID"))?;
        let sealed = format!("{ROOT}/sealed/{id}");
        if fs::exists(&sealed)? {
            entries.insert(id, fs::read_to_string(sealed)?);
        } else {
            entries.insert(id, ".".to_owned());
        }
    }
    Ok(entries)
}

/// Return operator-visible IDs without reading agent-controlled files.
pub fn list() -> io::Result<serde_json::Value> {
    let (_lock, _) = super::session(None)?;
    let current = active()?;
    let mut branches = Vec::new();
    let mut snapshots = BTreeMap::new();
    for (id, label) in views()? {
        if label != "." {
            snapshots.insert(label, id);
        } else if id != current {
            branches.push(id);
        }
    }
    Ok(
        serde_json::json!({"active":current, "branches":branches, "snapshots":snapshots,
        "persistent":fs::exists(PERSISTENT)?}),
    )
}

/// Flush edits without creating a checkpoint. The operator holds the exclusive lease.
pub fn sync() -> io::Result<()> {
    if !fs::exists(PERSISTENT)? {
        return Err(Error::other("no persistent workspace attached"));
    }
    flush_disk(&File::open(format!("{ROOT}/layers"))?)
}

fn flush_disk(file: &File) -> io::Result<()> {
    // SAFETY: the descriptor is on the layer volume, not the surrounding tmpfs.
    if unsafe { libc::syncfs(file.as_raw_fd()) } != 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
}

/// Record precisely the live mounts. An interrupted creation or retirement
/// can leave stray layer directories, which must never become usable branches.
pub fn save(current: &str, retired: Option<&str>) -> io::Result<()> {
    if !fs::exists(PERSISTENT)? {
        return Ok(());
    }
    let dir = layer(current);
    let temp = format!("{dir}/.pending");
    let mut file = File::create(&temp)?;
    writeln!(file, "bonsai-v1")?;
    for (id, label) in views()? {
        if retired != Some(id.as_str()) {
            writeln!(file, "{id} {label}")?;
        }
    }
    writeln!(file, "end")?;
    flush_disk(&file)?;
    fs::rename(&temp, format!("{dir}/catalog"))
}

/// Call after publication, before retiring any live data. A failed sync
/// leaves the new state visible, so callers must never undo the publication.
pub fn flush() -> io::Result<()> {
    if fs::exists(PERSISTENT)? {
        File::open(layer(&active()?))?.sync_all()?;
        File::open(format!("{ROOT}/layers"))?.sync_all()?;
    }
    Ok(())
}

fn catalog(text: &str, current: &str) -> io::Result<BTreeMap<String, String>> {
    let mut entries = text
        .strip_suffix("end\n")
        .ok_or_else(|| Error::other("incomplete workspace catalog"))?
        .lines();
    if entries.next() != Some("bonsai-v1") {
        return Err(Error::other("unsupported workspace format"));
    }
    let mut layers = BTreeMap::new();
    for entry in entries {
        let (id, label) = entry
            .split_once(' ')
            .ok_or_else(|| Error::other("invalid catalog entry"))?;
        validate(id)?;
        if label != "." {
            validate(label)?;
        }
        if layers.insert(id.to_owned(), label.to_owned()).is_some() {
            return Err(Error::other("duplicate layer"));
        }
    }
    if layers.get(current).map(String::as_str) != Some(".") {
        return Err(Error::other("workspace has no active writable layer"));
    }
    Ok(layers)
}

/// Recreate mounts and the volatile checkpoint index, never control sockets.
pub fn restore() -> io::Result<bool> {
    File::create(PERSISTENT)?;
    if fs::read_link(HEAD)?.as_os_str() == "bonsai-v1-new" {
        return Ok(false);
    }
    let current = active()?;
    let entries = catalog(
        &fs::read_to_string(format!("{}/catalog", layer(&current)))?,
        &current,
    )?;
    for (id, label) in &entries {
        let dir = layer(id);
        for path in [&dir, &format!("{dir}/upper"), &format!("{dir}/work")] {
            directory(path)?;
        }
        let parent = fs::read_to_string(format!("{dir}/parent"))?;
        if !parent.is_empty() && !entries.get(&parent).is_some_and(|value| value != ".") {
            return Err(Error::other("missing sealed parent"));
        }
        let lower = lower_dirs(&parent)?;
        let sealed = label != ".";
        if sealed {
            File::create_new(format!("{ROOT}/snapshots/{label}"))?.write_all(id.as_bytes())?;
            fs::write(format!("{ROOT}/sealed/{id}"), label)?;
        }
        mount_view(id, &lower, sealed)?;
    }
    Ok(true)
}

#[test]
fn malformed_catalog_is_never_reinitialized() {
    assert!(catalog("bonsai-v1\nx .\ny saved\nend\n", "x").is_ok());
    assert!(catalog("bonsai-v1\nx .\n", "x").is_err());
    for invalid in [
        "",
        "bonsai-v2\nx .",
        "bonsai-v1\ny .",
        "bonsai-v1\nx sealed",
        "bonsai-v1\nx .\nx .",
        "bonsai-v1\nx .\n../xx saved",
        "bonsai-v1\nx .\ny ../../label",
    ] {
        assert!(catalog(&format!("{invalid}\nend\n"), "x").is_err());
    }
}
