//! A word maps to a bit set of files. Recheck metadata before trusting any
//! negative result, since a shell can change files outside the MCP bus.
use super::{
    CStr, Error, File, LIMIT, Path, Result, Value, json, open, read, replace, required, resolve,
};
use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;

const INDEX: &CStr = c".bonsai-index.json";
type Stamp = (u64, u64, i64, i64);
type Index = (Vec<(String, Stamp)>, BTreeMap<String, u64>);

fn source(root: &Path, path: &str) -> Result<(File, Stamp)> {
    let (parent, leaf) = resolve(root, path)?;
    let file = open(&parent, &leaf, libc::O_RDONLY)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(Error::other("expected a regular file up to 32 KiB"));
    }
    Ok((
        file,
        (meta.ino(), meta.len(), meta.ctime(), meta.ctime_nsec()),
    ))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
}

pub(super) fn build(root: &Path, args: &Value) -> Result<Value> {
    let paths = args["paths"]
        .as_array()
        .filter(|p| (1..=64).contains(&p.len()))
        .ok_or_else(|| Error::other("expected 1 to 64 paths"))?;
    let (mut files, mut terms) = Index::default();
    for (i, value) in paths.iter().enumerate() {
        let path = value
            .as_str()
            .ok_or_else(|| Error::other("expected path"))?;
        if path == ".bonsai-index.json" || files.iter().any(|(p, _)| p == path) {
            return Err(Error::other("invalid index input"));
        }
        let (file, stamp) = source(root, path)?;
        files.push((path.to_owned(), stamp));
        for word in words(&read(&file)?) {
            *terms.entry(word.to_owned()).or_default() |= 1 << i;
            // Even a one-letter JSON entry needs six bytes.
            if terms.len() > LIMIT as usize / 6 {
                return Err(Error::other("too many terms"));
            }
        }
    }
    let result = json!({"files":files.len(),"terms":terms.len()});
    replace(
        &File::open(root)?,
        INDEX,
        &serde_json::to_vec(&(files, terms))?,
        0o600,
    )?;
    Ok(result)
}

pub(super) fn search(root: &Path, args: &Value) -> Result<Value> {
    let query = required(args, "query")?;
    if words(query).next() != Some(query) {
        return Err(Error::other("expected one indexed word"));
    }
    let index = open(&File::open(root)?, INDEX, libc::O_RDONLY)?;
    let (files, terms): Index = serde_json::from_str(&read(&index)?)?;
    if !(1..=64).contains(&files.len()) {
        return Err(Error::other("invalid index"));
    }
    let mask = terms.get(query).copied().unwrap_or_default();
    let mut matches = vec![];
    let mut budget = LIMIT as usize;
    let mut truncated = false;
    for (i, (path, expected)) in files.iter().enumerate() {
        let (file, stamp) = source(root, path)?;
        if stamp != *expected {
            return Err(Error::other("stale index, run sys.fs.index"));
        }
        if mask & (1 << i) == 0 || truncated {
            continue;
        }
        for (n, line) in read(&file)?.lines().enumerate() {
            if words(line).any(|word| word == query) {
                let bytes = path.len() + line.len();
                if matches.len() == 100 || bytes > budget {
                    truncated = true;
                    break;
                }
                budget -= bytes;
                matches.push(json!({"path":path,"line":n+1,"text":line}));
            }
        }
    }
    Ok(json!({"matches":matches,"truncated":truncated}))
}
