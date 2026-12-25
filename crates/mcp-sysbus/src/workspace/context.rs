//! Keep transfers and recursive searches bounded, even on a changing tree.
pub(super) mod indexed;
use super::{open, parent_dir, read, resolve, split, write};
use serde_json::{Value, json};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Error, Read, Result};
use std::os::fd::AsRawFd;
use std::path::Path;

pub(super) fn transfer(root: &Path, args: &Value) -> Result<Value> {
    fn strings(value: &Value) -> Result<Vec<&str>> {
        value
            .as_array()
            .filter(|items| (1..=64).contains(&items.len()))
            .and_then(|items| items.iter().map(Value::as_str).collect())
            .ok_or_else(|| Error::other("expected 1 to 64 strings"))
    }
    let paths = strings(&args["paths"])?;
    let writes = args.get("contents").map(strings).transpose()?;
    transfer_batch(root, &paths, writes.as_deref())
}

pub(super) fn transfer_batch(
    root: &Path,
    paths: &[&str],
    writes: Option<&[&str]>,
) -> Result<Value> {
    if !(1..=64).contains(&paths.len()) || writes.is_some_and(|items| items.len() != paths.len()) {
        return Err(Error::other("one string per path required"));
    }
    let mut contents = Vec::with_capacity(if writes.is_some() { 0 } else { paths.len() });
    let mut bytes = 0;
    // Pin only the most recent parent, just for this isolated request. Never
    // cache file descriptors for leaves, which earlier writes may replace.
    let mut pinned: Option<(&Path, File)> = None;
    let mut name = Vec::with_capacity(256);
    for (i, path) in paths.iter().enumerate() {
        let (dir, leaf) = split(path)?;
        name.clear();
        name.extend_from_slice(leaf);
        name.push(0);
        let leaf = CStr::from_bytes_with_nul(&name).map_err(Error::other)?;
        let parent = match &pinned {
            Some((last, fd)) if last.as_os_str() == dir.as_os_str() => fd,
            _ => &pinned.insert((dir, parent_dir(root, dir)?)).1,
        };
        if let Some(values) = writes {
            let data = values[i].as_bytes();
            write(parent, leaf, data)?;
            bytes += data.len();
        } else {
            let content = read(&open(parent, leaf, libc::O_RDONLY)?)?;
            bytes += content.len();
            if bytes > 128 * 1024 {
                return Err(Error::other("batch exceeds 128 KiB"));
            }
            contents.push(Value::String(content));
        }
    }
    if writes.is_some() {
        return Ok(json!({"written":paths.len(),"bytes":bytes}));
    }
    let mut result = json!({"bytes":bytes});
    result["contents"] = Value::Array(contents);
    Ok(result)
}

const ENTRIES: usize = 16384;
const BYTES: u64 = 64 * 1024 * 1024;
const PER_FILE: u64 = 1024 * 1024;

fn excluded(name: &str, hidden: bool) -> bool {
    !hidden && (name.starts_with('.') || matches!(name, "node_modules" | "target"))
}

fn load<'a>(
    file: File,
    meta: fs::Metadata,
    bytes: &mut u64,
    data: &'a mut Vec<u8>,
) -> Result<Option<&'a str>> {
    if !meta.is_file() || meta.len() > PER_FILE {
        return Ok(None);
    }
    data.clear();
    data.reserve(meta.len() as usize);
    file.take((BYTES - *bytes).min(PER_FILE) + 1)
        .read_to_end(data)?;
    *bytes += data.len() as u64;
    if *bytes > BYTES || data.len() as u64 > PER_FILE || data.contains(&0) {
        return Ok(None);
    }
    Ok(std::str::from_utf8(data).ok())
}

struct Scan<'a> {
    query: Option<&'a str>,
    filter: &'a str,
    hidden: bool,
    offset: u64,
    limit: usize,
    matches: Vec<Value>,
    budget: usize,
    entries: usize,
    skipped: usize,
    bytes: u64,
    truncated: bool,
}

