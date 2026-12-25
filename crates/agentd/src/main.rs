//! Agent OS guest init. Only guests without an external MCP bridge open a recovery shell.
mod egress;
mod guard;
mod session;
use std::ffi::CStr;
use std::io::{self, Error};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::CommandExt;
use std::process::{self, Command};
use std::time::Instant;
use std::{fs, ptr};

fn mount(target: &CStr, kind: &CStr, flags: libc::c_ulong, data: &CStr) -> io::Result<()> {
    mount_source(kind, target, kind, flags, data)
}

fn mount_source(
    source: &CStr,
    target: &CStr,
    kind: &CStr,
    flags: libc::c_ulong,
    data: &CStr,
) -> io::Result<()> {
    // SAFETY: mount borrows the NUL-terminated strings for this call only.
    let result = unsafe {
        libc::mount(
            source.as_ptr(),
            target.as_ptr(),
            kind.as_ptr(),
            flags,
            data.as_ptr().cast(),
        )
    };
    if result != 0 {
        return Err(Error::other(format!(
            "mount {target:?}: {}",
            Error::last_os_error()
        )));
    }
    Ok(())
}

fn setup() -> io::Result<()> {
    let restricted = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // The kernel mounts devtmpfs before PID 1 to provide /dev/console.
    mount(c"/proc", c"proc", restricted, c"")?;
    // Apply before starting any service or untrusted job. The tiny kernel
    // otherwise permits unprivileged kernel logs and exposes kernel addresses.
    for (path, value) in [
        ("/proc/sys/kernel/dmesg_restrict", "1"),
        ("/proc/sys/kernel/kptr_restrict", "2"),
        ("/proc/sys/kernel/unprivileged_bpf_disabled", "1"),
        ("/proc/sys/fs/protected_hardlinks", "1"),
        ("/proc/sys/fs/protected_symlinks", "1"),
        ("/proc/sys/fs/protected_fifos", "2"),
        ("/proc/sys/fs/protected_regular", "2"),
    ] {
        fs::write(path, value)?;
    }
    mount(c"/sys", c"sysfs", restricted, c"")?;
    mount(c"/sys/kernel/tracing", c"tracefs", restricted, c"")?;
    fs::create_dir_all("/dev/pts")?;
    mount(
        c"/dev/pts",
        c"devpts",
        libc::MS_NOSUID | libc::MS_NOEXEC,
        c"mode=620,ptmxmode=666",
    )?;
    mount(c"/sys/fs/cgroup", c"cgroup2", restricted, c"")?;
    fs::write(
        "/sys/fs/cgroup/cgroup.subtree_control",
        "+cpu +memory +pids",
    )?;
    mount(c"/run", c"tmpfs", restricted, c"mode=755")?;
    mount(
        c"/tmp",
        c"tmpfs",
        libc::MS_NOSUID | libc::MS_NODEV,
        c"mode=1777",
    )?;
    // Optional disks change the order of VirtIO block devices.
    let args = fs::read_to_string("/proc/cmdline")?;
    let required = args
        .split_ascii_whitespace()
        .any(|arg| arg == "bonsai.workspace=required");
    let want_deps = args
        .split_ascii_whitespace()
        .any(|arg| arg == "bonsai.deps=required");
    let mut deps = false;
    let mut persistent = false;
    for (name, device) in [
        ("vdb", c"/dev/vdb"),
        ("vdc", c"/dev/vdc"),
        ("vdd", c"/dev/vdd"),
        ("vde", c"/dev/vde"),
    ] {
        let path = format!("/sys/block/{name}/serial");
        if !fs::exists(&path)? {
            continue;
        }
        match fs::read_to_string(path)?.trim() {
            "bonsai-deps" if want_deps && !deps => {
                mount_source(
                    device,
                    c"/deps",
                    c"squashfs",
                    restricted | libc::MS_RDONLY,
                    c"",
                )?;
                deps = true;
            }
            "bonsai-models" => mount_source(
                device,
                c"/models",
                c"squashfs",
                restricted | libc::MS_RDONLY,
                c"",
            )?,
            "bonsai-workspace" if required && !persistent => {
                // Check the ext4 label before mounting can replay the journal.
                let mut label = [0; 16];
                fs::File::open(format!("/dev/{name}"))?.read_exact_at(&mut label, 1024 + 120)?;
                if &label != b"BONSAI_WORKSPACE" {
                    return Err(Error::other("unexpected workspace volume label"));
                }
                fs::create_dir_all("/run/agentos/layers")?;
                mount_source(
                    device,
                    c"/run/agentos/layers",
                    c"ext4",
                    libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOATIME,
                    c"errors=remount-ro",
                )?;
                persistent = true;
            }
            _ => {}
        }
    }
    if want_deps && !deps {
        return Err(Error::other("required dependency disk missing"));
    }
    if required && !persistent {
        return Err(Error::other("required workspace disk missing"));
    }
    // VirtIO controller numbers vary with the attached disks and NICs.
    if let Ok(ports) = fs::read_dir("/sys/class/virtio-ports") {
        for port in ports {
            let port = port?;
            let name = fs::read_to_string(port.path().join("name"))?;
            let link = match name.trim() {
                "bonsai.mcp" => "/dev/bonsai-mcp",
                "bonsai.audit" => "/dev/bonsai-audit",
                "bonsai.egress" => egress::PORT,
                _ => continue,
            };
            std::os::unix::fs::symlink(port.file_name(), link)?;
        }
    }
    if args
        .split_ascii_whitespace()
        .any(|arg| arg == "bonsai.mcp=required")
        && !fs::exists("/dev/bonsai-mcp")?
    {
        return Err(Error::other("required MCP port missing"));
    }
    cow_branch::init(persistent)?;
    // Bring up both links without loading and executing BusyBox twice on cold boot.
    let control = UnixDatagram::unbound()?;
    for name in ["lo", "eth0"] {
        // SAFETY: zero is valid for ifreq. Both fixed names leave space for the NUL.
        let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
        for (dst, byte) in req.ifr_name.iter_mut().zip(name.bytes()) {
            *dst = byte as libc::c_char;
        }
        // SAFETY: the successful GET initializes the flags field used by SET.
        unsafe {
            if libc::ioctl(control.as_raw_fd(), libc::SIOCGIFFLAGS as _, &mut req) < 0 {
                let error = Error::last_os_error();
                if name == "eth0" && error.raw_os_error() == Some(libc::ENODEV) {
                    continue; // Firecracker can boot without a NIC.
                }
                return Err(error);
            }
            req.ifr_ifru.ifru_flags |= libc::IFF_UP as libc::c_short;
            if libc::ioctl(control.as_raw_fd(), libc::SIOCSIFFLAGS as _, &req) < 0 {
                return Err(Error::last_os_error());
            }
        }
    }
    Ok(())
}

