//! One command per session. The guest operator owns the console and the limits.
use std::fs::{self, File};
use std::io::{self, Error};
use std::os::fd::AsRawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{self, Command, Stdio};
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
    if args.peek().is_none() {
        return Err(Error::other(
            "usage: agentd run [--branch ID] PROGRAM [ARG ...]",
        ));
    }
    let (_lease, workspace) = cow_branch::session(branch.as_deref())?;
    let memory = limit("AGENT_MEMORY_BYTES", 64 * 1024 * 1024)?;
    let pids = limit("AGENT_PIDS", 64)?;
    let quota = limit("AGENT_CPU_US", 50_000)?;
    fs::write(group.join("memory.max"), memory.to_string())?;
    fs::write(group.join("pids.max"), pids.to_string())?;
    fs::write(group.join("cpu.max"), format!("{quota} 100000"))?;

    let procs = File::options()
        .write(true)
        .open(group.join("cgroup.procs"))?;
    let mut child = Command::new("/bin/unshare");
    child
        .args([
            "-m",
            "-p",
            "-i",
            "-n",
            "-f",
            "--mount-proc",
            "/sbin/agentd",
            "turn",
        ])
        .args(args)
        .env_clear()
        .env("PATH", "/bin:/usr/bin")
        .env("HOME", "/workspace")
        .stdin(Stdio::null())
        .current_dir(workspace);
    // SAFETY: write is async-signal-safe. "0" moves the calling child before it can fork.
    unsafe {
        child.pre_exec(move || {
            if libc::write(procs.as_raw_fd(), b"0".as_ptr().cast(), 1) != 1 {
                return Err(Error::last_os_error());
            }
            Ok(())
        });
    }
    let status = child.status()?;
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

pub fn run() -> io::Result<i32> {
    let group = Path::new("/sys/fs/cgroup").join(format!("session-{}", process::id()));
    fs::create_dir(&group)?;
    let result = execute(&group);
    // Terminating the PID namespace leader also terminates all of its descendants.
    fs::remove_dir(group)?;
    result
}

pub fn turn() -> io::Result<()> {
    if process::id() != 1 {
        return Err(Error::other("turn requires a new PID namespace"));
    }
    // sysfs binds its network view at mount time, before entering this namespace.
    let flags = libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
    super::mount(c"/sys", c"sysfs", flags, c"")?;
    super::mount(c"/sys/fs/cgroup", c"cgroup2", flags, c"")?;
    // Hide all sibling mounts and expose only the leased directory as /workspace.
    let private = libc::MS_NOSUID | libc::MS_NODEV;
    super::mount(c"/tmp", c"tmpfs", private, c"mode=1777")?;
    super::mount(c"/run", c"tmpfs", private | libc::MS_NOEXEC, c"mode=755")?;
    fs::create_dir_all("/run/agentos/current")?;
    // SAFETY: the source is the pinned working directory and both strings are static.
    if unsafe {
        libc::mount(
            c".".as_ptr(),
            c"/run/agentos/current".as_ptr(),
            ptr::null(),
            libc::MS_BIND,
            ptr::null(),
        )
    } != 0
    {
        return Err(Error::last_os_error());
    }
    env::set_current_dir("/workspace")?;
    // SAFETY: the single-threaded namespace init permanently drops guest root privileges.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
            || libc::setgroups(0, ptr::null()) != 0
            || libc::setgid(1000) != 0
            || libc::setuid(1000) != 0
        {
            return Err(Error::last_os_error());
        }
    }
    let mut args = env::args_os().skip(2);
    let program = args.next().ok_or_else(|| Error::other("missing program"))?;
    Err(Command::new(program).args(args).exec())
}
