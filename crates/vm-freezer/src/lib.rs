//! Cgroup v2 operations for a supervisor-owned session.
use std::fs;
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

pub fn group(pid: u32) -> PathBuf {
    PathBuf::from(format!("/sys/fs/cgroup/session-{pid}"))
}

fn field(path: &Path, key: &str) -> io::Result<u64> {
    fs::read_to_string(path)?
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(' ')?;
            (key == name).then(|| value.parse().ok()).flatten()
        })
        .ok_or_else(|| Error::other(format!("missing {key} in {}", path.display())))
}

pub fn cpu_us(group: &Path) -> io::Result<u64> {
    field(&group.join("cpu.stat"), "usage_usec")
}

pub fn frozen(group: &Path) -> io::Result<bool> {
    Ok(field(&group.join("cgroup.events"), "frozen")? == 1)
}

/// Writes are asynchronous. Report the time to *observed* state transition.
pub fn set_frozen(group: &Path, freeze: bool) -> io::Result<Duration> {
    let start = Instant::now();
    fs::write(group.join("cgroup.freeze"), if freeze { "1" } else { "0" })?;
    while frozen(group)? != freeze {
        if start.elapsed() > Duration::from_millis(500) {
            return Err(Error::new(
                io::ErrorKind::TimedOut,
                "cgroup state change timed out",
            ));
        }
        thread::sleep(Duration::from_micros(200));
    }
    Ok(start.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observes_kernel_events_instead_of_requested_flag() {
        let dir = std::env::temp_dir().join(format!("bonsai-freezer-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("cgroup.events"), "populated 1\nfrozen 0\n").unwrap();
        fs::write(dir.join("cpu.stat"), "usage_usec 77\nuser_usec 12\n").unwrap();
        assert_eq!(cpu_us(&dir).unwrap(), 77);
        let update = dir.clone();
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            fs::write(update.join("new"), "populated 1\nfrozen 1\n").unwrap();
            fs::rename(update.join("new"), update.join("cgroup.events")).unwrap();
        });
        set_frozen(&dir, true).unwrap();
        worker.join().unwrap();
        assert!(frozen(&dir).unwrap());
        fs::remove_dir_all(dir).unwrap();
    }
}
