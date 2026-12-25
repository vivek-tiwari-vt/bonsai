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

// Private socket only. A count and length-prefixed UTF-8 strings precede
// the paths JSON on writes. Reads need no paths in the reply.
fn pack(name: &str, value: &Value) -> Option<Vec<u8>> {
    let items = value.get("contents")?.as_array()?;
    if !matches!(name, "" | "sys.fs.transfer") || !(1..=64).contains(&items.len()) {
        return None;
    }
    let mut size = 0;
    for item in items {
        let n = item.as_str()?.len();
        if n > super::LIMIT as usize {
            return None;
        }
        size += n;
    }
    // 40 KiB fits the 256 KiB JSON reply cap even with sixfold escaping.
    // Serialize larger replies normally to enforce the exact encoded limit.
    if name.is_empty() && size > 40 * 1024 {
        return None;
    }
    // Reserve the common unescaped paths too, avoiding a full frame copy
    // when the writer appends the first byte of the JSON array.
    let paths_size = if name.is_empty() {
        0
    } else {
        let paths = value["paths"].as_array()?;
        if paths.len() != items.len() {
            return None;
        }
        1 + paths
            .iter()
            .map(|p| p.as_str().map_or(0, str::len) + 3)
            .sum::<usize>()
    };
    let mut bytes = Vec::with_capacity(5 + items.len() * 2 + size + paths_size);
    bytes.extend_from_slice(&[0, 0, 0, 0, items.len() as u8]);
    for item in items {
        let text = item.as_str()?.as_bytes();
        bytes.extend_from_slice(&(text.len() as u16).to_le_bytes());
        bytes.extend_from_slice(text);
    }
    if !name.is_empty() {
        serde_json::to_writer(&mut bytes, &value["paths"]).ok()?;
        if bytes.len() > REQUEST + 4 {
            return None;
        }
    }
    Some(bytes)
}

fn unpack(bytes: &[u8], limit: usize) -> Result<Value> {
    let invalid = || Error::other("invalid transfer frame");
    let (&count, mut rest) = bytes.split_first().ok_or_else(invalid)?;
    if !(1..=64).contains(&count) {
        return Err(invalid());
    }
    let mut contents = Vec::with_capacity(count as usize);
    let mut size = 0;
    for _ in 0..count {
        let (prefix, data) = rest.split_first_chunk::<2>().ok_or_else(invalid)?;
        let len = u16::from_le_bytes(*prefix) as usize;
        if len > super::LIMIT as usize {
            return Err(invalid());
        }
        let (text, tail) = data.split_at_checked(len).ok_or_else(invalid)?;
        contents.push(Value::from(
            std::str::from_utf8(text).map_err(Error::other)?,
        ));
        size += len;
        rest = tail;
    }
    let mut args = serde_json::json!({});
    args["contents"] = Value::Array(contents);
    if limit == REQUEST {
        args["paths"] = serde_json::from_slice(rest)?;
        Ok(Value::Array(vec![Value::from("sys.fs.transfer"), args]))
    } else if rest.is_empty() && size <= 40 * 1024 {
        args["bytes"] = Value::from(size);
        Ok(args)
    } else {
        Err(invalid())
    }
}

fn send(socket: &mut UnixStream, name: &str, value: &Value) -> Result<()> {
    if let Some(mut bytes) = pack(name, value) {
        let len = (bytes.len() - 4) as u32;
        bytes[..4].copy_from_slice(&(len | RAW).to_le_bytes());
        return socket.write_all(&bytes);
    }
    let mut bytes = Vec::from([0; 4]);
    if name.is_empty() {
        serde_json::to_writer(&mut bytes, value)?;
    } else {
        serde_json::to_writer(&mut bytes, &(name, value))?;
    }
    let len = bytes.len() - 4;
    if len > REPLY {
        return Err(Error::other("workspace reply exceeds 256 KiB"));
    }
    bytes[..4].copy_from_slice(&(len as u32).to_le_bytes());
    socket.write_all(&bytes)
}

fn receive(socket: &mut UnixStream, limit: usize) -> Result<Value> {
    let mut header = [0; 4];
    socket.read_exact(&mut header)?;
    let header = u32::from_le_bytes(header);
    let size = (header & !RAW) as usize;
    if size > limit {
        return Err(Error::other("workspace frame too large"));
    }
    let mut bytes = vec![0; size];
    socket.read_exact(&mut bytes)?;
    if header & RAW != 0 {
        return unpack(&bytes, limit);
    }
    Ok(serde_json::from_slice(&bytes)?)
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
        let result =
            send(&mut worker.socket, name, args).and_then(|_| receive(&mut worker.socket, REPLY));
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
    loop {
        let request = match receive(&mut socket, REQUEST) {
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
        let reply = match request[0].as_str() {
            Some("sys.fs.context") => context::request(root, &request[1], Some(&mut index)),
            Some("sys.fs.transfer") => context::transfer(root, &request[1]),
            _ => Err(Error::other("unsupported workspace request")),
        };
        let value = reply.unwrap_or_else(|e| serde_json::json!({"error":e.to_string()}));
        send(&mut socket, "", &value)?;
    }
}

#[test]
fn private_transfer_frames_preserve_bytes_and_bounds() {
    let (mut a, mut b) = UnixStream::pair().unwrap();
    let value = serde_json::json!({"paths":["a","b"],"contents":["", "x\n€\0"]});
    send(&mut a, "sys.fs.transfer", &value).unwrap();
    assert_eq!(
        receive(&mut b, REQUEST).unwrap(),
        serde_json::json!(["sys.fs.transfer", value])
    );
    let reply = serde_json::json!({"contents":value["contents"],"bytes":6});
    send(&mut a, "", &reply).unwrap();
    assert_eq!(receive(&mut b, REPLY).unwrap(), reply);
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
    assert!(send(&mut a, "", &oversized).is_err());
}

#[test]
fn bounded_frames_cannot_mix_transfer_and_search() {
    let (mut a, mut b) = UnixStream::pair().unwrap();
    let value = serde_json::json!({"query":"x\ny"});
    send(&mut a, "sys.fs.context", &value).unwrap();
    assert_eq!(
        receive(&mut b, 65536).unwrap(),
        serde_json::json!(["sys.fs.context", value])
    );
    a.write_all(&65537u32.to_le_bytes()).unwrap();
    assert!(receive(&mut b, 65536).is_err());
}