fn wait_ready(child: &mut process::Child, path: &str) -> io::Result<()> {
    let start = Instant::now();
    while !fs::exists(path)? {
        if child.try_wait()?.is_some() || start.elapsed().as_secs() >= 5 {
            return Err(Error::other(format!("service unavailable: {path}")));
        }
        std::thread::sleep(std::time::Duration::from_micros(250));
    }
    Ok(())
}

fn supervise() -> io::Result<()> {
    let mut recorder = Command::new("/sbin/flight-recorder").env_clear().spawn()?;
    wait_ready(&mut recorder, "/run/agentos/recorder.pid")?;
    let mut bus_command = Command::new("/bin/mcp-sysbus");
    bus_command.env_clear();
    for option in fs::read_to_string("/proc/cmdline")?.split_ascii_whitespace() {
        // Piped serial clients cannot answer BusyBox cursor queries. Keep the
        // line discipline canonical and skip terminal editing and command echo.
        if option == "bonsai.console=pipe" {
            // SAFETY: tcgetattr initializes the termios object before use.
            unsafe {
                let mut tty = std::mem::MaybeUninit::uninit();
                if libc::tcgetattr(0, tty.as_mut_ptr()) != 0 {
                    return Err(Error::last_os_error());
                }
                let mut tty = tty.assume_init();
                tty.c_lflag &= !libc::ECHO;
                if libc::tcsetattr(0, libc::TCSANOW, &tty) != 0 {
                    return Err(Error::last_os_error());
                }
            }
        }
        if let Some(limit) = option.strip_prefix("bonsai.max_jobs=") {
            bus_command.env("BONSAI_MAX_JOBS", limit);
        }
    }
    let mut bus = bus_command.spawn()?;
    // The socket can be visible before the monitor starts and before the
    // serial marker. Never let the recovery prompt overtake that marker.
    wait_ready(&mut bus, "/run/agentos/mcp.ready")?;
    if fs::exists(egress::PORT)? {
        let mut broker = Command::new("/sbin/agentd")
            .arg("egress")
            .env_clear()
            .spawn()?;
        wait_ready(&mut broker, egress::SOCKET)?;
    }
    if fs::exists("/dev/bonsai-mcp")? {
        let port = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/bonsai-mcp")?;
        let bridge = Command::new("/bin/mcp-sysbus")
            .arg("--stdio")
            .env_clear()
            .stdin(port.try_clone()?)
            .stdout(port)
            .spawn()?;
        // An external controller owns this VM. Never fall back to a root shell.
        println!("BONSAI_BRIDGE_READY");
        reap_until(&bridge, &recorder, &bus)?;
        return Err(Error::other("MCP bridge stopped"));
    }
    loop {
        let mut command = Command::new("/bin/sh");
        // SAFETY: the child only calls setsid and the controlling-terminal ioctl before exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(Error::last_os_error());
                }
                Ok(())
            });
        }
        let shell = command
            .env_clear()
            .env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin")
            .env("HOME", "/workspace")
            .env("TERM", "vt100")
            .env("PS1", "agentos# ")
            .env("PS2", "")
            .current_dir("/workspace")
            .arg("-i")
            .spawn()?;
        reap_until(&shell, &recorder, &bus)?;
    }
}