impl Scan<'_> {
    fn record(&mut self, path: &str, line: Option<(usize, &str, usize)>) {
        if self.offset > 0 {
            self.offset -= 1;
            return;
        }
        if self.matches.len() >= self.limit {
            self.truncated = true;
            return;
        }
        let item = if let Some((n, text, at)) = line {
            // Long minified lines still show the match even when it lies near the end.
            let start = text.floor_char_boundary(at.saturating_sub(120));
            let end = text.floor_char_boundary((at + 392).min(text.len()));
            json!({"path":path,"line":n,"byte_column":at+1,"text":&text[start..end],
                "clipped":start!=0 || end!=text.len()})
        } else {
            json!({"path":path})
        };
        let size = item.to_string().len() + 1;
        if size > self.budget {
            self.truncated = true;
            return;
        }
        self.budget -= size;
        self.matches.push(item);
    }

    fn file(&mut self, dir: &File, name: String, path: &str, data: &mut Vec<u8>) -> Result<()> {
        if !path.contains(self.filter) {
            return Ok(());
        }
        let Some(query) = self.query else {
            self.record(path, None);
            return Ok(());
        };
        let file = open(dir, &CString::new(name)?, libc::O_RDONLY)?;
        let meta = file.metadata()?;
        let Some(text) = load(file, meta, &mut self.bytes, data)? else {
            if self.bytes > BYTES {
                self.truncated = true;
            } else {
                self.skipped += 1;
            }
            return Ok(());
        };
        if !text.contains(query) {
            return Ok(());
        }
        for (i, line) in text.lines().enumerate() {
            if let Some(at) = line.find(query) {
                self.record(path, Some((i + 1, line, at)));
                if self.truncated {
                    break;
                }
            }
        }
        Ok(())
    }

    fn walk(
        &mut self,
        dir: File,
        prefix: &str,
        depth: usize,
        data: &mut Vec<u8>,
        mut index: Option<&mut indexed::Catalog>,
    ) -> Result<()> {
        // Enumerate through the pinned descriptor. Never reopen a child by absolute path.
        if let Some(index) = &mut index {
            index.watch(&dir, prefix)?;
        }
        let mut children = Vec::new();
        let mut more = false;
        for item in fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))? {
            if self.entries == ENTRIES {
                more = true;
                break;
            }
            self.entries += 1;
            let item = item?;
            let Ok(name) = item.file_name().into_string() else {
                self.skipped += 1;
                continue;
            };
            if excluded(&name, self.hidden) {
                if let Some(index) = &mut index {
                    index.omit(&format!("{prefix}{name}"))?;
                }
                self.skipped += 1;
                continue;
            }
            children.push((name, item.file_type()?));
        }
        children.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut path = prefix.to_owned();
        for (name, ty) in children {
            path.truncate(prefix.len());
            path.push_str(&name);
            if ty.is_dir() && depth < 32 {
                let child = open(
                    &dir,
                    &CString::new(name)?,
                    libc::O_DIRECTORY | libc::O_RDONLY,
                )?;
                path.push('/');
                self.walk(child, &path, depth + 1, data, index.as_deref_mut())?;
            } else if ty.is_file() {
                if let Some(index) = &mut index {
                    index.add(&path, &dir, &CString::new(name)?, data)?;
                } else {
                    self.file(&dir, name, &path, data)?;
                }
            } else {
                if let Some(index) = &mut index {
                    index.omit(&path)?;
                }
                self.skipped += 1;
            }
            if self.truncated {
                break;
            }
        }
        self.truncated |= more;
        Ok(())
    }
}

pub(super) fn search(root: &Path, args: &Value) -> Result<Value> {
    request(root, args, None)
}

