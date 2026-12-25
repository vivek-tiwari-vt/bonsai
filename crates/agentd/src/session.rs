//! One command per session. The guest operator owns the console and the limits.
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Error};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt, chown};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{self, Command, ExitStatus};
use std::{env, ptr};

fn limit(name: &str, default: u64) -> io::Result<u64> {
    match env::var(name) {
        Ok(value) => value
            .parse()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::other(format!("invalid {name}"))),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(Error::other(error)),
    }
}

// Only used by the single-threaded, freshly exec'd session supervisor.
fn fork_wait(child: impl FnOnce() -> io::Result<i32>) -> io::Result<i32> {
    // CLONE_NEWPID applies to the next child. Keep this supervisor outside
    // the namespace and let its direct child become PID 1 without a relay.
    // SAFETY: No other threads or children exist in this supervisor.
    if unsafe { libc::unshare(libc::CLONE_NEWPID) } < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: No other threads exist or hold library locks in this process.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(Error::last_os_error());
    }
    if pid == 0 {
        let code = child().unwrap_or_else(|e| {
            eprintln!("agentd: {e}");
            1
        });
        // SAFETY: A child must never run the supervisor's teardown.
        unsafe { libc::_exit(code) };
    }
    let mut raw = 0;
    // SAFETY: wait for this specific child with a valid status pointer.
    while unsafe { libc::waitpid(pid, &mut raw, 0) } < 0 {
        let error = Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    let status = ExitStatus::from_raw(raw);
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

fn execute(group: &Path) -> io::Result<i32> {
    let mut args = env::args_os().skip(2).peekable();
    let branch = if args.peek().is_some_and(|a| a == "--branch") {
        args.next();
        Some(
            args.next()
                .and_then(|s| s.into_string().ok())
                .ok_or_else(|| Error::other("missing branch ID"))?,
        )
    } else {
        None
    };
    let desktop = args.peek().is_some_and(|a| a == "--desktop");
    if desktop {
        args.next();
        if !Path::new("/desktop/workspace").is_dir() {
            return Err(Error::other("desktop runtime unavailable"));
        }
    }
    let wayland = args.peek().is_some_and(|a| a == "--wayland");
    if wayland {
        args.next();
        if !desktop {
            return Err(Error::other("--wayland requires --desktop"));
        }
    }
    let allow_egress = args.peek().is_some_and(|a| a == "--egress");
    if allow_egress {
        args.next();
        if !fs::exists(super::egress::SOCKET)? {
            return Err(Error::other("host egress channel is unavailable"));
        }
    }
    if args.peek().is_none() {
        return Err(Error::other(
            "usage: agentd run [--branch ID] [--desktop [--wayland]] [--egress] PROGRAM [ARG ...]",
        ));
    }
    let (lease, workspace) = cow_branch::session(branch.as_deref())?;
    let memory = limit("AGENT_MEMORY_BYTES", 64 * 1024 * 1024)?;
    let pids = limit("AGENT_PIDS", 64)?;
    let quota = limit("AGENT_CPU_US", 50_000)?;
    fs::write(group.join("memory.max"), memory.to_string())?;
    fs::write(group.join("pids.max"), pids.to_string())?;
    fs::write(group.join("cpu.max"), format!("{quota} 100000"))?;
    if env::var_os("AGENT_CPU_WEIGHT").is_some() {
        let weight = limit("AGENT_CPU_WEIGHT", 100)?;
        fs::write(group.join("cpu.weight"), weight.to_string())?;
    }

    let procs = File::options()
        .write(true)
        .open(group.join("cgroup.procs"))?;
    fork_wait(move || {
        // The supervisor outside the cgroup keeps the shared lease until waitpid.
        // SAFETY: both descriptors are live and "0" enrolls this child.
        unsafe {
            if libc::write(procs.as_raw_fd(), b"0".as_ptr().cast(), 1) != 1 {
                return Err(Error::last_os_error());
            }
        }
        drop(procs);
        drop(lease);
        let null = File::open("/dev/null")?;
        let namespaces = libc::CLONE_NEWNS | libc::CLONE_NEWIPC | libc::CLONE_NEWNET;
        // SAFETY: replace inherited stdin (possibly the metrics channel) and
        // isolate the launcher before any mount changes or workload forks.
        unsafe {
            if libc::dup2(null.as_raw_fd(), 0) < 0 || libc::unshare(namespaces) < 0 {
                return Err(Error::last_os_error());
            }
        }
        drop(null);
        super::mount_source(c"none", c"/", c"", libc::MS_REC | libc::MS_PRIVATE, c"")?;
        env::set_current_dir(workspace)?;
        turn(args, desktop, wayland, allow_egress)?;
        Ok(0)
    })
}

pub fn run() -> io::Result<i32> {
    if !Path::new("/run/agentos/recorder.pid").exists() {
        return Err(Error::other("kernel recorder unavailable"));
    }
    let group = Path::new("/sys/fs/cgroup").join(format!("session-{}", process::id()));
    fs::create_dir(&group)?;
    let result = execute(&group);
    // The MCP supervisor lends us a datagram socket on stdin. execute() replaces
    // the workload's stdin with /dev/null and clears its environment.
    if env::var_os("AGENT_REPORT_PEAK").is_some()
        && let Ok(peak) = fs::read(group.join("memory.peak"))
    {
        // SAFETY: peak is valid for this synchronous send. Missing telemetry
        // forces conservative admission without changing the job's exit code.
        unsafe {
            libc::send(
                0,
                peak.as_ptr().cast(),
                peak.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            );
        }
    }
    // Terminating the PID namespace leader also terminates all of its descendants.
    fs::remove_dir(group)?;
    result
}

fn private_desktop_runtime(flags: libc::c_ulong, wayland: bool) -> io::Result<()> {
    // Pin only the display socket before hiding /run. The desktop user's IPC,
    // D-Bus and semantic control sockets must never enter an app's namespace.
    let display = if wayland {
        let path = if Path::new("/usr/bin/niri").exists() {
            c"/run/user/wayland-1"
        } else {
            c"/run/user/bonsai"
        };
        // SAFETY: O_PATH pins the socket inode without opening it as a regular file.
        let fd = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(Error::other(format!(
                "pin Wayland socket: {}",
                Error::last_os_error()
            )));
        }
        // SAFETY: open returned an owned descriptor. File closes it after the bind.
        let socket = unsafe { File::from_raw_fd(fd) };
        let info = socket.metadata()?;
        if !info.file_type().is_socket() || info.uid() != 1001 || info.nlink() != 1 {
            return Err(Error::other("invalid desktop display socket"));
        }
        Some(socket)
    } else {
        None
    };
    super::mount(c"/run", c"tmpfs", flags, c"mode=755")?;
    if let Some(socket) = display {
        let source = std::ffi::CString::new(format!("/proc/self/fd/{}", socket.as_raw_fd()))?;
        fs::create_dir("/run/user")?;
        fs::set_permissions("/run/user", fs::Permissions::from_mode(0o700))?;
        let path = "/run/user/wayland-0";
        File::create(path)?;
        super::mount_source(&source, c"/run/user/wayland-0", c"", libc::MS_BIND, c"")?;
        // Only the private runtime is traversable by UID 1000. The original
        // /run/user remains mode 0700 and belongs to the compositor's UID 1001.
        chown(path, None, Some(1000))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o770))?;
        chown("/run/user", Some(1000), Some(1000))?;
    }
    Ok(())
}

