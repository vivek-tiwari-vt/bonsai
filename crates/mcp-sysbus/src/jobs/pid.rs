//! Resolve the PID as seen by the guest supervisor, outside the job's namespace.
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Error, Result};
use std::path::Path;

fn is_leader(status: &[u8], pid: u32) -> bool {
    // Task names may contain non-UTF-8 bytes. Decode just the numeric field.
    let Some(ids) = status
        .split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"NSpid:"))
        .and_then(|ids| std::str::from_utf8(ids).ok())
    else {
        return false;
    };
    let mut ids = ids.split_ascii_whitespace();
    ids.next().and_then(|id| id.parse().ok()) == Some(pid)
        && ids.next() == Some("1")
        && ids.next().is_none()
}

pub(super) fn leader(group: &Path) -> Result<u32> {
    let name = group
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| Error::other("invalid job cgroup"))?;
    let members = BufReader::new(File::open(group.join("cgroup.procs"))?);
    // Bound the scan even if tasks churn during the read. The launcher and
    // descendants share the cgroup, but only the workload is namespace PID 1.
    for line in members.lines().take(512) {
        let pid = line?.parse::<u32>().map_err(Error::other)?;
        let Ok(status) = fs::read(format!("/proc/{pid}/status")) else {
            continue;
        };
        // Recheck membership after the lookup in case this PID was recycled.
        if is_leader(&status, pid)
            && fs::read_to_string(format!("/proc/{pid}/cgroup"))
                .is_ok_and(|s| s == format!("0::/{name}\n"))
        {
            return Ok(pid);
        }
    }
    Err(Error::other("job namespace leader unavailable"))
}

#[test]
fn only_the_direct_namespace_init_matches() {
    assert!(is_leader(b"Name:\t\xff\nNSpid:\t77\t1\n", 77));
    for ids in ["77", "77 2", "77 2 1", "78 1", ""] {
        assert!(!is_leader(format!("NSpid:\t{ids}\n").as_bytes(), 77));
    }
}
