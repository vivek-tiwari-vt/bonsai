//! Each MCP connection has a dedicated thread. Only explicit requests reuse
//! its guarded UID 1000 workspace session, and never across a branch switch.
use super::context;
use serde_json::Value;
use std::cell::RefCell;
use std::io::{self, Error, Read, Result, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Worker {
    branch: Option<String>,
    socket: UnixStream,
    frame: Vec<u8>,
    child: Child,
    last: Instant,
}

thread_local! {
    static SESSION: RefCell<Option<Worker>> = const { RefCell::new(None) };
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Let agentd release the workspace lease and collect the session cgroup.
        let _ = self.socket.shutdown(Shutdown::Write);
        let _ = self.child.wait();
    }
}

const RAW: u32 = 1 << 31;
const REQUEST: usize = 65536;
const REPLY: usize = 256 * 1024;

// Private socket only. Requests carry paths then optional contents. Replies
// carry just contents. Validate the entire frame before writing the first file.
const WRITES: u8 = 0x80;

fn pack(name: &str, value: &Value, bytes: &mut Vec<u8>) -> Option<()> {
    let (items, extra): (&[Value], &[Value]) = match name {
        "" => (value.get("contents")?.as_array()?, &[]),
        "sys.fs.transfer" => {
            let paths = value["paths"].as_array()?;
            let contents = match value.get("contents") {
                Some(v) => {
                    let writes = v.as_array()?;
                    if writes.len() != paths.len() {
                        return None;
                    }
                    writes.as_slice()
                }
                None => &[],
            };
            (paths, contents)
        }
        _ => return None,
    };
    if !(1..=64).contains(&items.len()) {
        return None;
    }
    let mut size = 0;
    for item in items.iter().chain(extra) {
        let n = item.as_str()?.len();
        if n > super::LIMIT as usize {
            return None;
        }
        size += n;
    }
    // 40 KiB fits the 256 KiB JSON reply cap even with sixfold escaping.
    let len = 1 + 2 * (items.len() + extra.len()) + size;
    if len > REQUEST || name.is_empty() && size > 40 * 1024 {
        return None;
    }
    let count = items.len() as u8 | if extra.is_empty() { 0 } else { WRITES };
    bytes.reserve(4 + len);
    bytes.extend_from_slice(&[0, 0, 0, 0, count]);
    for item in items.iter().chain(extra) {
        let text = item.as_str()?.as_bytes();
        bytes.extend_from_slice(&(text.len() as u16).to_le_bytes());
        bytes.extend_from_slice(text);
    }
    Some(())
}

fn unpack(bytes: &[u8], limit: usize) -> Result<(usize, Vec<&str>)> {
    let invalid = || Error::other("invalid transfer frame");
    let (&tag, mut rest) = bytes.split_first().ok_or_else(invalid)?;
    let count = (tag & !WRITES) as usize;
    let writes = tag & WRITES != 0;
    if !(1..=64).contains(&count) || (writes && limit != REQUEST) {
        return Err(invalid());
    }
    let n = if writes { 2 * count } else { count };
    let mut items = Vec::with_capacity(n);
    for _ in 0..n {
        let (prefix, data) = rest.split_first_chunk::<2>().ok_or_else(invalid)?;
        let len = u16::from_le_bytes(*prefix) as usize;
        if len > super::LIMIT as usize {
            return Err(invalid());
        }
        let (text, tail) = data.split_at_checked(len).ok_or_else(invalid)?;
        items.push(std::str::from_utf8(text).map_err(Error::other)?);
        rest = tail;
    }
    if !rest.is_empty() || (limit == REPLY && bytes.len() - 1 - 2 * n > 40 * 1024) {
        return Err(invalid());
    }
    Ok((count, items))
}

fn send(socket: &mut UnixStream, bytes: &mut Vec<u8>, name: &str, value: &Value) -> Result<()> {
    bytes.clear();
    if pack(name, value, bytes).is_some() {
        let len = (bytes.len() - 4) as u32;
        bytes[..4].copy_from_slice(&(len | RAW).to_le_bytes());
        return socket.write_all(bytes);
    }
    bytes.extend_from_slice(&[0; 4]);
    if name.is_empty() {
        serde_json::to_writer(&mut *bytes, value)?;
    } else {
        serde_json::to_writer(&mut *bytes, &(name, value))?;
    }
    let len = bytes.len() - 4;
    if len > REPLY {
        return Err(Error::other("workspace reply exceeds 256 KiB"));
    }
    bytes[..4].copy_from_slice(&(len as u32).to_le_bytes());
    socket.write_all(bytes)
}

// The private socket is strictly request/reply. Reuse its allocation in both directions.
fn receive<'a>(
    socket: &mut UnixStream,
    frame: &'a mut Vec<u8>,
    limit: usize,
) -> Result<(bool, &'a [u8])> {
    let mut header = [0; 4];
    socket.read_exact(&mut header)?;
    let header = u32::from_le_bytes(header);
    let size = (header & !RAW) as usize;
    if size > limit {
        return Err(Error::other("workspace frame too large"));
    }
    frame.resize(size, 0);
    let bytes = frame.as_mut_slice();
    socket.read_exact(bytes)?;
    Ok((header & RAW != 0, bytes))
}

fn response(socket: &mut UnixStream, frame: &mut Vec<u8>) -> Result<Value> {
    let (raw, bytes) = receive(socket, frame, REPLY)?;
    if !raw {
        return Ok(serde_json::from_slice(bytes)?);
    }
    let (count, items) = unpack(bytes, REPLY)?;
    let mut args = serde_json::json!({"bytes":bytes.len()-1-2*count});
    args["contents"] = Value::Array(items.into_iter().map(Value::from).collect());
    Ok(args)
}

