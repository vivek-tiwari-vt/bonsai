//! Guest console client for filesystem checkpoints and branch management.
use cow_branch as cow;
use std::io::{self, Error, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Instant;

pub fn run() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    if let ["fetch", handle, url] = words.as_slice() {
        let mut channel = UnixStream::connect("/dev/agentos-egress.sock")?;
        channel.set_read_timeout(Some(std::time::Duration::from_secs(20)))?;
        let request = serde_json::json!({"handle":handle, "url":url}).to_string();
        if request.len() >= 4096 {
            return Err(Error::other("request too large"));
        }
        writeln!(channel, "{request}")?;
        let mut response = Vec::new();
        channel.take(1024 * 1024).read_to_end(&mut response)?;
        let result: serde_json::Value = serde_json::from_slice(&response)?;
        if result["ok"] != true {
            return Err(Error::other("egress denied"));
        }
        println!("{result}");
        return Ok(());
    }
    if let ["mode", "set", mode @ ("headful" | "headless")] = words.as_slice() {
        let status = std::process::Command::new("/sbin/desktop-mode")
            .arg(mode)
            .status()?;
        if !status.success() {
            return Err(Error::other("desktop mode switch failed"));
        }
        return Ok(());
    }
    if let ["branch", "list"] = words.as_slice() {
        println!("{}", cow::list()?);
        return Ok(());
    }
    let start = Instant::now();
    let _lock = cow::lock()?;
    match words.as_slice() {
        ["sync"] => return cow::sync(),
        ["checkpoint", "create", label] => {
            cow::checkpoint(label)?;
            println!("{label}");
        }
        ["branch", "spawn", label, "--count", count] => {
            for id in cow::spawn(label, count.parse().map_err(Error::other)?)? {
                println!("{id}");
            }
        }
        ["branch", "diff", id] => cow::diff(id)?,
        ["branch", "diff", id, "--summary", limit] => {
            cow::summary(id, limit.parse().map_err(Error::other)?)?
        }
        ["branch", "discard", id] => cow::discard(id)?,
        ["branch", "commit", id] => cow::commit(id)?,
        ["branch", "rollback", label] => cow::rollback(label)?,
        _ => {
            return Err(Error::other(
                "expected sync, checkpoint create LABEL or branch list|spawn LABEL --count N or branch diff|commit|discard ID or branch rollback LABEL",
            ));
        }
    }
    if std::env::var_os("AGENTOS_TIMING").is_some() {
        eprintln!("{}_us={}", words[1], start.elapsed().as_micros());
    }
    Ok(())
}
