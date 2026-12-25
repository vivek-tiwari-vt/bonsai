//! Access only the focused window through a bounded, unprivileged AT-SPI client.
use serde_json::{Value, json};
use std::io::{self, Error, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::time::Duration;

fn request(pid: u32, path: &str, text: &str) -> io::Result<String> {
    let mut socket = UnixStream::connect(format!("/run/editor-{pid}"))?;
    let timeout = Some(Duration::from_millis(1200));
    socket.set_read_timeout(timeout)?;
    socket.set_write_timeout(timeout)?;
    write!(socket, "{path}\n{text}")?;
    socket.shutdown(Shutdown::Write)?;
    let mut reply = String::new();
    socket.take(4611).read_to_string(&mut reply)?;
    if reply.len() > 4610 {
        return Err(Error::other("oversized accessibility reply"));
    }
    Ok(reply)
}

pub fn read(focus: Option<(u64, u32)>) -> io::Result<Option<Value>> {
    let Some((window, pid)) = focus else {
        return Ok(None);
    };
    let reply = match request(pid, "", "") {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(s) if s == "N" => return Ok(None),
        result => result?,
    };
    let (path, value) = reply
        .strip_prefix('R')
        .and_then(|s| s.split_once('\n'))
        .filter(|(path, value)| !path.is_empty() && path.len() <= 512 && value.len() <= 4096)
        .ok_or_else(|| Error::other("invalid accessibility reply"))?;
    Ok(Some(json!({
        "node_id":format!("atspi-{window}-{path}"), "parent":format!("window-{window}"),
        "label":"Focused text", "role":"TextInput", "actions":["set_text"], "value":value
    })))
}

pub fn write(focus: Option<(u64, u32)>, id: &str, text: Option<&str>) -> io::Result<()> {
    let (window, pid) = focus.ok_or_else(|| Error::other("no focused application"))?;
    let path = id
        .strip_prefix(&format!("atspi-{window}-"))
        .ok_or_else(|| Error::other("window focus changed"))?;
    let value = text.ok_or_else(|| Error::other("missing value"))?;
    if path.is_empty()
        || path.len() > 512
        || path.chars().any(char::is_control)
        || value.len() > 4096
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(Error::other("invalid or oversized field value"));
    }
    if request(pid, path, value)? != "W" {
        return Err(Error::other("field unavailable or changed"));
    }
    Ok(())
}

#[test]
fn rejects_stale_windows_and_invalid_text_before_dispatch() {
    let focus = Some((12, 34));
    assert!(write(focus, "atspi-13-:1.0/a", Some("x")).is_err());
    assert!(write(focus, "atspi-12-:1.0/a", Some("bad\0")).is_err());
    assert!(write(focus, "atspi-12-:1.0/a", Some(&"x".repeat(4097))).is_err());
    assert_eq!(read(None).unwrap(), None);
}