// PID 1 inherits orphaned grandchildren as well as its direct children.
fn reap_until(
    frontend: &process::Child,
    recorder: &process::Child,
    bus: &process::Child,
) -> io::Result<()> {
    loop {
        // SAFETY: wait accepts a null status pointer when the exit code is unused.
        let pid = unsafe { libc::wait(ptr::null_mut()) };
        if pid == -1 {
            let error = Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        } else if pid as u32 == recorder.id() {
            return Err(Error::other("kernel recorder stopped"));
        } else if pid as u32 == bus.id() {
            return Err(Error::other("MCP bus stopped"));
        } else if pid as u32 == frontend.id() {
            return Ok(());
        }
    }
}

fn main() -> io::Result<()> {
    // The supervisor gets scheduling preference. User jobs always start at
    // normal priority or retain a lower priority chosen by the operator.
    unsafe {
        if libc::getpriority(libc::PRIO_PROCESS, 0) < 0
            && libc::setpriority(libc::PRIO_PROCESS, 0, 0) != 0
        {
            return Err(Error::last_os_error());
        }
    }
    // The read-only image shares one static ELF across three entry points.
    // Each still executes in its own process with the caller's privileges.
    if let Some(executable) = std::env::args_os().next() {
        match std::path::Path::new(&executable)
            .file_name()
            .and_then(|s| s.to_str())
        {
            Some("agentctl") => return agentctl::run(),
            Some("flight-recorder") => {
                return ebpf_flight_recorder::run().map_err(|e| Error::other(e.to_string()));
            }
            _ => {}
        }
    }
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|arg| arg.to_str())
    {
        Some("run") => process::exit(session::run()?),
        Some("turn") => return session::turn(),
        Some("egress") => return egress::serve(),
        Some(_) => return Err(Error::other("usage: agentd run PROGRAM [ARG ...]")),
        None => {}
    }
    if process::id() != 1 {
        return Err(Error::other("agentd must run as guest PID 1"));
    }
    let start = Instant::now();
    setup()?;
    println!("AGENTOS_INIT_US={}", start.elapsed().as_micros());
    supervise()
}
