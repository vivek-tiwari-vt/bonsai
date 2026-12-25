//! Run as the session UID. Pin each directory to avoid symlink races during writes.
mod context;
mod index;
pub use worker::{release_index, reusing};
mod worker;
use crate::{Result, required};
use serde_json::{Value, json};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Error, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};

const LIMIT: u64 = 32768;
const PACKAGES: &CStr = c".bonsai-packages.json";
const MAX_PACKAGES: usize = 16;

fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 48
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(Error::other("invalid package name"));
    }
    Ok(())
}

fn packages(root: &File) -> Result<Vec<String>> {
    let raw = match open(root, PACKAGES, libc::O_RDONLY) {
        Ok(file) => read(&file)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let names: Vec<String> = serde_json::from_str(&raw)?;
    if names.len() > MAX_PACKAGES {
        return Err(Error::other("too many packages"));
    }
    for name in &names {
        check_name(name)?;
    }
    Ok(names)
}

fn bin_dir(root: &File, name: &str) -> Result<()> {
    check_name(name)?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY;
    let tools = open(root, c"tools", flags)?;
    let tool = open(&tools, &CString::new(name)?, flags)?;
    open(&tool, c"bin", flags)?;
    Ok(())
}

pub(crate) fn session_path(root: &Path) -> String {
    // Malformed manifests must not disable recovery tools or inject absolute search paths.
    let mut path = String::from("/bin:/usr/bin");
    let Ok(dir) = File::open(root) else {
        return path;
    };
    if let Ok(names) = packages(&dir) {
        for name in names {
            if bin_dir(&dir, &name).is_ok() {
                path.push_str(&format!(":/workspace/tools/{name}/bin"));
            }
        }
    }
    path
}

fn package_tool(root: &Path, op: &str, args: &Value) -> Result<Value> {
    let dir = File::open(root)?;
    // Keep concurrent manifest updates serialized across separate agentd sessions.
    // SAFETY: the directory fd remains open until after the atomic rename.
    if op != "sys.pkg.list"
        && unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0
    {
        return Err(Error::last_os_error());
    }
    let mut names = packages(&dir)?;
    if op != "sys.pkg.list" {
        let name = required(args, "name")?;
        check_name(name)?;
        match op {
            "sys.pkg.attach" => {
                bin_dir(&dir, name)?;
                if !names.iter().any(|n| n == name) {
                    if names.len() == MAX_PACKAGES {
                        return Err(Error::other("package limit reached"));
                    }
                    names.push(name.to_owned());
                }
            }
            "sys.pkg.detach" => names.retain(|n| n != name),
            _ => return Err(Error::other("unsupported package tool")),
        }
        replace(&dir, PACKAGES, &serde_json::to_vec(&names)?, 0o600)?;
    }
    Ok(json!({"packages":names}))
}

fn open(parent: &File, name: &CStr, flags: i32) -> Result<File> {
    // SAFETY: parent is open and name is NUL-terminated. The returned fd is uniquely owned.
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn parent_dir(root: &Path, path: &Path) -> Result<File> {
    let mut dir = File::open(root)?;
    for part in path.components() {
        let Component::Normal(part) = part else {
            return Err(Error::other("expected relative workspace file"));
        };
        let name = CString::new(part.as_encoded_bytes())?;
        dir = open(&dir, &name, libc::O_RDONLY | libc::O_DIRECTORY)?;
    }
    Ok(dir)
}

fn split(path: &str) -> Result<(&Path, &[u8])> {
    // Keep the separator so even "/leaf" goes through root-component rejection.
    let (parent, leaf) = path.split_at(path.rfind('/').map_or(0, |i| i + 1));
    if !matches!(leaf, "" | "." | "..") {
        return Ok((Path::new(parent), leaf.as_bytes()));
    }
    let path = Path::new(path);
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(leaf)) => Ok((dir, leaf.as_encoded_bytes())),
        _ => Err(Error::other("expected relative workspace file")),
    }
}

fn resolve(root: &Path, path: &str) -> Result<(File, CString)> {
    let (dir, leaf) = split(path)?;
    Ok((parent_dir(root, dir)?, CString::new(leaf)?))
}