impl Worker {
    fn start(branch: Option<&str>) -> Result<Self> {
        let (socket, child_socket) = UnixStream::pair()?;
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        socket.set_write_timeout(Some(Duration::from_secs(30)))?;
        let mut cmd = Command::new("/sbin/agentd");
        cmd.env_clear().arg("run");
        if let Some(id) = branch {
            cmd.args(["--branch", id]);
        }
        // Standard output survives unshare and seccomp. No socket gets published
        // to the workspace or passed to a user program.
        let child = cmd
            .args(["--workspace", "context-worker", "{}"])
            .stdin(Stdio::null())
            .stdout(OwnedFd::from(child_socket))
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self {
            branch: branch.map(str::to_owned),
            socket,
            frame: Vec::new(),
            child,
            last: Instant::now(),
        })
    }
}

pub fn release_index() {
    SESSION.set(None);
}

pub fn reusing(name: &str, args: &Value) -> Result<Value> {
    SESSION.with_borrow_mut(|slot| {
        let branch = args["branch"].as_str();
        if let Some(old) = slot
            && (old.branch.as_deref() != branch
                || old.last.elapsed() >= Duration::from_secs(25)
                || old.child.try_wait()?.is_some())
        {
            *slot = None;
        }
        if slot.is_none() {
            *slot = Some(Worker::start(branch)?);
        }
        let worker = slot.as_mut().unwrap();
        let result = send(&mut worker.socket, &mut worker.frame, name, args)
            .and_then(|_| response(&mut worker.socket, &mut worker.frame));
        worker.last = Instant::now();
        if result.is_err() {
            // Don't replay a write when a reply was lost.
            *slot = None;
        }
        let value = result?;
        if let Some(error) = value["error"].as_str() {
            return Err(Error::other(error.to_owned()));
        }
        Ok(value)
    })
}

pub(super) fn serve(root: &Path) -> Result<Value> {
    let mut socket = UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?);
    socket.set_read_timeout(Some(Duration::from_secs(30)))?;
    socket.set_write_timeout(Some(Duration::from_secs(30)))?;
    let mut index = None;
    let mut frame = Vec::new();
    loop {
        let (raw, bytes) = match receive(&mut socket, &mut frame, REQUEST) {
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::UnexpectedEof
                ) =>
            {
                return Ok(Value::Null);
            }
            other => other?,
        };
        let reply = if raw {
            let (count, items) = unpack(bytes, REQUEST)?;
            let (paths, contents) = items.split_at(count);
            context::transfer_batch(root, paths, (!contents.is_empty()).then_some(contents))
        } else {
            let request: Value = serde_json::from_slice(bytes)?;
            match request[0].as_str() {
                Some("sys.fs.context") => context::request(root, &request[1], Some(&mut index)),
                Some("sys.fs.transfer") => context::transfer(root, &request[1]),
                _ => Err(Error::other("unsupported workspace request")),
            }
        };
        let value = reply.unwrap_or_else(|e| serde_json::json!({"error":e.to_string()}));
        send(&mut socket, &mut frame, "", &value)?;
    }
}

#[test]
fn private_transfer_frames_preserve_bytes_and_bounds() {
    let (mut a, mut b) = UnixStream::pair().unwrap();
    let mut frame = Vec::new();
    let value = serde_json::json!({"paths":["a","b"],"contents":["", "x\n€\0"]});
    send(&mut a, &mut frame, "sys.fs.transfer", &value).unwrap();
    let (raw, bytes) = receive(&mut b, &mut frame, REQUEST).unwrap();
    assert!(raw);
    assert_eq!(
        unpack(bytes, REQUEST).unwrap(),
        (2, vec!["a", "b", "", "x\n€\0"])
    );
    assert!(unpack(bytes, REPLY).is_err());
    for n in 0..bytes.len() {
        assert!(unpack(&bytes[..n], REQUEST).is_err());
    }
    let storage = frame.as_ptr();
    let paths = serde_json::json!({"paths":["a","b"]});
    send(&mut a, &mut frame, "sys.fs.transfer", &paths).unwrap();
    let (raw, bytes) = receive(&mut b, &mut frame, REQUEST).unwrap();
    assert!(raw);
    assert_eq!(unpack(bytes, REQUEST).unwrap(), (2, vec!["a", "b"]));
    assert_eq!(frame.as_ptr(), storage);
    let reply = serde_json::json!({"contents":value["contents"],"bytes":6});
    send(&mut a, &mut frame, "", &reply).unwrap();
    assert_eq!(response(&mut b, &mut frame).unwrap(), reply);
    for malformed in [
        &[0][..],
        &[65],
        &[1, 2, 0, 0],
        &[1, 1, 0, 255],
        &[1, 0, 0, 1],
    ] {
        assert!(unpack(malformed, REPLY).is_err());
    }
    let oversized = serde_json::json!({"contents": ["\0".repeat(32768), "\0".repeat(32768)]});
    assert!(send(&mut a, &mut frame, "", &oversized).is_err());
}

#[test]
fn bounded_frames_cannot_mix_transfer_and_search() {
    let (mut a, mut b) = UnixStream::pair().unwrap();
    let mut frame = Vec::new();
    let value = serde_json::json!({"query":"x\ny"});
    send(&mut a, &mut frame, "sys.fs.context", &value).unwrap();
    let (raw, bytes) = receive(&mut b, &mut frame, REQUEST).unwrap();
    assert!(!raw);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        serde_json::json!(["sys.fs.context", value])
    );
    a.write_all(&65537u32.to_le_bytes()).unwrap();
    assert!(receive(&mut b, &mut frame, 65536).is_err());
}