pub(super) fn request(
    root: &Path,
    args: &Value,
    index: Option<&mut Option<indexed::Catalog>>,
) -> Result<Value> {
    let query = args["query"].as_str();
    let limit = args["limit"].as_u64().unwrap_or(40);
    if query.is_some_and(|q| q.is_empty() || q.len() > 256 || q.contains(['\r', '\n']))
        || !(1..=100).contains(&limit)
    {
        return Err(Error::other(
            "expected a single-line query up to 256 bytes and limit 1..100",
        ));
    }
    let (dir, prefix) = if let Some(directory) = args["directory"].as_str() {
        let (parent, name) = resolve(root, directory)?;
        (
            open(&parent, &name, libc::O_DIRECTORY | libc::O_RDONLY)?,
            format!("{directory}/"),
        )
    } else {
        (File::open(root)?, String::new())
    };
    let mut scan = Scan {
        query,
        filter: args["path_contains"].as_str().unwrap_or(""),
        hidden: args["include_hidden"] == true,
        offset: args["offset"].as_u64().unwrap_or(0),
        limit: limit as usize,
        matches: vec![],
        budget: 32768,
        entries: 0,
        skipped: 0,
        bytes: 0,
        truncated: false,
    };
    let stats = if let Some(index) = index {
        Some(indexed::search(index, &mut scan, root, dir, prefix)?)
    } else {
        scan.walk(dir, &prefix, 0, &mut Vec::new(), None)?;
        None
    };
    let mut result = json!({"entries":scan.entries,"skipped":scan.skipped,
        "bytes_scanned":scan.bytes,"truncated":scan.truncated});
    result["matches"] = Value::Array(scan.matches);
    if let Some(stats) = stats {
        result["index"] = stats;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_reopens_each_leaf_and_bounds_total_bytes() {
        let root = std::env::temp_dir().join(format!("bonsai-transfer-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        let paths = json!(["sub/a", "sub/a", "b", "sub/a"]);
        let contents = json!(["old", "new", "other", "final"]);
        transfer(&root, &json!({"paths":paths,"contents":contents})).unwrap();
        assert_eq!(
            transfer(&root, &json!({"paths":paths})).unwrap()["contents"],
            json!(["final", "final", "other", "final"])
        );
        std::os::unix::fs::symlink("a", root.join("sub/link")).unwrap();
        for bad in ["sub/link", "sub/..", "sub/../b", "/sub/a", "sub/a\0tail"] {
            let paths = json!(["sub/a", bad]);
            assert!(transfer(&root, &json!({"paths":paths})).is_err());
            assert!(transfer(&root, &json!({"paths":paths,"contents":["ok","no"]})).is_err());
            assert_eq!(fs::read_to_string(root.join("sub/a")).unwrap(), "ok");
        }
        fs::write(root.join("b"), vec![b'x'; 32768]).unwrap();
        assert_eq!(
            transfer(&root, &json!({"paths":vec!["b";4]})).unwrap()["bytes"],
            131072
        );
        assert!(transfer(&root, &json!({"paths":vec!["b";5]})).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn batch_and_live_context_stay_in_tree() {
        let root = std::env::temp_dir().join(format!("bonsai-context-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        std::os::unix::fs::symlink("/", root.join("outside")).unwrap();
        let paths = json!(["src/main", "src/module", ".env"]);
        let contents = json!([
            "Hi\nréponse",
            format!("{}réponse", "é".repeat(500)),
            "réponse"
        ]);
        assert!(transfer(&root, &json!({"paths":paths,"contents":["x"]})).is_err());
        assert!(transfer(&root, &json!({"paths":["../foo"]})).is_err());
        transfer(&root, &json!({"paths":paths,"contents":contents})).unwrap();
        assert_eq!(
            transfer(&root, &json!({"paths":paths})).unwrap()["contents"],
            contents
        );
        for directory in ["outside", "../", "/"] {
            assert!(search(&root, &json!({"directory":directory})).is_err());
        }
        let page = search(&root, &json!({"query":"réponse","limit":1})).unwrap();
        assert_eq!(page["matches"][0]["line"], 2);
        assert_eq!(page["truncated"], true);
        let next = search(&root, &json!({"query":"réponse","offset":1})).unwrap();
        assert_eq!(next["matches"].as_array().unwrap().len(), 1);
        assert_eq!(next["matches"][0]["clipped"], true);
        assert!(
            next["matches"][0]["text"]
                .as_str()
                .unwrap()
                .ends_with("réponse")
        );
        assert_eq!(next["truncated"], false);
        fs::remove_dir_all(root).unwrap();
    }
}
