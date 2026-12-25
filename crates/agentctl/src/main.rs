//! Guest console client for filesystem checkpoints and branch management.
use cow_branch as cow;
use std::io::{self, Error};
use std::time::Instant;

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let start = Instant::now();
    let _lock = cow::lock()?;
    match words.as_slice() {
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
        ["branch", "discard", id] => cow::discard(id)?,
        ["branch", "commit", id] => cow::commit(id)?,
        ["branch", "rollback", label] => cow::rollback(label)?,
        _ => {
            return Err(Error::other(
                "expected checkpoint create LABEL or branch spawn LABEL --count N or branch diff|commit|discard ID or branch rollback LABEL",
            ));
        }
    }
    if std::env::var_os("AGENTOS_TIMING").is_some() {
        eprintln!("{}_us={}", words[1], start.elapsed().as_micros());
    }
    Ok(())
}
