//! Store filenames and negative filters only. Reopen all positive candidates
//! with the live search's permission, traversal, and text checks.
use super::{BYTES, ENTRIES, Scan, excluded, load, open, resolve};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

type Mask = [u64; 16];

fn trigrams(text: &str) -> Mask {
    let mut mask = [0; 16];
    for t in text.as_bytes().windows(3) {
        let hash = (usize::from(t[0]) * 31 + usize::from(t[1])) * 31 + usize::from(t[2]);
        mask[(hash >> 6) & 15] |= 1 << (hash & 63);
    }
    mask
}

pub(in crate::workspace) struct Catalog {
    prefix: String,
    hidden: bool,
    identity: (u64, u64),
    events: File,
    dirs: BTreeMap<i32, String>,
    // PathBuf sorts by component, the same order as the depth-first live scan.
    files: BTreeMap<PathBuf, Option<Mask>>,
    omitted: BTreeSet<String>,
    path_bytes: usize,
    bytes: u64,
    entries: usize,
    skipped: usize,
}

impl Catalog {
    fn account(&mut self, path: &str) -> Result<()> {
        self.path_bytes += path.len();
        if self.path_bytes > 2 * 1024 * 1024 {
            return Err(Error::other(
                "index exceeds 2 MiB of names, narrow directory",
            ));
        }
        Ok(())
    }

    pub(super) fn omit(&mut self, path: &str) -> Result<()> {
        self.account(path)?;
        self.omitted.insert(path.to_owned());
        Ok(())
    }

    pub(super) fn watch(&mut self, dir: &File, prefix: &str) -> Result<()> {
        self.account(prefix)?;
        let name = CString::new(format!("/proc/self/fd/{}", dir.as_raw_fd()))?;
        let mask = libc::IN_ONLYDIR
            | libc::IN_MODIFY
            | libc::IN_ATTRIB
            | libc::IN_CLOSE_WRITE
            | libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_MOVED_FROM
            | libc::IN_MOVED_TO
            | libc::IN_MOVE_SELF
            | libc::IN_DELETE_SELF;
        // SAFETY: both descriptors remain open and the pinned path is NUL terminated.
        let watch =
            unsafe { libc::inotify_add_watch(self.events.as_raw_fd(), name.as_ptr(), mask) };
        if watch < 0 {
            return Err(Error::last_os_error());
        }
        self.dirs.insert(watch, prefix.to_owned());
        Ok(())
    }

    pub(super) fn add(
        &mut self,
        path: &str,
        dir: &File,
        name: &CStr,
        data: &mut Vec<u8>,
    ) -> Result<()> {
        self.account(path)?;
        let file = open(dir, name, libc::O_RDONLY)?;
        let meta = file.metadata()?;
        let mask = if meta.nlink() > 1 {
            // A write through an alias can bypass this directory's watch.
            Some([u64::MAX; 16])
        } else {
            load(file, meta, &mut self.bytes, data)?.map(trigrams)
        };
        if self.bytes > BYTES {
            return Err(Error::other("index exceeds 64 MiB, narrow directory"));
        }
        self.files.insert(path.into(), mask);
        Ok(())
    }

    // A directory move, lost watch or backlog invalidates the whole mapping.
    fn changed(&mut self) -> Result<Option<BTreeSet<String>>> {
        let mut paths = BTreeSet::new();
        let mut buf = [0u8; 8192];
        let size = match self.events.read(&mut buf) {
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(Some(paths)),
            other => other?,
        };
        // Leave room for another maximum-length record (header and NAME_MAX + NUL).
        if size > buf.len() - size_of::<libc::inotify_event>() - 256 {
            return Ok(None);
        }
        let mut bytes = &buf[..size];
        while !bytes.is_empty() {
            let Some((header, rest)) = bytes.split_at_checked(size_of::<libc::inotify_event>())
            else {
                return Ok(None);
            };
            // SAFETY: header has exactly the kernel event header size; alignment isn't required.
            let event = unsafe {
                header
                    .as_ptr()
                    .cast::<libc::inotify_event>()
                    .read_unaligned()
            };
            let Some(prefix) = self.dirs.get(&event.wd) else {
                return Ok(None);
            };
            if event.mask & (libc::IN_ISDIR | libc::IN_IGNORED | libc::IN_UNMOUNT) != 0
                || event.len == 0
            {
                return Ok(None);
            }
            let Some((name, rest)) = rest.split_at_checked(event.len as usize) else {
                return Ok(None);
            };
            let Some(name) = CStr::from_bytes_until_nul(name)
                .ok()
                .and_then(|n| n.to_str().ok())
            else {
                return Ok(None);
            };
            paths.insert(format!("{prefix}{name}"));
            bytes = rest;
        }
        Ok(Some(paths))
    }

