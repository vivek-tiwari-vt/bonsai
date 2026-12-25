//! Root control plane. Newline-delimited JSON-RPC over a Unix socket or stdio relay.
mod jobs;
mod shared;
mod tools;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, BufRead, BufReader, Error, Read, Result, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const SOCKET: &str = "/run/agentos/mcp.sock";
const LIMIT: u64 = 65536;

fn optional<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>> {
    args.get(key)
        .map(|v| {
            v.as_str()
                .ok_or_else(|| Error::other(format!("expected {key} string")))
        })
        .transpose()
}
fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    optional(args, key)?.ok_or_else(|| Error::other(format!("missing {key}")))
}
fn number(args: &Value, key: &str, default: u64) -> Result<u64> {
    args.get(key)
        .map(|v| {
            v.as_u64()
                .ok_or_else(|| Error::other("expected positive integer"))
        })
        .unwrap_or(Ok(default))
}

fn frame(input: &mut impl BufRead) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_until(b'\n', &mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(Error::other("frame exceeds 64 KiB"));
    }
    if !bytes.is_empty() && bytes.last() != Some(&b'\n') {
        return Err(Error::other("incomplete frame"));
    }
    Ok(bytes)
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn valid(schema: &Value, args: &Value) -> bool {
    let Some(fields) = args.as_object() else {
        return false;
    };
    let desc = &schema["inputSchema"];
    desc["required"]
        .as_array()
        .unwrap()
        .iter()
        .all(|k| fields.contains_key(k.as_str().unwrap()))
        && fields.iter().all(|(key, value)| {
            let kind = &desc["properties"][key];
            if kind.is_null() {
                return false;
            }
            match kind["type"].as_str() {
                Some("string") => {
                    value.as_str().is_some_and(|s| {
                        kind["maxLength"]
                            .as_u64()
                            .is_none_or(|max| s.len() as u64 <= max)
                    }) && kind["enum"]
                        .as_array()
                        .is_none_or(|allowed| allowed.contains(value))
                }
                Some("integer") => value.as_u64().is_some_and(|n| {
                    n >= kind["minimum"].as_u64().unwrap_or(1)
                        && kind["maximum"].as_u64().is_none_or(|maximum| n <= maximum)
                }),
                Some("boolean") => value.is_boolean(),
                Some("array") => value
                    .as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string)),
                None => true,
                _ => false,
            }
        })
}

fn respond(registry: &jobs::Registry, state: &mut u8, request: Value) -> Option<Value> {
    let id = &request["id"];
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0"
        || method.is_none()
        || (request.get("id").is_some() && !(id.is_string() || id.is_i64() || id.is_u64()))
    {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    }
    if request.get("id").is_none() {
        if method == Some("notifications/initialized") && *state == 1 {
            *state = 2;
        }
        return None;
    }
    let params = &request["params"];
    let result = match method.unwrap() {
        "ping" => json!({}),
        "initialize" if *state == 0 => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| {
                    matches!(
                        *v,
                        "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"
                    )
                })
                .unwrap_or("2025-11-25");
            *state = 1;
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"bonsai","version":env!("CARGO_PKG_VERSION")}})
        }
        _ if *state != 2 => return Some(error(id, -32002, "Initialize the MCP connection first")),
        "tools/list" => json!({"tools":tools::list()}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(error(id, -32602, "Missing tool name"));
            };
            let Some(schema) = tools::list().iter().find(|t| t["name"] == name) else {
                return Some(error(id, -32602, "Unknown tool"));
            };
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            if !valid(schema, args) {
                return Some(error(id, -32602, "Invalid tool arguments"));
            }
            match tools::call(registry, name, args) {
                Ok(data) => {
                    // Move large transfer payloads instead of cloning them into each envelope.
                    let mut reply = json!({"content":[],"isError":false});
                    if params["_meta"]["bonsai.dev/structuredOnly"] != true {
                        reply["content"] = json!([{"type":"text","text":data.to_string()}]);
                    }
                    reply["structuredContent"] = data;
                    reply
                }
                Err(e) => json!({"content":[{"type":"text","text":e.to_string()}],"isError":true}),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    let mut reply = json!({"jsonrpc":"2.0","id":id});
    reply["result"] = result;
    Some(reply)
}

