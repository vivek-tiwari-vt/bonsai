//! Cold boot benchmark. Compile on the machine that runs the VMM.
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, thread};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn metric(log: &str, prefix: &str) -> Result<u64> {
    let value = log
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .ok_or_else(|| format!("missing {prefix}"))?;
    Ok(value
        .split_whitespace()
        .next()
        .ok_or("empty metric")?
        .parse()?)
}

fn host_rss(pid: u32) -> Result<u64> {
    if cfg!(target_os = "linux") {
        return metric(
            &std::fs::read_to_string(format!("/proc/{pid}/status"))?,
            "VmRSS:",
        );
    }
    let rss = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()?;
    if !rss.status.success() {
        return Err("ps failed to measure QEMU RSS".into());
    }
    Ok(std::str::from_utf8(&rss.stdout)?.trim().parse()?)
}

fn probe(vm: &mut Child, start: Instant) -> Result<()> {
    let spawned = start.elapsed();
    let mut input = vm.stdin.take().unwrap();
    let mut output = vm.stdout.take().unwrap();
    let (send, receive) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut buf = [0; 4096];
        loop {
            let chunk = match output.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => Ok(buf[..n].to_vec()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            let failed = chunk.is_err();
            if send.send(chunk).is_err() || failed {
                return;
            }
        }
    });
    // A single read may contain multiple phase markers, including the prompt.
    let mut pending = Vec::new().into_iter();
    let mut log = Vec::new();
    let limit = if env::args().any(|arg| arg == "--wine") {
        120
    } else {
        20
    };
    let mut until = |marker: &[u8]| -> Result<()> {
        let offset = log.len();
        let deadline = start + Duration::from_secs(limit);
        while !log[offset..].ends_with(marker) {
            if pending.len() == 0 {
                pending = receive
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|err| {
                        format!(
                            "{err} awaiting {:?} after {} bytes (+{} in this phase)",
                            String::from_utf8_lossy(marker),
                            offset,
                            log.len() - offset
                        )
                    })??
                    .into_iter();
            }
            let byte = pending.next().unwrap();
            log.push(byte);
            if byte == b'\n' {
                let line = log[..log.len() - 1].rsplit(|&b| b == b'\n').next().unwrap();
                println!("{}", String::from_utf8_lossy(line).trim_end());
                if line.starts_with(b"BONSAI_CPU_REJECTED") {
                    return Err("guest CPU admission rejected".into());
                }
            }
            if log.len() > 65536 {
                return Err("excessive console output".into());
            }
        }
        Ok(())
    };
    // Optional markers from the small HVF build, on the same launch clock.
    if env::var_os("BONSAI_BOOT_TRACE").is_some() {
        until(b"BONSAI_VMM_MAIN")?;
        let entry = start.elapsed();
        until(b"BONSAI_VMM_INIT")?;
        let setup = start.elapsed();
        eprintln!(
            "spawn_ms={:.3} vmm_main_ms={:.3} vmm_init_ms={:.3}",
            spawned.as_secs_f64() * 1000.0,
            entry.as_secs_f64() * 1000.0,
            setup.as_secs_f64() * 1000.0,
        );
    }
    until(b"AGENTOS_INIT_US=")?;
    let to_init = start.elapsed();
    until(b"AGENTOS_MCP_READY")?;
    let mcp = start.elapsed();
    until(b"agentos# ")?;
    let boot = start.elapsed();
    if env::var_os("BONSAI_BENCH_READY").is_some() {
        // Let the caller time staging through readiness before the RSS delay.
        println!("BONSAI_BENCH_READY");
    }
    thread::sleep(Duration::from_millis(200));
    let rss_kib = host_rss(vm.id())?;
    writeln!(
        input,
        "stty -echo; echo; grep -E '^Mem(Total|Available):' /proc/meminfo"
    )?;
    until(b"agentos# ")?;
    writeln!(
        input,
        "/bin/sh <<'END_PROBE'\n{}END_PROBE",
        include_str!("probe.sh")
    )?;
    until(b"agentos# ")?;
    let probes = [
        ("--cpu", include_str!("cpu.sh"), "AGENTOS_CPU_OK"),
        (
            "--wine",
            include_str!("../compat/wine-probe.sh"),
            "AGENTOS_WINE_OK",
        ),
        (
            "--compat",
            include_str!("../compat/probe.sh"),
            "AGENTOS_COMPAT_OK",
        ),
        (
            "--models",
            include_str!("../models/probe.sh"),
            "AGENTOS_MODELS_OK",
        ),
        ("--mcp", include_str!("../mcp/probe.sh"), "AGENTOS_MCP_OK"),
        (
            "--security",
            include_str!("../security_redteam/probe.sh"),
            "AGENTOS_SECURITY_OK",
        ),
        (
            "--desktop",
            include_str!("../desktop/probe.sh"),
            "AGENTOS_DESKTOP_OK",
        ),
    ];
    for (flag, script, _) in probes {
        if env::args().any(|arg| arg == flag) {
            let expanded;
            let script = if flag == "--wine" {
                let encoded = Command::new("openssl")
                    .args(["base64", "-in", "build/wincheck/wincheck.exe"])
                    .output()?;
                if !encoded.status.success() || encoded.stdout.is_empty() {
                    return Err("could not encode wincheck.exe".into());
                }
                expanded = script.replace(
                    "WINCHECK_PAYLOAD",
                    std::str::from_utf8(&encoded.stdout)?.trim(),
                );
                &expanded
            } else {
                script
            };
            writeln!(input, "/bin/sh <<'END_CHECK'\n{script}\nEND_CHECK")?;
            until(b"agentos# ")?;
        }
    }
    let branches = env::args().any(|arg| arg == "--branches");
    if branches {
        writeln!(
            input,
            "/bin/sh <<'END_BRANCH'\n{}END_BRANCH",
            include_str!("../branch_rollback/probe.sh")
        )?;
        until(b"BEGIN_RESTORE")?;
        let restore = Instant::now();
        until(b"END_RESTORE")?;
        let elapsed = restore.elapsed();
        println!("rollback_with_sha256_us={}", elapsed.as_micros());
        if elapsed >= Duration::from_millis(20) {
            return Err("rollback with integrity check exceeded 20 ms".into());
        }
        until(b"agentos# ")?;
    }
    let log = String::from_utf8(log)?;
    for (flag, _, marker) in probes {
        if env::args().any(|arg| arg == flag) && !log.contains(marker) {
            return Err(format!("{flag} probe failed").into());
        }
    }
    if !log.contains("AGENTOS_PROBE_OK") {
        return Err("guest checks failed".into());
    }
    if branches {
        if !log.contains("AGENTOS_BRANCH_OK") {
            return Err("branch checks failed".into());
        }
        for (key, expected, limit) in [
            ("create_us=", 2, 10_000),
            ("spawn_us=", 1, 25_000),
            ("discard_us=", 9, 25_000),
            ("commit_us=", 1, 25_000),
            ("rollback_us=", 2, 20_000),
        ] {
            let mut seen = 0;
            for line in log.lines() {
                if let Some(value) = line.trim_start_matches("agentos# ").strip_prefix(key) {
                    if value.parse::<u64>()? >= limit {
                        return Err(format!("{key}{value} exceeds budget").into());
                    }
                    seen += 1;
                }
            }
            if seen != expected {
                return Err(format!("unexpected count for {key}").into());
            }
        }
    }
    let init = metric(&log, "AGENTOS_INIT_US=")?;
    let total = metric(&log, "MemTotal:")?;
    let available = metric(&log, "MemAvailable:")?;
    let used = total
        .checked_sub(available)
        .ok_or("invalid memory metrics")?
        * 1024;
    println!(
        "shell_ready_ms={:.3} mcp_ready_ms={:.3} launch_to_init_done_ms={:.3} init_us={init} guest_used_bytes={used} host_rss_kib={rss_kib}",
        boot.as_secs_f64() * 1000.0,
        mcp.as_secs_f64() * 1000.0,
        to_init.as_secs_f64() * 1000.0
    );
    if env::args().any(|arg| arg == "--strict")
        && (boot >= Duration::from_millis(100) || used > 30_000_000 || init >= 15_000)
    {
        return Err("Phase 1 budget exceeded (100 ms shell, 30 MB RAM, <15 ms init)".into());
    }
    Ok(())
}

