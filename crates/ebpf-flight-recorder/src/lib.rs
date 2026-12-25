//! Supervisor-only kernel tracing for the guest's unprivileged session UID.
#[path = "../../ebpf-probes/src/event.rs"]
mod event;

use aya::maps::{PerCpuArray, RingBuf};
use aya::programs::{CgroupAttachMode, CgroupSockAddr};
use aya::{Ebpf, programs::TracePoint};
use event::Event;
use serde_json::json;
use std::borrow::Cow;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

fn text(bytes: &[u8]) -> Cow<'_, str> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end])
}

fn destination(data: &[u8; 128]) -> String {
    let port = u16::from_be_bytes([data[2], data[3]]);
    match u16::from_ne_bytes([data[0], data[1]]) as i32 {
        libc::AF_INET => format!(
            "{}:{port}",
            Ipv4Addr::new(data[4], data[5], data[6], data[7])
        ),
        libc::AF_INET6 => format!(
            "[{}]:{port}",
            Ipv6Addr::from(<[u8; 16]>::try_from(&data[8..24]).unwrap())
        ),
        family => format!("family={family}"),
    }
}

fn encode(line: &mut Vec<u8>, e: &Event) -> io::Result<()> {
    line.clear();
    let (kind, target) = match e.kind {
        1 => ("exec", text(&e.data)),
        2 => ("open", text(&e.data)),
        3 => ("unlink", text(&e.data)),
        4 => ("connect", Cow::Owned(destination(&e.data))),
        5 => ("fork", Cow::Owned(e.flags.to_string())),
        _ => return Err(io::Error::other("unknown event type")),
    };
    // Preserve the sorted wire format without a per-event JSON map. Both
    // agent-controlled strings still go through the JSON encoder.
    write!(line, r#"{{"cgroup":{},"comm":"#, e.cgroup)?;
    serde_json::to_writer(&mut *line, &text(&e.comm))?;
    write!(
        line,
        r#","flags":{},"op":"{kind}","pid":{},"target":"#,
        e.flags, e.pid
    )?;
    serde_json::to_writer(&mut *line, &target)?;
    writeln!(line, r#","tid":{},"time_ns":{}}}"#, e.tid, e.time_ns)
}

#[test]
fn reused_lines_match_json_for_all_trace_types() {
    let mut line = Vec::new();
    let mut e = Event {
        time_ns: u64::MAX,
        cgroup: 42,
        pid: 9,
        tid: 10,
        kind: 0,
        flags: u32::MAX,
        comm: *b"sh\n\"\\\xff\0ignored!!",
        data: [b'\t'; 128],
    };
    for (kind, op) in [
        (1, "exec"),
        (2, "open"),
        (3, "unlink"),
        (4, "connect"),
        (5, "fork"),
    ] {
        e.kind = kind;
        let target = match kind {
            1 => "\t".repeat(128),
            2 | 3 => {
                e.data[..8].copy_from_slice(b"\"\n\\\xff\r\0zz");
                "\"\n\\�\r".to_owned()
            }
            4 => {
                e.data[..2].copy_from_slice(&(libc::AF_INET as u16).to_ne_bytes());
                e.data[2..8].copy_from_slice(&[1, 187, 192, 0, 2, 1]);
                "192.0.2.1:443".to_owned()
            }
            _ => e.flags.to_string(),
        };
        encode(&mut line, &e).unwrap();
        let record = json!({"time_ns":e.time_ns,"cgroup":e.cgroup,"pid":e.pid,"tid":e.tid,
            "comm":"sh\n\"\\�","op":op,"target":target,"flags":e.flags});
        assert_eq!(line, format!("{record}\n").as_bytes());
    }
    e.kind = 6;
    assert!(encode(&mut line, &e).is_err());
    assert!(line.is_empty());
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut bpf = Ebpf::load_file("/lib/agentos/probes")?;
    let root = fs::File::open("/sys/fs/cgroup")?;
    for name in ["guard4", "guard6", "udp4", "udp6"] {
        let guard: &mut CgroupSockAddr =
            bpf.program_mut(name).ok_or("missing guard")?.try_into()?;
        guard.load()?;
        guard.attach(&root, CgroupAttachMode::Single)?;
    }
    for (name, category, point) in [
        ("exec", "syscalls", "sys_enter_execve"),
        ("open", "syscalls", "sys_enter_openat"),
        ("unlink", "syscalls", "sys_enter_unlinkat"),
        ("connect", "syscalls", "sys_enter_connect"),
        ("fork", "sched", "sched_process_fork"),
    ] {
        let probe: &mut TracePoint = bpf.program_mut(name).ok_or("missing probe")?.try_into()?;
        probe.load()?;
        probe
            .attach(category, point)
            .map_err(|e| format!("attach {point}: {e}"))?;
    }
    let mut events = RingBuf::try_from(bpf.take_map("EVENTS").ok_or("missing event map")?)?;
    let lost = PerCpuArray::<_, u64>::try_from(bpf.take_map("LOST").ok_or("missing loss map")?)?;
    const LOSS: &str = "/run/agentos/flight.dropped";
    fs::write(LOSS, "0")?;
    let mut reported = 0;
    const LOG: &str = "/run/agentos/flight.jsonl";
    let open_log = || {
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(LOG)
    };
    let mut log = open_log()?;
    // Only the recorder can write the optional host-owned audit stream.
    let mut audit = if fs::exists("/dev/bonsai-audit")? {
        let mut port = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/bonsai-audit")?;
        port.write_all(b"{\"guest_dropped_events\":0}\n")?;
        Some(port)
    } else {
        None
    };
    let mut bytes = log.metadata()?.len();
    let pollfd = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut fds = [
        pollfd(events.as_raw_fd()),
        pollfd(audit.as_ref().map_or(-1, AsRawFd::as_raw_fd)),
    ];
    let mut finishing = false;
    let mut forwarded = 0u64;
    let mut line = Vec::with_capacity(256);
    fs::write("/run/agentos/recorder.pid", std::process::id().to_string())?;
    loop {
        // An exact 1024-event batch needs one more nonblocking check for EOF.
        let timeout = if finishing { 0 } else { -1 };
        // SAFETY: poll borrows the initialized array. It ignores negative fds.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error.into());
        }
        if fds[1].revents != 0 {
            let mut request = [0];
            audit
                .as_mut()
                .ok_or("audit unavailable")?
                .read_exact(&mut request)?;
            if request != *b"F" {
                return Err("unexpected audit control".into());
            }
            finishing = true;
            fds[1].fd = -1;
        }
        let mut drained = false;
        // Sample even if producers keep the ring continuously readable.
        for _ in 0..1024 {
            let Some(item) = events.next() else {
                drained = true;
                break;
            };
            if item.len() != size_of::<Event>() {
                return Err("invalid trace record".into());
            }
            // SAFETY: the length is checked and every bit pattern is valid in the integer-only record.
            let e = unsafe { item.as_ptr().cast::<Event>().read_unaligned() };
            encode(&mut line, &e)?;
            // Agent-controlled event rates must not exhaust the supervisor's tmpfs.
            if bytes + line.len() as u64 > 2 * 1024 * 1024 {
                fs::rename(LOG, "/run/agentos/flight.previous.jsonl")?;
                log = open_log()?;
                bytes = 0;
            }
            log.write_all(&line)?;
            if let Some(port) = &mut audit {
                port.write_all(&line)?;
                forwarded += 1;
            }
            bytes += line.len() as u64;
        }
        let total = lost.get(&0, 0)?.iter().sum::<u64>();
        if total != reported {
            fs::write("/run/agentos/flight.tmp", total.to_string())?;
            fs::rename("/run/agentos/flight.tmp", LOSS)?;
            if let Some(port) = &mut audit {
                writeln!(port, "{}", json!({"guest_dropped_events":total}))?;
            }
            reported = total;
        }
        if finishing && drained {
            let mut port = audit.take().ok_or("audit unavailable")?;
            writeln!(
                port,
                "{}",
                json!({"audit_end":forwarded,"guest_dropped_events":total})
            )?;
            // Keep the kernel guards attached until the host terminates the VM.
            finishing = false;
        }
    }
}