fn read(mut file: &File) -> Result<String> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(Error::other("expected regular file"));
    }
    // Request one extra byte to detect growth without a separate EOF read
    // for stable files. Short reads and changing lengths still use the cap.
    let mut bytes = vec![0; meta.len().min(LIMIT) as usize + 1];
    let n = match file.read(&mut bytes) {
        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => 0,
        result => result?,
    };
    bytes.truncate(n);
    if n as u64 != meta.len() {
        file.take(LIMIT + 1 - n as u64).read_to_end(&mut bytes)?;
    }
    if bytes.len() as u64 > LIMIT {
        return Err(Error::other("file exceeds 32 KiB"));
    }
    String::from_utf8(bytes).map_err(Error::other)
}

fn chunk(file: &File, args: &Value) -> Result<Value> {
    let offset = args["offset"].as_u64().unwrap_or(0);
    let limit = args["chunk_bytes"].as_u64().unwrap_or(LIMIT);
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(Error::other("expected regular file"));
    }
    let size = meta.len();
    if offset > size || !(4..=LIMIT).contains(&limit) {
        return Err(Error::other("invalid byte offset or chunk size"));
    }
    let mut bytes = vec![0; (size - offset).min(limit) as usize];
    file.read_exact_at(&mut bytes, offset)?;
    // A split code point belongs to the next page. Reject actual bad UTF-8
    // and offsets into continuation bytes instead of silently replacing text.
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(e) if e.error_len().is_none() && offset + (bytes.len() as u64) < size => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).map_err(Error::other)?
        }
        Err(e) => return Err(Error::other(e)),
    };
    let next = offset + text.len() as u64;
    Ok(json!({"content":text, "file_bytes":size, "next_offset":(next < size).then_some(next)}))
}

fn write(parent: &File, leaf: &CStr, bytes: &[u8]) -> Result<()> {
    let mode = match open(parent, leaf, libc::O_RDONLY) {
        Ok(file) => {
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Err(Error::other("expected regular file"));
            }
            meta.permissions().mode()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return create(parent, leaf, bytes),
        Err(e) => return Err(e),
    };
    replace(parent, leaf, bytes, mode)
}

fn create(parent: &File, leaf: &CStr, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 > LIMIT {
        return Err(Error::other("write exceeds 32 KiB"));
    }
    // Avoid the temporary directory entry, chmod and rename for new files.
    // open() requests 0600. linkat never replaces a concurrent creator.
    let mut file = match open(parent, c".", libc::O_WRONLY | libc::O_TMPFILE) {
        Ok(file) => file,
        Err(err)
            if matches!(
                err.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL)
            ) =>
        {
            return replace(parent, leaf, bytes, 0o600);
        }
        Err(err) => return Err(err),
    };
    file.write_all(bytes)?;
    file.sync_all()?;
    // SAFETY: both descriptors and the pinned leaf remain live.
    let rc = unsafe {
        libc::linkat(
            file.as_raw_fd(),
            c"".as_ptr(),
            parent.as_raw_fd(),
            leaf.as_ptr(),
            libc::AT_EMPTY_PATH,
        )
    };
    if rc == 0 {
        return Ok(());
    }
    let err = Error::last_os_error();
    // Older kernels require a capability for AT_EMPTY_PATH.
    if err.raw_os_error() == Some(libc::ENOENT) {
        drop(file);
        return replace(parent, leaf, bytes, 0o600);
    }
    Err(err)
}

fn replace(parent: &File, name: &CStr, bytes: &[u8], mode: u32) -> Result<()> {
    if bytes.len() as u64 > LIMIT {
        return Err(Error::other("write exceeds 32 KiB"));
    }
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let tmp = CString::new(format!(
        ".bonsai-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))?;
    let file = open(parent, &tmp, libc::O_WRONLY | libc::O_EXCL | libc::O_CREAT)?;
    let dir = parent.as_raw_fd();
    let publish = || -> Result<()> {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o777))?;
        (&file).write_all(bytes)?;
        file.sync_all()?;
        // SAFETY: both names are NUL-terminated and relative to the pinned directory.
        if unsafe { libc::renameat(dir, tmp.as_ptr(), dir, name.as_ptr()) } == -1 {
            return Err(Error::last_os_error());
        }
        Ok(())
    };
    let result = publish();
    if result.is_err() {
        // SAFETY: remove only the temporary entry this call created.
        unsafe {
            libc::unlinkat(dir, tmp.as_ptr(), 0);
        }
    }
    result
}

