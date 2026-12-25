use super::{check_branch, layer, overlay, view};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Error, Read, Write};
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

fn size(path: &Path, kind: Option<&&str>) -> io::Result<u64> {
    if kind.is_some() {
        Ok(fs::symlink_metadata(path)?.len())
    } else {
        Ok(0)
    }
}

fn identical(old: &Path, new: &Path, kind: &str, mut length: u64) -> io::Result<bool> {
    if kind == "link" {
        return Ok(fs::read_link(old)?.as_os_str() == fs::read_link(new)?.as_os_str());
    }
    let mut a = fs::File::open(old)?;
    let mut b = fs::File::open(new)?;
    let (mut left, mut right) = ([0; 8192], [0; 8192]);
    while length > 0 {
        let count = length.min(left.len() as u64) as usize;
        a.read_exact(&mut left[..count])?;
        b.read_exact(&mut right[..count])?;
        if left[..count] != right[..count] {
            return Ok(false);
        }
        length -= count as u64;
    }
    Ok(true)
}

fn compare(
    base: &Path,
    branch: &Path,
    summary: Option<usize>,
    mut out: impl Write,
) -> io::Result<()> {
    let mut before = BTreeMap::new();
    let mut after = BTreeMap::new();
    walk(base, Path::new(""), &mut before)?;
    walk(branch, Path::new(""), &mut after)?;
    let mut changes = Vec::new();
    let mut budget = 32768;
    let mut truncated = false;
    let mut separator = "[";
    for path in before
        .keys()
        .chain(after.keys().filter(|p| !before.contains_key(*p)))
    {
        let a = before.get(path);
        let b = after.get(path);
        let change = if a.is_none() {
            "created"
        } else if b.is_none() {
            "deleted"
        } else {
            "modified"
        };
        let old_path = base.join(path);
        let new_path = branch.join(path);
        if let Some(limit) = summary {
            // Names come from their respective trees. Never follow an absent
            // counterpart, since a parent on that side might be a symlink.
            let old_len = size(&old_path, a)?;
            let new_len = size(&new_path, b)?;
            if let (Some(x), Some(y)) = (a, b) {
                if x == y && old_len == new_len && identical(&old_path, &new_path, x, old_len)? {
                    continue;
                }
            }
            let path = path
                .to_str()
                .ok_or_else(|| Error::other("non-UTF-8 file name"))?;
            let item = json!({"path":path,"change":change,"before":a,"after":b,
                "before_bytes":old_len,"after_bytes":new_len});
            let cost = item.to_string().len() + 1;
            if changes.len() == limit || cost > budget {
                truncated = true;
                break;
            }
            changes.push(item);
            budget -= cost;
            continue;
        }
        let old = bytes(&old_path, a)?;
        let new = bytes(&new_path, b)?;
        if a == b && old == new {
            continue;
        }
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
    if summary.is_some() {
        return writeln!(out, "{}", json!({"changes":changes,"truncated":truncated}));
    }
    if separator == "[" {
        write!(out, "[")?;
    }
    writeln!(out, "]")
}

/// Hold the view read-only while walking it so paths cannot change during the diff.
pub fn diff(id: &str) -> io::Result<()> {
    show(id, None)
}

pub fn summary(id: &str, limit: usize) -> io::Result<()> {
    if !(1..=100).contains(&limit) {
        return Err(Error::other("expected 1 to 100 entries"));
    }
    show(id, Some(limit))
}

fn show(id: &str, summary: Option<usize>) -> io::Result<()> {
    check_branch(id)?;
    let parent = fs::read_to_string(format!("{}/parent", layer(id)))?;
    overlay(id, libc::MS_RDONLY | libc::MS_REMOUNT, "")?;
    let result = compare(
        Path::new(&view(&parent)),
        Path::new(&view(id)),
        summary,
        io::stdout().lock(),
    );
    overlay(id, libc::MS_REMOUNT, "")?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_omits_contents_checks_same_size_and_reports_cutoff() {
        let root = std::env::temp_dir().join(format!("bonsai-summary-{}", std::process::id()));
        let base = root.join("base");
        let branch = root.join("branch");
        fs::create_dir(&root).unwrap();
        for dir in [&base, &branch] {
            fs::create_dir(dir).unwrap();
            fs::write(dir.join("same"), "unchanged").unwrap();
        }
        fs::write(base.join("edit"), "abcdef").unwrap();
        fs::write(branch.join("edit"), "secret").unwrap();
        fs::write(base.join("gone"), "foo").unwrap();
        fs::write(branch.join("new"), "added").unwrap();
        std::os::unix::fs::symlink("secret", branch.join("ref")).unwrap();
        let check = |limit| {
            let mut output = vec![];
            compare(&base, &branch, Some(limit), &mut output).unwrap();
            serde_json::from_slice::<serde_json::Value>(&output).unwrap()
        };
        let short = check(1);
        assert_eq!(short["truncated"], true);
        assert_eq!(short["changes"].as_array().unwrap().len(), 1);
        let full = check(100);
        assert_eq!(full["truncated"], false);
        assert!(!full.to_string().contains("secret"));
        let changes = full["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 4);
        assert_eq!(
            changes[0],
            json!({"path":"edit","change":"modified",
            "before":"file","after":"file","before_bytes":6,"after_bytes":6})
        );
        assert_eq!(changes[1]["change"], "deleted");
        assert_eq!(changes[2]["after_bytes"], 5);
        assert_eq!(changes[3]["after"], "link");
        fs::remove_dir_all(root).unwrap();
    }
}
