//! A single, framed request at a time on an optional host-owned VirtIO port.
//! The serial device stays root-only. Sessions require an explicit group grant.
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::UnixListener;
use std::time::Duration;

pub const PORT: &str = "/dev/bonsai-egress";
pub const SOCKET: &str = "/dev/agentos-egress.sock";
pub const GROUP: u32 = 1200;

fn frame(stream: &mut impl BufRead, maximum: u64) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    stream.take(maximum).read_until(b'\n', &mut line)?;
    if !line.ends_with(b"\n") {
        return Err(Error::other("missing or oversized proxy frame"));
    }
    Ok(line)
}

pub fn serve() -> io::Result<()> {
    let mut port = BufReader::new(OpenOptions::new().read(true).write(true).open(PORT)?);
    let listener = UnixListener::bind(SOCKET)?;
    chown(SOCKET, Some(0), Some(GROUP))?;
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o660))?;
    for client in listener.incoming() {
        let mut client = client?;
        let timeout = Some(Duration::from_secs(2));
        client.set_read_timeout(timeout)?;
        client.set_write_timeout(timeout)?;
        let Ok(request) = frame(&mut BufReader::new(&client), 4096) else {
            continue;
        };
        port.get_mut().write_all(&request)?;
        // Framing errors terminate the channel. Never send a stale reply to the next session.
        let response = frame(&mut port, 1024 * 1024)?;
        let _ = client.write_all(&response);
    }
    Ok(())
}