pub fn run(root: &Path, name: &str, args: &Value) -> Result<Value> {
    if name == "context-worker" {
        return worker::serve(root);
    }
    if name == "sys.fs.context" {
        return context::search(root, args);
    }
    if name == "sys.fs.transfer" {
        return context::transfer(root, args);
    }
    if name == "sys.fs.index" {
        return index::build(root, args);
    }
    if name == "sys.fs.search" && args.get("path").is_none() {
        return index::search(root, args);
    }
    if name.starts_with("sys.pkg.") {
        return package_tool(root, name, args);
    }
    let (parent, leaf) = resolve(root, required(args, "path")?)?;
    if name == "sys.fs.write" {
        let bytes = required(args, "content")?.as_bytes();
        write(&parent, &leaf, bytes)?;
        return Ok(json!({"bytes":bytes.len()}));
    }
    let file = open(&parent, &leaf, libc::O_RDONLY)?;
    let content = || read(&file);
    let bytes = match name {
        "sys.fs.read" if args.get("offset").is_some() || args.get("chunk_bytes").is_some() => {
            return chunk(&file, args);
        }
        "sys.fs.read" => return Ok(json!({"content":content()?})),
        "sys.fs.patch" => {
            let mut doc: Value = serde_json::from_str(&content()?)?;
            *doc.pointer_mut(required(args, "pointer")?)
                .ok_or_else(|| Error::other("missing JSON pointer"))? = args
                .get("value")
                .ok_or_else(|| Error::other("missing replacement value"))?
                .clone();
            serde_json::to_vec_pretty(&doc)?
        }
        "sys.fs.search" => {
            let query = required(args, "query")?;
            if query.is_empty() {
                return Err(Error::other("empty query"));
            }
            let matches: Vec<_> = content()?
                .lines()
                .enumerate()
                .filter(|(_, line)| line.contains(query))
                .take(100)
                .map(|(index, line)| json!({"line":index+1,"text":line}))
                .collect();
            return Ok(json!({"matches":matches}));
        }
        _ => return Err(Error::other("unsupported file tool")),
    };
    replace(
        &parent,
        &leaf,
        &bytes,
        file.metadata()?.permissions().mode(),
    )?;
    Ok(json!({"bytes":bytes.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_split_matches_unix_components() {
        for prefix in ["", "/", "//", "./", "../", "a/../", "d//", "é/./"] {
            for suffix in ["", ".", "..", "a", "é", "x/", "x/.", "a\0b"] {
                let s = format!("{prefix}{suffix}");
                let path = Path::new(&s);
                assert_eq!(
                    split(&s).ok(),
                    path.parent()
                        .zip(path.file_name().map(|name| name.as_encoded_bytes()))
                );
            }
        }
    }

    #[test]
    fn new_files_are_private_and_replacements_preserve_old_readers() {
        let root = std::env::temp_dir().join(format!("bonsai-create-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = File::open(&root).unwrap();
        let data = vec![b'x'; LIMIT as usize + 1];
        assert!(write(&dir, c"item", &data).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        write(&dir, c"item", &data[1..]).unwrap();
        let old = File::open(root.join("item")).unwrap();
        assert_eq!(old.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        old.set_permissions(fs::Permissions::from_mode(0o700))
            .unwrap();
        write(&dir, c"item", b"").unwrap();
        let new = File::open(root.join("item")).unwrap();
        assert_eq!(new.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(read(&old).unwrap().as_bytes(), &data[1..]);
        assert_eq!(read(&new).unwrap(), "");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::write(root.join("item"), data).unwrap();
        assert!(read(&new).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexed_search_tracks_changes_and_rejects_invalid_sources() {
        let dir = std::env::temp_dir().join(format!("bonsai-index-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a"), "x\nvalue_1: café\n").unwrap();
        fs::write(dir.join("b"), "caféteria\n").unwrap();
        std::os::unix::fs::symlink("/", dir.join("link")).unwrap();
        let build = |paths: Value| run(&dir, "sys.fs.index", &json!({"paths":paths}));
        let search = |word: &str| run(&dir, "sys.fs.search", &json!({"query":word}));
        for paths in [
            json!([]),
            json!(["a", "a"]),
            json!(["../escape"]),
            json!(["link/etc/passwd"]),
            json!(vec!["a"; 65]),
        ] {
            assert!(build(paths).is_err());
        }
        assert_eq!(build(json!(["a", "b"])).unwrap()["files"], 2);
        assert_eq!(
            search("café").unwrap()["matches"],
            json!([{"path":"a","line":2,"text":"value_1: café"}])
        );
        assert_eq!(search("value").unwrap()["matches"], json!([]));
        assert!(search("two words").is_err());
        fs::write(dir.join("b"), "café").unwrap();
        assert!(search("café").is_err());
        build(json!(["a", "b"])).unwrap();
        assert_eq!(
            search("café").unwrap()["matches"].as_array().unwrap().len(),
            2
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn package_paths_cannot_escape_the_selected_workspace() {
        let dir = std::env::temp_dir().join(format!("bonsai-packages-{}", std::process::id()));
        fs::create_dir_all(dir.join("tools/demo/bin")).unwrap();
        std::os::unix::fs::symlink("/", dir.join("tools/escape")).unwrap();
        let manifest = dir.join(".bonsai-packages.json");
        for name in ["../bad", "", "escape", "demo:bad", "missing"] {
            assert!(run(&dir, "sys.pkg.attach", &json!({"name":name})).is_err());
        }
        let args = json!({"name":"demo"});
        for _ in 0..2 {
            assert_eq!(
                run(&dir, "sys.pkg.attach", &args).unwrap()["packages"],
                json!(["demo"])
            );
        }
        assert_eq!(
            session_path(&dir),
            "/bin:/usr/bin:/workspace/tools/demo/bin"
        );
        run(&dir, "sys.pkg.detach", &args).unwrap();
        assert_eq!(session_path(&dir), "/bin:/usr/bin");
        for invalid in [r#"["demo","../../etc"]"#, &"a".repeat(32769)] {
            fs::write(&manifest, invalid).unwrap();
            assert!(run(&dir, "sys.pkg.list", &json!({})).is_err());
            assert_eq!(session_path(&dir), "/bin:/usr/bin");
        }
        fs::remove_file(&manifest).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", &manifest).unwrap();
        assert!(run(&dir, "sys.pkg.list", &json!({})).is_err());
        fs::remove_file(&manifest).unwrap();
        let name = CString::new(manifest.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: the owned NUL-terminated name refers to a fresh temp path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(session_path(&dir), "/bin:/usr/bin");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn atomic_json_patch_and_escape_rejection() {
        let dir = std::env::temp_dir().join(format!("bonsai-file-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        run(
            &dir,
            "sys.fs.write",
            &json!({"path":"x","content":"{\"answer\":1}"}),
        )
        .unwrap();
        run(
            &dir,
            "sys.fs.patch",
            &json!({"path":"x","pointer":"/answer","value":42}),
        )
        .unwrap();
        assert!(
            run(
                &dir,
                "sys.fs.patch",
                &json!({"path":"x","pointer":"/other","value":3})
            )
            .is_err()
        );
        assert_eq!(
            serde_json::from_str::<Value>(&fs::read_to_string(dir.join("x")).unwrap()).unwrap()["answer"],
            42
        );
        std::os::unix::fs::symlink("/", dir.join("link")).unwrap();
        for path in ["link", "link/escape", "../escape", "/etc/passwd", "a/../b"] {
            assert!(
                run(
                    &dir,
                    "sys.fs.write",
                    &json!({"path":path,"content":"invalid"})
                )
                .is_err()
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
