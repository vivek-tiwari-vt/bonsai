//! A full Firecracker state and RAM pair per label. Only the host touches this store.
use super::{Layout, config, execute, identity, immutable_root, load};
use serde_json::{Value, json};
use std::fs::{self, DirBuilder, File};
use std::io::{Error, Result, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

fn private(dir: &Path) -> Result<()> {
    unsafe extern "C" {
        safe fn geteuid() -> u32;
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir()
        || meta.uid() != geteuid()
        || meta.mode() & 0o7777 != 0o700
        || dir.canonicalize()?.as_os_str() != dir.as_os_str()
    {
        return Err(Error::other(
            "use a canonical 0700 directory owned by the operator",
        ));
    }
    Ok(())
}

fn valid(label: &str) -> bool {
    (1..=64).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn paths(store: &str, label: &str) -> Result<String> {
    private(Path::new(store))?;
    if !valid(label) {
        return Err(Error::other("invalid checkpoint label"));
    }
    Ok(format!("{store}/{label}"))
}

fn artifact(path: &str) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.len() == 0 || m.nlink() != 1 || m.mode() & 0o7777 != 0o400 {
        return Err(Error::other(
            "expected a nonempty private read-only snapshot file",
        ));
    }
    Ok(m)
}

fn digest(path: &str) -> Result<String> {
    let result = Command::new("sha256sum")
        .stdin(File::open(path)?)
        .output()?;
    let stdout = String::from_utf8(result.stdout).map_err(Error::other)?;
    let hash = stdout.split_ascii_whitespace().next().unwrap_or_default();
    if !result.status.success() || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Error::other("could not hash snapshot input"));
    }
    Ok(hash.to_owned())
}

fn manifest(root: &str, dir: &str, label: &str) -> Result<Value> {
    let state = format!("{dir}/state");
    let ram = format!("{dir}/ram");
    let before = || {
        Ok::<_, Error>((
            immutable_root(root)?,
            identity(&artifact(&state)?),
            identity(&artifact(&ram)?),
        ))
    };
    let original = before()?;
    let data = json!({"version":1, "label":label, "root":root, "root_sha256":digest(root)?,
        "state_sha256":digest(&state)?, "ram_sha256":digest(&ram)?});
    if before()? != original {
        return Err(Error::other("snapshot changed during verification"));
    }
    Ok(data)
}

fn machine(layout: &Layout) -> Value {
    json!({"drive":layout.drive_id,"cpus":layout.cpus,"bytes":layout.ram_bytes})
}

pub(super) fn checkpoint(socket: &str, root: &str, store: &str, label: &str) -> Result<()> {
    let dir = paths(store, label)?;
    let disk = immutable_root(root)?;
    let pending = format!("{store}/.pending-{label}");
    if !matches!(fs::symlink_metadata(&dir),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
        return Err(Error::other("checkpoint path already occupied"));
    }
    let expected = config(socket, root, true)?;
    DirBuilder::new().mode(0o700).create(&pending)?;
    let state = format!("{pending}/state");
    let ram = format!("{pending}/ram");
    // A failed API call may still be writing. Keep the private staging directory for recovery.
    execute(&[socket, "full", &state, &ram])?;
    for path in [&state, &ram] {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(Error::other("unexpected snapshot file type"));
        }
        let file = File::open(path)?;
        file.set_permissions(fs::Permissions::from_mode(0o400))?;
        file.sync_all()?;
    }
    if artifact(&ram)?.len() != expected.ram_bytes {
        return Err(Error::other("snapshot memory length mismatch"));
    }
    let record = json!({"files":manifest(root,&pending,label)?, "machine":machine(&expected)});
    let mut file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o400)
        .open(format!("{pending}/manifest.json"))?;
    file.write_all(record.to_string().as_bytes())?;
    file.sync_all()?;
    File::open(&pending)?.sync_all()?;
    if disk != immutable_root(root)? {
        return Err(Error::other("root changed during capture"));
    }
    fs::rename(&pending, &dir)?;
    File::open(store)?.sync_all()?;
    println!("{}", json!({"checkpoint":label,"paused":socket}));
    Ok(())
}

pub(super) fn rewind(socket: &str, root: &str, store: &str, label: &str) -> Result<()> {
    let dir = paths(store, label)?;
    private(Path::new(&dir))?;
    let path = format!("{dir}/manifest.json");
    if artifact(&path)?.len() > 16384 {
        return Err(Error::other("oversized checkpoint manifest"));
    }
    let record: Value = serde_json::from_slice(&fs::read(path)?)?;
    let state = format!("{dir}/state");
    let ram = format!("{dir}/ram");
    let disk = immutable_root(root)?;
    let snapshot = identity(&artifact(&state)?);
    let memory = artifact(&ram)?;
    if record["machine"]["bytes"] != memory.len() || record["files"] != manifest(root, &dir, label)?
    {
        return Err(Error::other("checkpoint or backing image mismatch"));
    }
    load(socket, &state, &ram, false)?;
    if machine(&config(socket, root, true)?) != record["machine"]
        || disk != immutable_root(root)?
        || snapshot != identity(&artifact(&state)?)
        || identity(&memory) != identity(&artifact(&ram)?)
    {
        return Err(Error::other(
            "restored VM or files changed, target left paused",
        ));
    }
    execute(&[socket, "resume"])?;
    println!("{}", json!({"checkpoint":label,"running":socket}));
    Ok(())
}

pub(super) fn list(store: &str) -> Result<()> {
    private(Path::new(store))?;
    let mut labels = Vec::new();
    for entry in fs::read_dir(store)? {
        let entry = entry?;
        if let Some(label) = entry.file_name().to_str().filter(|s| valid(s)) {
            private(&entry.path())?;
            artifact(&format!("{store}/{label}/manifest.json"))?;
            labels.push(label.to_owned());
        }
    }
    labels.sort();
    println!("{}", json!({"checkpoints":labels}));
    Ok(())
}