fn turn(
    mut args: impl Iterator<Item = OsString>,
    desktop: bool,
    wayland: bool,
    allow_egress: bool,
) -> io::Result<()> {
    if process::id() != 1 {
        return Err(Error::other("turn requires a new PID namespace"));
    }
    // A control client may use a private umask. The session must traverse its mountpoints.
    // SAFETY: the namespace init is still single-threaded.
    unsafe {
        libc::umask(0o022);
    }
    // sysfs binds its network view at mount time, before entering this namespace.
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    // Only the new namespace init can mount a procfs for its own PID namespace.
    super::mount(c"/proc", c"proc", flags, c"")?;
    // Hide all sibling mounts and expose only the leased directory as /workspace.
    let private = libc::MS_NOSUID | libc::MS_NODEV;
    let destination = if desktop {
        c"/desktop/workspace"
    } else {
        super::mount(c"/desktop", c"tmpfs", flags, c"mode=000")?;
        super::mount(c"/run", c"tmpfs", private | libc::MS_NOEXEC, c"mode=755")?;
        fs::create_dir_all("/run/agentos/current")?;
        c"/run/agentos/current"
    };
    // SAFETY: the source is the pinned working directory and both strings are static.
    if unsafe {
        libc::mount(
            c".".as_ptr(),
            destination.as_ptr(),
            ptr::null(),
            libc::MS_BIND,
            ptr::null(),
        )
    } != 0
    {
        return Err(Error::last_os_error());
    }
    if desktop {
        std::os::unix::fs::chroot("/desktop")?;
        env::set_current_dir("/")?;
        super::mount(c"/proc", c"proc", flags, c"")?;
        private_desktop_runtime(private | libc::MS_NOEXEC, wayland)?;
    }
    super::mount(c"/sys", c"sysfs", flags, c"")?;
    super::mount(c"/sys/fs/cgroup", c"cgroup2", flags, c"")?;
    super::mount(c"/tmp", c"tmpfs", private, c"mode=1777")?;
    env::set_current_dir("/workspace")?;
    let group = super::egress::GROUP;
    let grants = usize::from(allow_egress);
    // SAFETY: the single-threaded namespace init permanently drops guest root privileges.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
            || libc::setgroups(grants, &group) != 0
            || libc::setgid(1000) != 0
            || libc::setuid(1000) != 0
        {
            return Err(Error::last_os_error());
        }
    }
    super::guard::install()?;
    let program = args.next().ok_or_else(|| Error::other("missing program"))?;
    if program == "--workspace" {
        // Handle the request only here, after dropping privileges and installing
        // seccomp. This avoids another exec and a package PATH scan per batch.
        let (Some(name), Some(payload), None) = (args.next(), args.next(), args.next()) else {
            return Err(Error::other("expected workspace tool and arguments"));
        };
        let name = name.to_str().ok_or_else(|| Error::other("invalid tool"))?;
        let result = mcp_sysbus::workspace::run(
            Path::new("/workspace"),
            name,
            &serde_json::from_slice(payload.as_encoded_bytes())?,
        )?;
        println!("{result}");
        return Ok(());
    }
    let mut command = Command::new(program);
    command.env_clear().env("HOME", "/workspace");
    if allow_egress {
        command.env("AGENTOS_EGRESS", "1");
    }
    if desktop {
        command.env("AGENTOS_DESKTOP", "1");
    }
    if wayland {
        command
            .env("WAYLAND_DISPLAY", "wayland-0")
            .env("XDG_RUNTIME_DIR", "/run/user");
    }
    if let Ok(value) = env::var("AGENT_SHARED_FD") {
        let fd = value.parse::<i32>().map_err(Error::other)?;
        // The guard marks every extra descriptor close-on-exec. Restore only
        // the approved read-only object after checking kernel-enforced seals.
        let seals =
            libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        // SAFETY: fcntl validates the descriptor in this single-threaded process.
        unsafe {
            let actual = libc::fcntl(fd, libc::F_GET_SEALS);
            if fd < 3
                || actual < 0
                || actual & seals != seals
                || libc::fcntl(fd, libc::F_GETFL) & libc::O_ACCMODE != libc::O_RDONLY
                || libc::fcntl(fd, libc::F_SETFD, 0) < 0
            {
                return Err(Error::other("invalid shared context"));
            }
        }
        command.env("BONSAI_SHARED_PATH", format!("/proc/self/fd/{fd}"));
    }
    Err(command
        .env("PATH", mcp_sysbus::session_path())
        .args(args)
        .exec())
}
