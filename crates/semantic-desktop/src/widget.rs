//! Access only the focused window through a bounded, unprivileged AT-SPI client.
use serde_json::{Value, json};
use std::io::{self, Error, Write};
use std::process::{Command, Stdio};

const HELPER: &str = "/usr/bin/bonsai-widget";

pub fn read(focus: Option<(u64, u32)>) -> io::Result<Option<Value>> {
    let Some((window, pid)) = focus else {
        return Ok(None);
    };
    let output = Command::new(HELPER).arg(pid.to_string()).output()?;
    if output.status.code() == Some(3) {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(Error::other("accessibility query failed"));
    }
    let reply = String::from_utf8(output.stdout).map_err(Error::other)?;
    let (path, value) = reply
        .split_once('\n')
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
    if value.len() > 4096
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(Error::other("invalid or oversized field value"));
    }
    let mut child = Command::new(HELPER)
        .arg(pid.to_string())
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let sent = child.stdin.take().unwrap().write_all(value.as_bytes());
    if !child.wait()?.success() {
        return Err(Error::other("field unavailable or changed"));
    }
    sent
}

#[test]
fn rejects_stale_windows_and_invalid_text_before_dispatch() {
    let focus = Some((12, 34));
    assert!(write(focus, "atspi-13-:1.0/a", Some("x")).is_err());
    assert!(write(focus, "atspi-12-:1.0/a", Some("bad\0")).is_err());
    assert!(write(focus, "atspi-12-:1.0/a", Some(&"x".repeat(4097))).is_err());
    assert_eq!(read(None).unwrap(), None);
}
