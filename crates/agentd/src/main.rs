//! Agent OS guest init. The serial console is a trusted recovery shell.
mod egress;
mod session;
use std::ffi::CStr;
use std::io::{self, Error};
use std::os::fd::AsRawFd;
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
    // The optional desktop disk changes the order of VirtIO block devices.
    for (name, device) in [("vdb", c"/dev/vdb"), ("vdc", c"/dev/vdc")] {
        let path = format!("/sys/block/{name}/serial");
        if fs::exists(&path)? && fs::read_to_string(path)?.trim() == "bonsai-models" {
            mount_source(
                device,
                c"/models",
                c"squashfs",
                restricted | libc::MS_RDONLY,
                c"",
            )?;
            break;
        }
    }
    // VirtIO controller numbers vary with the attached disks and NICs.
    if let Ok(ports) = fs::read_dir("/sys/class/virtio-ports") {
        for port in ports {
            let port = port?;
            let name = fs::read_to_string(port.path().join("name"))?;
            let link = match name.trim() {
                "bonsai.mcp" => "/dev/bonsai-mcp",
                "bonsai.egress" => egress::PORT,
                _ => continue,
            };
            std::os::unix::fs::symlink(port.file_name(), link)?;
        }
    }
    cow_branch::init()?;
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
                return Err(Error::last_os_error());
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
    wait_ready(&mut bus, "/run/agentos/mcp.sock")?;
    if fs::exists("/dev/bonsai-mcp")? {
        let port = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/bonsai-mcp")?;
        Command::new("/bin/mcp-sysbus")
            .arg("--stdio")
            .env_clear()
            .stdin(port.try_clone()?)
            .stdout(port)
            .spawn()?;
    }
    if fs::exists(egress::PORT)? {
        Command::new("/sbin/agentd")
            .arg("egress")
            .env_clear()
            .spawn()?;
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
        // PID 1 also inherits orphaned grandchildren. Reap them while the shell runs.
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
            } else if pid as u32 == shell.id() {
                break;
            }
        }
    }
}

fn main() -> io::Result<()> {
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
