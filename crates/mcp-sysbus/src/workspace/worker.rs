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

fn send(socket: &mut UnixStream, name: &str, value: &Value) -> Result<()> {
    let mut bytes = Vec::from([0; 4]);
    if name.is_empty() {
        serde_json::to_writer(&mut bytes, value)?;
    } else {
        serde_json::to_writer(&mut bytes, &(name, value))?;
    }
    let len = bytes.len() - 4;
    if len > 256 * 1024 {
        return Err(Error::other("workspace reply exceeds 256 KiB"));
    }
    bytes[..4].copy_from_slice(&(len as u32).to_le_bytes());
    socket.write_all(&bytes)
}

fn receive(socket: &mut UnixStream, limit: usize) -> Result<Value> {
    let mut header = [0; 4];
    socket.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header) as usize;
    if size > limit {
        return Err(Error::other("workspace frame too large"));
    }
    let mut bytes = vec![0; size];
    socket.read_exact(&mut bytes)?;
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
        let result = send(&mut worker.socket, name, args)
            .and_then(|_| receive(&mut worker.socket, 256 * 1024));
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
        let request = match receive(&mut socket, 65536) {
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