    fn update(&mut self, root: &Path, data: &mut Vec<u8>) -> Result<Option<usize>> {
        let Some(paths) = self.changed()? else {
            return Ok(None);
        };
        self.bytes = 0;
        let mut updated = 0;
        for path in &paths {
            let (dir, leaf) = resolve(root, path)?;
            let omitted = self.omitted.remove(path);
            let known = omitted || self.files.remove(Path::new(path)).is_some();
            if known {
                self.path_bytes -= path.len();
                self.entries -= 1;
                self.skipped -= usize::from(omitted);
            }
            match open(&dir, &leaf, libc::O_PATH) {
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    // Ignore temporary names that vanished during an atomic rename.
                    updated += usize::from(known);
                }
                Ok(file) => {
                    self.entries += 1;
                    if self.entries > ENTRIES {
                        return Err(Error::other("index entry limit exceeded"));
                    }
                    if excluded(leaf.to_str().unwrap(), self.hidden) || !file.metadata()?.is_file()
                    {
                        self.omit(path)?;
                        self.skipped += 1;
                    } else {
                        self.add(path, &dir, &leaf, data)?;
                    }
                    updated += 1;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(Some(updated))
    }
}

pub(super) fn search(
    slot: &mut Option<Catalog>,
    scan: &mut Scan<'_>,
    root: &Path,
    dir: File,
    prefix: String,
) -> Result<Value> {
    let meta = dir.metadata()?;
    let identity = (meta.dev(), meta.ino());
    let mut data = Vec::new();
    // Dropping the old catalog on any error prevents reuse of a partial update.
    let mut prior = slot
        .take()
        .filter(|c| c.identity == identity && c.prefix == prefix && c.hidden == scan.hidden);
    let updated = match &mut prior {
        Some(catalog) => catalog.update(root, &mut data)?,
        None => None,
    };
    let mut catalog = if let (Some(_), Some(old)) = (updated, prior) {
        old
    } else {
        // SAFETY: a successful call returns an owned, non-blocking descriptor.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        let mut new = Catalog {
            prefix: prefix.clone(),
            hidden: scan.hidden,
            identity,
            events: unsafe { File::from_raw_fd(fd) },
            dirs: BTreeMap::new(),
            files: BTreeMap::new(),
            omitted: BTreeSet::new(),
            bytes: 0,
            path_bytes: 0,
            entries: 0,
            skipped: 0,
        };
        scan.walk(dir, &prefix, 0, &mut data, Some(&mut new))?;
        if scan.truncated {
            return Err(Error::other("index entry limit exceeded, narrow directory"));
        }
        new.entries = scan.entries;
        new.skipped = scan.skipped;
        new
    };
    scan.entries = catalog.entries;
    scan.skipped = catalog.skipped;
    let needle = scan.query.map(trigrams);
    for (path, mask) in &catalog.files {
        let path = path.to_str().unwrap();
        if !path.contains(scan.filter) {
            continue;
        }
        if let Some(needle) = &needle {
            let Some(mask) = mask else {
                scan.skipped += 1;
                continue;
            };
            if mask
                .iter()
                .zip(needle)
                .any(|(have, want)| have & want != *want)
            {
                continue;
            }
        }
        let (parent, leaf) = resolve(root, path)?;
        if scan.query.is_none() && !open(&parent, &leaf, libc::O_PATH)?.metadata()?.is_file() {
            return Err(Error::other("changed during indexed search, retry"));
        }
        scan.file(&parent, leaf.into_string().unwrap(), path, &mut data)?;
        if scan.truncated {
            break;
        }
    }
    if !matches!(catalog.changed()?, Some(changes) if changes.is_empty()) {
        return Err(Error::other("changed during indexed search, retry"));
    }
    let stats = json!({"rebuilt":updated.is_none(),"updated":updated.unwrap_or(0),
        "files":catalog.files.len(),"bytes_read":catalog.bytes});
    *slot = Some(catalog);
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::super::{request, search};
    use serde_json::json;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn real_events_keep_results_in_live_order_and_never_follow_replacements() {
        let root = std::env::temp_dir().join(format!("bonsai-indexed-{}", std::process::id()));
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/file"), "needle μ").unwrap();
        fs::write(root.join("a.rs"), "needle").unwrap();
        fs::write(root.join("a/binary"), b"needle\0").unwrap();
        fs::write(root.join(".hidden"), "needle").unwrap();
        let mut slot = None;
        let mut check = |args, rebuilt| {
            let expected = search(&root, &args).unwrap();
            let actual = request(&root, &args, Some(&mut slot)).unwrap();
            for key in ["matches", "entries", "skipped", "truncated"] {
                assert_eq!(actual[key], expected[key], "{key}");
            }
            assert_eq!(actual["index"]["rebuilt"], rebuilt);
        };
        check(json!({"query":"needle"}), true);
        check(json!({"query":"μ"}), false);
        fs::rename(root.join("a/file"), root.join("a/moved")).unwrap();
        fs::remove_file(root.join(".hidden")).unwrap();
        fs::write(root.join("new"), "added").unwrap();
        check(json!({"query":"added"}), false);
        fs::rename(root.join("a/moved"), root.join("a.rs")).unwrap();
        symlink("/etc/passwd", root.join("a/moved")).unwrap();
        check(json!({}), false);
        fs::rename(root.join("a"), root.join("b")).unwrap();
        check(json!({"query":"needle"}), true);
        fs::remove_dir_all(root).unwrap();
    }
}
