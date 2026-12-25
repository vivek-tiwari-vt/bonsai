use super::{check_branch, layer, overlay, view};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Error, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, &'static str>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let name = dir.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(root, &name, files)?;
        } else if kind.is_file() {
            files.insert(name, "file");
        } else if kind.is_symlink() {
            files.insert(name, "link");
        } else {
            return Err(Error::other("cannot diff a special file"));
        }
    }
    Ok(())
}

fn bytes(path: &Path, kind: Option<&&str>) -> io::Result<Vec<u8>> {
    match kind {
        Some(&"link") => Ok(fs::read_link(path)?.as_os_str().as_bytes().to_vec()),
        Some(_) => fs::read(path),
        None => Ok(vec![]),
    }
}

fn compare(base: &Path, branch: &Path) -> io::Result<()> {
    let mut before = BTreeMap::new();
    let mut after = BTreeMap::new();
    walk(base, Path::new(""), &mut before)?;
    walk(branch, Path::new(""), &mut after)?;
    let mut out = io::stdout().lock();
    let mut separator = "[";
    for path in before
        .keys()
        .chain(after.keys().filter(|p| !before.contains_key(*p)))
    {
        let a = before.get(path);
        let b = after.get(path);
        let old = bytes(&base.join(path), a)?;
        let new = bytes(&branch.join(path), b)?;
        if a == b && old == new {
            continue;
        }
        let change = if a.is_none() {
            "created"
        } else if b.is_none() {
            "deleted"
        } else {
            "modified"
        };
        let start = old.iter().zip(&new).take_while(|(l, r)| l == r).count();
        let end = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(|(l, r)| l == r)
            .count();
        write!(out, "{separator}")?;
        separator = ",";
        let path = path
            .to_str()
            .ok_or_else(|| Error::other("non-UTF-8 file name"))?;
        serde_json::to_writer(
            &mut out,
            &json!({
                "path": path, "change": change, "before": a, "after": b, "offset": start,
                "removed": &old[start..old.len()-end], "inserted": &new[start..new.len()-end]
            }),
        )?;
    }
    if separator == "[" {
        write!(out, "[")?;
    }
    writeln!(out, "]")
}

/// Hold the view read-only while walking it so paths cannot change during the diff.
pub fn diff(id: &str) -> io::Result<()> {
    check_branch(id)?;
    let parent = fs::read_to_string(format!("{}/parent", layer(id)))?;
    overlay(id, libc::MS_RDONLY | libc::MS_REMOUNT, "")?;
    let result = compare(Path::new(&view(&parent)), Path::new(&view(id)));
    overlay(id, libc::MS_REMOUNT, "")?;
    result
}
