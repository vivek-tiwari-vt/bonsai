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
const BAD_REQUEST: &[u8] =
    b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";
const FORBIDDEN: &[u8] =
    b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";

// The socket accepts one bodyless, origin-form GET. Only the opaque handle
// and exact destination cross the VM boundary. The host constructs the TLS request.
fn http_request(first: &[u8], reader: impl BufRead) -> Option<Vec<u8>> {
    let path = std::str::from_utf8(first)
        .ok()?
        .strip_prefix("GET ")?
        .strip_suffix(" HTTP/1.1\r\n")?;
    if !path.starts_with('/') || !path.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let mut headers = reader.take(4096u64.checked_sub(first.len() as u64)?);
    let mut host = None;
    let mut handle = None;
    loop {
        let mut line = String::new();
        headers.read_line(&mut line).ok()?;
        let line = line.strip_suffix("\r\n")?;
        if line.is_empty() {
            break;
        }
        if !line.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
            return None;
        }
        let (key, value) = line.split_once(':')?;
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "host"
                if host.is_none()
                    && !value.is_empty()
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)) =>
            {
                host = Some(value.to_owned())
            }
            "authorization" if handle.is_none() => {
                handle = Some(value.strip_prefix("Bearer ")?.to_owned())
            }
            "accept" | "accept-encoding" | "user-agent" | "connection" => {}
            _ => return None,
        }
    }
    let handle = handle?;
    let id = handle.strip_prefix("agentos_secret_ref://")?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return None;
    }
    let url = format!("https://{}{path}", host?);
    let request = serde_json::json!({"handle":handle, "url":url});
    let frame = format!("{request}\n").into_bytes();
    (frame.len() <= 4096).then_some(frame)
}

fn http_reply(response: &[u8], mut client: impl Write) -> io::Result<()> {
    let reply: serde_json::Value = serde_json::from_slice(response)?;
    match (reply["status"].as_u64(), reply["body"].as_str()) {
        (Some(status @ 200..=299), Some(body)) if reply["ok"] == true => write!(
            client,
            "HTTP/1.1 {status} OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
        _ => client.write_all(FORBIDDEN),
    }
}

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
    // PID 1 treats the published socket as readiness for the first MCP job.
    let pending = format!("{SOCKET}.pending");
    let listener = UnixListener::bind(&pending)?;
    chown(&pending, Some(0), Some(GROUP))?;
    fs::set_permissions(&pending, fs::Permissions::from_mode(0o660))?;
    fs::hard_link(&pending, SOCKET)?;
    fs::remove_file(pending)?;
    for client in listener.incoming() {
        let mut client = client?;
        let timeout = Some(Duration::from_secs(2));
        client.set_read_timeout(timeout)?;
        client.set_write_timeout(timeout)?;
        let mut reader = BufReader::new(&client);
        let Ok(mut request) = frame(&mut reader, 4096) else {
            continue;
        };
        let http = request.first().is_some_and(u8::is_ascii_alphabetic);
        if http {
            let Some(fetch) = http_request(&request, reader) else {
                let _ = client.write_all(BAD_REQUEST);
                continue;
            };
            request = fetch;
        }
        port.get_mut().write_all(&request)?;
        // Framing errors terminate the channel. Never send a stale reply to the next session.
        let response = frame(&mut port, 1024 * 1024)?;
        if http {
            let _ = http_reply(&response, &client);
        } else {
            let _ = client.write_all(&response);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_only_a_bounded_single_get() {
        let line = b"GET /v1/me HTTP/1.1\r\n";
        let headers =
            "Host: api.example.test\r\nAuthorization: Bearer agentos_secret_ref://test\r\n";
        let fetch = |extra: &str| http_request(line, format!("{headers}{extra}\r\n").as_bytes());
        let frame = fetch("User-Agent: caller\r\n").unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&frame).unwrap(),
            serde_json::json!({"url":"https://api.example.test/v1/me","handle":"agentos_secret_ref://test"})
        );
        for extra in [
            "host: evil.invalid\r\n",
            "Authorization: Bearer new\r\n",
            "Content-Length: 1\r\n",
            "Transfer-Encoding: chunked\r\n",
            "Cookie: data\r\n",
            "Auth: \rbroken\r\n",
        ] {
            assert!(fetch(extra).is_none());
        }
        assert!(fetch(&format!("Accept: {}\r\n", "x".repeat(4096))).is_none());
        assert!(
            http_request(
                b"GET https://api.example.test/ HTTP/1.1\r\n",
                headers.as_bytes()
            )
            .is_none()
        );
        assert!(http_request(line, headers.as_bytes()).is_none());
    }
}