fn connection(output: UnixStream, registry: jobs::Registry) -> Result<()> {
    let timeout = Some(Duration::from_secs(120));
    output.set_read_timeout(timeout)?;
    output.set_write_timeout(timeout)?;
    session(output.try_clone()?, output, registry, false)
}

// The external port is a character device, so socket timeouts do not apply.
// Try the nonblocking operation first. Keep the same stall limit on partial frames.
struct Port(fs::File);

impl Port {
    fn transfer(
        &mut self,
        events: i16,
        mut op: impl FnMut(&mut fs::File) -> Result<usize>,
    ) -> Result<usize> {
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events,
            revents: 0,
        };
        loop {
            match op(&mut self.0) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                other => return other,
            }
            // SAFETY: poll points to one initialized record for the owned file.
            match unsafe { libc::poll(&mut poll, 1, 120000) } {
                0 => return Err(io::ErrorKind::TimedOut.into()),
                -1 => return Err(Error::last_os_error()),
                _ if poll.revents & events == 0 => return Err(io::ErrorKind::BrokenPipe.into()),
                _ => {}
            }
        }
    }
}

impl Read for Port {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.transfer(libc::POLLIN, |f| f.read(buf))
    }
}

impl Write for Port {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.transfer(libc::POLLOUT, |f| f.write(buf))
    }
    fn flush(&mut self) -> Result<()> {
        self.0.flush()
    }
}

fn session(
    input: impl Read,
    output: impl Write,
    registry: jobs::Registry,
    bridged: bool,
) -> Result<()> {
    let mut input = BufReader::with_capacity(16384, input);
    let mut output = io::BufWriter::with_capacity(65536, output);
    let mut state = 0;
    loop {
        // The sole bridge may be idle through a long model call. Only retry
        // while waiting for the first byte. Partial frames still time out.
        if bridged && let Err(e) = input.fill_buf() {
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) {
                continue;
            }
            return Err(e);
        }
        let bytes = frame(&mut input)?;
        if bytes.is_empty() {
            return Ok(());
        }
        let result = match serde_json::from_slice(&bytes) {
            Ok(req) => respond(&registry, &mut state, req),
            Err(_) => Some(error(&Value::Null, -32700, "Parse error")),
        };
        if let Some(msg) = result {
            serde_json::to_writer(&mut output, &msg)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

fn bind_ready(path: &Path) -> Result<UnixListener> {
    // Other clients can connect as soon as the socket becomes visible.
    let pending = path.with_extension("pending");
    let listener = UnixListener::bind(&pending)?;
    let published = fs::set_permissions(&pending, fs::Permissions::from_mode(0o600))
        // Publish without replacing a live server if this is a second launch.
        .and_then(|()| fs::hard_link(&pending, path));
    let _ = fs::remove_file(pending);
    published?;
    Ok(listener)
}

fn serve(path: &Path, external: bool) -> Result<()> {
    let setting = std::env::var("BONSAI_MAX_JOBS").ok();
    if let Some(count) = setting
        .as_ref()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| (299..=512).contains(n))
    {
        let mut limits = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: Before accepting requests, raise the bus soft limit only for an
        // explicitly large pool. The registry checks it against the hard limit.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limits) != 0 {
                return Err(Error::last_os_error());
            }
            let needed = 3 * count + 128;
            if limits.rlim_cur < needed && needed <= limits.rlim_max {
                limits.rlim_cur = needed;
                if libc::setrlimit(libc::RLIMIT_NOFILE, &limits) != 0 {
                    return Err(Error::last_os_error());
                }
            }
        }
    }
    let jobs = jobs::registry(setting.as_deref())?;
    // Create the socket private from the first instant, before any client threads exist.
    let mask = unsafe { libc::umask(0o077) };
    let listener = bind_ready(path);
    // Restore before spawning agentd. It creates directories the session UID must traverse.
    unsafe {
        libc::umask(mask);
    }
    let listener = listener?;
    jobs::start_monitor(&jobs);
    if external {
        // Keep the root-only Unix listener for local operators. The external
        // client no longer needs two relay threads and a socket round trip.
        let port = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/bonsai-mcp")?;
        let registry = jobs.clone();
        let input = Port(port.try_clone()?);
        thread::Builder::new().spawn(move || {
            let _ = session(input, Port(port), registry, true);
            // A disconnected external client must never expose the root console.
            std::process::exit(1);
        })?;
    }
    println!("AGENTOS_MCP_READY");
    fs::write(path.with_extension("ready"), b"")?;
    for accepted in listener.incoming() {
        let socket = accepted?;
        if Arc::strong_count(&jobs) >= 10 {
            continue;
        }
        let registry = jobs.clone();
        thread::Builder::new().spawn(move || {
            let _ = connection(socket, registry);
        })?;
    }
    Ok(())
}