// Only bypass the shell for the exact pipe profile generated by qemu.sh.
// In particular, optional disks and channels still need its validation.
fn fixed_qemu() -> Option<Command> {
    let qemu = env::var("QEMU").ok()?;
    let kernel = env::var_os("KERNEL").unwrap_or_else(|| "build/kernel".into());
    let kernel = kernel.to_str()?;
    if kernel != "build/kernel"
        && !kernel
            .strip_prefix("build/qemu-small/install-")?
            .strip_suffix("/kernel")?
            .as_bytes()
            .iter()
            .all(u8::is_ascii_alphanumeric)
    {
        return None;
    }
    if !cfg!(all(target_os = "macos", target_arch = "aarch64"))
        || !qemu.contains("/qemu-small/")
        || env::var("ACCEL").as_deref() != Ok("hvf")
        || [
            ("GUEST_RAM", "128M"),
            ("VCPUS", "1"),
            ("MAX_JOBS", "8"),
            ("DESKTOP_IMAGE", ""),
            ("MODELS_IMAGE", ""),
            ("DEPS_SHA256", ""),
            ("AUDIT_SOCKET", ""),
            ("MCP_SOCKET", ""),
            ("EGRESS_SOCKET", ""),
            ("WORKSPACE_IMAGE", ""),
        ]
        .iter()
        .any(|(name, default)| env::var_os(name).is_some_and(|v| v != *default))
    {
        return None;
    }
    let path = env::var_os("ROOTFS_IMAGE").unwrap_or_else(|| "build/rootfs.squashfs".into());
    let root = path.to_str()?;
    if root.is_empty() || root.contains(',') {
        return None;
    }
    let mut command = Command::new(qemu);
    command
        .env("BONSAI_FOREGROUND", "1")
        .args(include_str!("hvf.args").lines().map(|arg| match arg {
            "build/kernel" => kernel.to_owned(),
            _ if arg.starts_with("console=")
                && env::var("BONSAI_TRUSTED_FIXTURE").as_deref() == Ok("1") =>
            {
                format!("{arg} bonsai.trusted_fixture=1")
            }
            _ => arg.replace("@ROOT@", root),
        }));
    Some(command)
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
    fn clock_gettime_nsec_np(clock: u32) -> u64;
    fn copyfile(src: *const i8, dst: *const i8, state: *mut std::ffi::c_void, flags: u32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

// Overlap APFS reads of the new files with process startup. This runs inside
// the install timer and never executes the VMM or changes its validation.
#[cfg(target_os = "macos")]
fn advise_staged(path: &std::ffi::OsStr) {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    // Darwin sys/fcntl.h
    #[repr(C)]
    struct ReadAdvice {
        offset: i64,
        count: i32,
    }
    const O_NOFOLLOW: i32 = 0x100;
    const O_NONBLOCK: i32 = 4;
    const F_RDADVISE: i32 = 44;
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)
    else {
        return;
    };
    let Ok(meta) = file.metadata() else { return };
    if !meta.is_file() || meta.len() == 0 {
        return;
    }
    let hint = ReadAdvice {
        offset: 0,
        count: meta.len().min(8 << 20) as i32,
    };
    // SAFETY: F_RDADVISE copies this radvisory during the call. A refused
    // hint leaves the ordinary synchronous reads in the VMM unchanged.
    unsafe { fcntl(file.as_raw_fd(), F_RDADVISE, &hint as *const ReadAdvice) };
}

// Preserve data, mode, ACLs and extended attributes without launching cp.
#[cfg(target_os = "macos")]
fn stage() -> Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let start = Instant::now();
    let mut count = 0;
    for key in ["BONSAI_HVF", "QEMU", "KERNEL", "ROOTFS_IMAGE"] {
        let Some(source) = env::var_os(format!("BONSAI_SOURCE_{key}")) else {
            continue;
        };
        if !std::fs::symlink_metadata(&source)?.is_file() {
            return Err("expected a regular install source".into());
        }
        let src = CString::new(source.as_bytes())?;
        let destination = env::var_os(key).ok_or("missing clone destination")?;
        let dst = CString::new(destination.as_bytes())?;
        // Darwin copyfile.h. Never overwrite or follow an existing destination.
        const ALL: u32 = 0xf;
        const EXCL: u32 = 1 << 17;
        const NOFOLLOW: u32 = (1 << 18) | (1 << 19);
        const CLONE_FORCE: u32 = 1 << 25;
        let ordinary =
            matches!(key, "BONSAI_HVF" | "QEMU") && env::var("VMM_COPY").as_deref() == Ok("1");
        let flags = ALL | EXCL | NOFOLLOW | if ordinary { 0 } else { CLONE_FORCE };
        // SAFETY: Both paths are NUL terminated. Null selects default copy state.
        if unsafe { copyfile(src.as_ptr(), dst.as_ptr(), std::ptr::null_mut(), flags) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if env::var_os("BONSAI_HVF").is_some() && key != "QEMU" {
            advise_staged(&destination);
        }
        count += 1;
    }
    if count > 0 {
        eprintln!(
            "staged={count} stage_ms={:.3}",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

fn boot() -> Result<()> {
    #[cfg(target_os = "macos")]
    stage()?;
    let start = Instant::now();
    #[cfg(target_os = "macos")]
    if env::var_os("BONSAI_BOOT_TRACE").is_some() && env::var_os("BONSAI_HVF").is_some() {
        // SAFETY: CLOCK_UPTIME_RAW (8) takes no user pointers.
        let origin = unsafe { clock_gettime_nsec_np(8) };
        eprintln!("hvf_origin_ns={origin}");
    }
    let mut command = if let Some(executable) = env::var_os("BONSAI_HVF") {
        // This machine has one CPU, 128 MiB and no NIC or auxiliary devices.
        if env::args()
            .skip(1)
            .any(|a| a != "--strict" && a != "--branches" && a != "--cpu")
            || env::var("ACCEL").as_deref() != Ok("hvf")
            || env::var("GUEST_RAM").is_ok_and(|s| s != "128M")
            || env::var("VCPUS").is_ok_and(|s| s != "1")
        {
            return Err("unsupported fixed HVF profile".into());
        }
        let mut command = Command::new(executable);
        command
            .arg(env::var_os("KERNEL").unwrap_or_else(|| "build/ram-kernel".into()))
            .arg(env::var_os("ROOTFS_IMAGE").unwrap_or_else(|| "build/rootfs.squashfs".into()));
        command
    } else if let Some(command) = fixed_qemu() {
        command
    } else {
        let mut command = Command::new("/bin/sh");
        command
            .arg("tests/boot_bench/qemu.sh")
            .env("QEMU_ARCH", env::consts::ARCH);
        command
    };
    let mut vm = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = probe(&mut vm, start);
    let _ = vm.kill();
    vm.wait()?;
    result
}

fn main() -> Result<()> {
    #[cfg(target_os = "macos")]
    if env::var("ACCEL").as_deref() == Ok("hvf") {
        // Match the foreground VMM's user-initiated QoS during staging and launch.
        // SAFETY: Darwin sys/qos.h, QOS_CLASS_USER_INITIATED with default priority.
        let status = unsafe { pthread_set_qos_class_self_np(0x19, 0) };
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status).into());
        }
    }
    let runs = env::var("BOOT_RUNS")
        .unwrap_or_else(|_| "1".into())
        .parse::<u32>()?;
    if runs == 0 {
        return Err("BOOT_RUNS must be positive".into());
    }
    let mut failed = 0;
    for n in 1..=runs {
        if let Err(e) = boot() {
            eprintln!("boot {n}/{runs} failed: {e}");
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!("{failed}/{runs} boots failed").into());
    }
    Ok(())
}