fn relay(path: &Path) -> Result<()> {
    let mut socket = UnixStream::connect(path)?;
    let mut writer = socket.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut writer);
        let _ = writer.shutdown(Shutdown::Write);
    });
    io::copy(&mut socket, &mut io::stdout().lock())?;
    Ok(())
}

fn main() -> Result<()> {
    // Keep the control plane responsive when runnable sessions outnumber
    // vCPUs. This is best effort and agentd resets priority before each job.
    unsafe {
        if libc::geteuid() == 0 {
            libc::setpriority(libc::PRIO_PROCESS, 0, -18);
        }
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    match words.as_slice() {
        [] => serve(Path::new(SOCKET), false),
        ["--virtio"] => serve(Path::new(SOCKET), true),
        ["--stdio"] => relay(Path::new(SOCKET)),
        _ => Err(Error::other("usage: mcp-sysbus [--stdio|--virtio]")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_socket_accepts_early_clients_and_rejects_replacement() {
        let dir = std::env::temp_dir().join(format!("bonsai-bind-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("mcp.sock");
        let listener = bind_ready(&path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(bind_ready(&path).is_err());
        assert!(!path.with_extension("pending").exists());
        let _client = UnixStream::connect(&path).unwrap();
        listener.accept().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn capability_grants_and_desktop_modes_are_typed() {
        let tools = tools::schemas(true);
        let schema = |name: &str| tools.iter().find(|tool| tool["name"] == name).unwrap();
        for method in ["sys.proc.run", "sys.proc.spawn"] {
            let command = schema(method);
            assert_eq!(
                command["inputSchema"]["properties"]["egress"]["default"],
                false
            );
            assert!(valid(command, &json!({"program":"/bin/id"})));
            assert!(valid(command, &json!({"program":"/bin/id","egress":true})));
            assert!(valid(
                command,
                &json!({"program":"/bin/id","memory_request_bytes":1048576,"memory_limit_bytes":8388608})
            ));
            assert!(!valid(
                command,
                &json!({"program":"/bin/id","memory_limit_bytes":1048575})
            ));
            assert!(!valid(
                command,
                &json!({"program":"/bin/id","egress":"true"})
            ));
        }
        let mode = schema("sys.mode.set");
        assert!(valid(mode, &json!({"mode":"headful","backend":"virtual"})));
        assert!(valid(mode, &json!({"mode":"headless"})));
        assert!(!valid(mode, &json!({"mode":"headful","backend":"other"})));
        assert!(!valid(mode, &json!({"mode":"shell"})));
        let ui = schema("sys.ui.act");
        assert!(valid(ui, &json!({"node_id":"search","action":"submit"})));
        assert!(!valid(
            ui,
            &json!({"node_id":"search","action":"set_text","value":"é".repeat(2049)})
        ));
    }

    #[test]
    fn live_socket_protocol() {
        let (server, mut client) = UnixStream::pair().unwrap();
        let t = thread::spawn(move || connection(server, jobs::registry(None).unwrap()).unwrap());
        for msg in [
            json!({"id":1,"method":"tools/list"}),
            json!({"id":2,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
            json!({"method":"notifications/initialized"}),
            json!({"id":3,"method":"tools/list"}),
            json!({"id":4,"method":"tools/call","params":{"name":"sys.state.branch","arguments":{"snapshot":"test","count":-1}}}),
            json!({"id":5,"method":"tools/call","params":{"name":"sys.proc.inspect","arguments":{"id":7}}}),
            json!({"id":"ping","method":"ping"}),
        ] {
            let mut msg = msg;
            msg["jsonrpc"] = json!("2.0");
            writeln!(client, "{msg}").unwrap();
        }
        client.shutdown(Shutdown::Write).unwrap();
        let answers: Vec<Value> = BufReader::new(client)
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        t.join().unwrap();
        assert_eq!(answers.len(), 6);
        assert_eq!(answers[0]["error"]["code"], -32002);
        assert_eq!(answers[1]["result"]["protocolVersion"], "2025-06-18");
        assert!(answers[2]["result"]["tools"].as_array().unwrap().len() >= 17);
        assert_eq!(answers[3]["error"]["code"], -32602);
        assert_eq!(answers[4]["result"]["isError"], true);
        assert_eq!(answers[5]["id"], "ping");
    }

    #[test]
    fn bounded_framing() {
        assert!(frame(&mut vec![0; LIMIT as usize + 1].as_slice()).is_err());
        assert!(frame(&mut &b"incomplete"[..]).is_err());
    }

    #[test]
    fn port_retries_and_frames_a_nonblocking_stream() -> Result<()> {
        let (device, mut peer) = UnixStream::pair()?;
        device.set_nonblocking(true)?;
        peer.set_nonblocking(true)?;
        let mut port = Port(std::os::fd::OwnedFd::from(device).into());
        // Supply input only after EAGAIN so the poll path runs without a timer.
        let mut byte = [0];
        port.transfer(libc::POLLIN, |file| {
            let result = file.read(&mut byte);
            if result
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
            {
                peer.write_all(b"!first\nsecond\npartial")?;
                peer.shutdown(Shutdown::Write)?;
            }
            result
        })?;
        assert_eq!(byte, *b"!");
        let mut input = BufReader::with_capacity(2, port);
        assert_eq!(frame(&mut input)?, b"first\n");
        assert_eq!(frame(&mut input)?, b"second\n");
        assert!(frame(&mut input).is_err());
        assert!(frame(&mut input)?.is_empty());
        input.get_mut().write_all(b"ok")?;
        let mut reply = [0; 2];
        peer.read_exact(&mut reply)?;
        assert_eq!(reply, *b"ok");
        Ok(())
    }

    #[test]
    fn bridge_retries_only_idle_timeouts() {
        struct TimeoutOnce(bool);
        impl Read for TimeoutOnce {
            fn read(&mut self, _: &mut [u8]) -> Result<usize> {
                if std::mem::take(&mut self.0) {
                    Err(io::ErrorKind::TimedOut.into())
                } else {
                    Ok(0)
                }
            }
        }
        let input = TimeoutOnce(true)
            .chain(&b"{\"jsonrpc\":\"2.0\",\"method\":\"ping\",\"id\":1}\n{"[..])
            .chain(TimeoutOnce(true));
        let mut reply = Vec::new();
        let err = session(input, &mut reply, jobs::registry(None).unwrap(), true).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            serde_json::from_slice::<Value>(&reply).unwrap(),
            json!({"jsonrpc":"2.0","id":1,"result":{}})
        );
    }
}
