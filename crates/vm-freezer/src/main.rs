//! Host-side Firecracker client. A VM's disk must be snapshotted separately.
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Duration;
mod timeline;

fn request(socket: &str, method: &str, path: &str, body: Value) -> io::Result<Value> {
    let mut stream = UnixStream::connect(socket)?;
    let timeout = Some(Duration::from_secs(30));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    // Avoid waking the VMM for each fragment of a formatted HTTP request.
    let mut message = Vec::with_capacity(512);
    write!(
        message,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n"
    )?;
    if method == "GET" {
        message.extend_from_slice(b"\r\n");
    } else {
        let data = body.to_string();
        write!(
            message,
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}",
            data.len()
        )?;
    }
    stream.write_all(&message)?;
    let mut reader = BufReader::new(stream).take(8192);
    let mut status = String::new();
    reader.read_line(&mut status)?;
    // A status line can arrive before the remaining headers. Wait for the
    // terminator on every response so a truncated 204 cannot publish a clone.
    let mut size = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(Error::other("invalid Firecracker response headers"));
        }
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                if size.is_some() {
                    return Err(Error::other("duplicate response length"));
                }
                size = Some(value.trim().parse::<usize>().map_err(Error::other)?);
            }
        }
    }
    let length = size.unwrap_or_default();
    if length > 65536 {
        return Err(Error::other("excessive Firecracker response length"));
    }
    let mut bytes = vec![0; length];
    reader.into_inner().read_exact(&mut bytes)?;
    match status.split_ascii_whitespace().nth(1) {
        Some("204") if method != "GET" && length == 0 => Ok(Value::Null),
        Some("200") if method == "GET" => Ok(serde_json::from_slice(&bytes)?),
        _ => Err(Error::other(format!(
            "Firecracker {path}: {}",
            status.trim()
        ))),
    }
}

fn load(socket: &str, state: &str, memory: &str, resume: bool) -> io::Result<()> {
    request(
        socket,
        "PUT",
        "/snapshot/load",
        json!({
            "snapshot_path":state,
            "mem_backend":{"backend_type":"File","backend_path":memory},
            "resume_vm":resume
        }),
    )?;
    Ok(())
}

#[derive(PartialEq)]
struct Layout {
    drive_id: String,
    cpus: u64,
    ram_bytes: u64,
}

fn config(socket: &str, root: &str, offline: bool) -> io::Result<Layout> {
    let config = request(socket, "GET", "/vm/config", Value::Null)?;
    if offline
        && !config["network-interfaces"]
            .as_array()
            .is_some_and(Vec::is_empty)
    {
        return Err(Error::other("timeline requires a disconnected guest"));
    }
    let drive = &config["drives"][0];
    let id = drive["drive_id"].as_str().unwrap_or_default();
    let machine = &config["machine-config"];
    let memory = machine["mem_size_mib"].as_u64().unwrap_or_default();
    let cpus = machine["vcpu_count"].as_u64().unwrap_or_default();
    if config["drives"].as_array().map(Vec::len) != Some(1)
        || drive["path_on_host"] != root
        || drive["is_read_only"] != true
        || drive["is_root_device"] != true
        || !drive["socket"].is_null()
        || id.is_empty()
        || ["pmem", "device-passthrough"].iter().any(|key| {
            !config[*key].is_null() && !config[*key].as_array().is_some_and(Vec::is_empty)
        })
        || !config["memory-hotplug"].is_null()
        || !config["vsock"].is_null()
        || cpus == 0
        || memory == 0
    {
        return Err(Error::other(
            "expected fixed RAM and CPUs, one read-only root drive and no other storage or vsock",
        ));
    }
    Ok(Layout {
        drive_id: id.to_owned(),
        cpus,
        ram_bytes: memory
            .checked_mul(1024 * 1024)
            .ok_or_else(|| Error::other("invalid memory size"))?,
    })
}

fn identity(meta: &fs::Metadata) -> (u64, u64, u64, i64, i64) {
    (
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}

fn immutable_root(root: &str) -> io::Result<(u64, u64, u64, i64, i64)> {
    let meta = fs::symlink_metadata(root)?;
    if !meta.is_file()
        || !meta.permissions().readonly()
        || fs::canonicalize(root)? != Path::new(root)
    {
        return Err(Error::other(
            "root must be an absolute, read-only regular file",
        ));
    }
    let mut magic = [0; 4];
    fs::File::open(root)?.read_exact(&mut magic)?;
    if &magic != b"hsqs" {
        return Err(Error::other("expected a SquashFS root"));
    }
    Ok(identity(&meta))
}

enum Boot {
    Disk,
    Profile,
    Ram,
}

fn start(socket: &str, kernel: &str, root: &str, mode: Boot) -> io::Result<()> {
    let original = immutable_root(root)?;
    if matches!(mode, Boot::Ram) && original.2 > 4 * 1024 * 1024 {
        return Err(Error::other("RAM root exceeds 4 MiB"));
    }
    if !Path::new(kernel).is_file() || fs::canonicalize(kernel)? != Path::new(kernel) {
        return Err(Error::other("use the absolute canonical guest kernel path"));
    }
    request(
        socket,
        "PUT",
        "/machine-config",
        json!({"vcpu_count":1,"mem_size_mib":128}),
    )?;
    // The x86 microVM uses VirtIO MMIO and one UART. Avoid probing
    // legacy keyboard controllers, additional UARTs and the unused PCI bus.
    let mut boot_args = String::from(
        "console=ttyS0 reboot=k panic=1 rootfstype=squashfs init=/sbin/agentd quiet pty.legacy_count=0 bonsai.console=pipe",
    );
    #[cfg(target_arch = "x86_64")]
    {
        boot_args.push_str(" pci=off i8042.nokbd i8042.noaux 8250.nr_uarts=1");
        // Nested Intel KVM can expose a retpoline guest without IBRS. Ask
        // Linux for call-depth tracking there. Preserve AMD's automatic choice.
        let vendor = std::arch::x86_64::__cpuid(0);
        if vendor.ebx.to_le_bytes() == *b"Genu"
            && vendor.edx.to_le_bytes() == *b"ineI"
            && vendor.ecx.to_le_bytes() == *b"ntel"
        {
            boot_args.push_str(" retbleed=stuff");
        }
    }
    #[cfg(target_arch = "aarch64")]
    if std::env::var("BONSAI_TRUSTED_FIXTURE").as_deref() == Ok("1") {
        boot_args.push_str(" bonsai.trusted_fixture=1");
    }
    // The extra printk traffic changes boot time. Only a separate diagnostic
    // launch may enable it, never a timed start or a restored snapshot.
    if matches!(mode, Boot::Profile) {
        boot_args.push_str(" initcall_debug log_buf_len=512K");
    }
    let mut source = json!({"kernel_image_path":kernel});
    if matches!(mode, Boot::Ram) {
        // Feed the exact immutable SquashFS to the kernel without VirtIO disk exits.
        source["initrd_path"] = json!(root);
        boot_args.push_str(" root=/dev/ram0 ro");
    }
    source["boot_args"] = json!(boot_args);
    request(socket, "PUT", "/boot-source", source)?;
    if !matches!(mode, Boot::Ram) {
        request(
            socket,
            "PUT",
            "/drives/root",
            json!({
                "drive_id":"root","path_on_host":root,"is_root_device":true,"is_read_only":true
            }),
        )?;
    }
    if original != immutable_root(root)? {
        return Err(Error::other("root changed while configuring VM"));
    }
    request(
        socket,
        "PUT",
        "/actions",
        json!({"action_type":"InstanceStart"}),
    )?;
    Ok(())
}

fn parallel(targets: &[&str], action: impl Fn(&str) -> io::Result<()> + Sync) -> io::Result<()> {
    thread::scope(|scope| {
        let workers: Vec<_> = targets
            .iter()
            .map(|&target| {
                let worker = thread::Builder::new().spawn_scoped(scope, || action(target));
                (target, worker)
            })
            .collect();
        let errors: Vec<_> = workers
            .into_iter()
            .filter_map(|(target, worker)| {
                let result = worker.and_then(|task| {
                    task.join()
                        .unwrap_or_else(|_| Err(Error::other("worker failed")))
                });
                result.err().map(|error| format!("{target}: {error}"))
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::other(errors.join(", ")))
        }
    })
}

fn branch(source: &str, root: &str, state: &str, memory: &str, targets: &[&str]) -> io::Result<()> {
    if !(1..=128).contains(&targets.len()) {
        return Err(Error::other("expected 1 to 128 target sockets"));
    }
    let mut sockets = HashSet::new();
    for socket in std::iter::once(source).chain(targets.iter().copied()) {
        let meta = fs::metadata(socket)?;
        if !meta.file_type().is_socket() || !sockets.insert((meta.dev(), meta.ino())) {
            return Err(Error::other(format!(
                "invalid or duplicate API socket {socket}"
            )));
        }
    }
    for file in [state, memory] {
        let path = Path::new(file);
        let parent = path
            .parent()
            .ok_or_else(|| Error::other("expected absolute output path"))?;
        if Path::new(state) == Path::new(memory)
            || !path.is_absolute()
            || parent.canonicalize()? != parent
            || !matches!(fs::symlink_metadata(file), Err(e) if e.kind() == io::ErrorKind::NotFound)
            || path.file_name().is_none()
        {
            return Err(Error::other(
                "use two fresh, distinct absolute snapshot paths",
            ));
        }
    }
    let disk = || immutable_root(root);
    let original = disk()?;
    let expected = config(source, root, false)?;
    execute(&[source, "full", state, memory])?;
    let ram = fs::symlink_metadata(memory)?;
    let snapshot = fs::symlink_metadata(state)?;
    if !snapshot.is_file()
        || snapshot.len() == 0
        || !ram.is_file()
        || expected.ram_bytes != ram.len()
        || original != disk()?
    {
        return Err(Error::other("invalid snapshot size or changed root"));
    }
    // Load paused everywhere so a failure cannot release a subset of guests.
    parallel(targets, |target| {
        load(target, state, memory, false)?;
        if config(target, root, false)? != expected {
            return Err(Error::other("restored drive, CPU or memory mismatch"));
        }
        Ok(())
    })?;
    if original != disk()?
        || identity(&snapshot) != identity(&fs::symlink_metadata(state)?)
        || identity(&ram) != identity(&fs::symlink_metadata(memory)?)
    {
        return Err(Error::other("root or snapshot changed while restoring"));
    }
    if let Err(error) = parallel(targets, |target| execute(&[target, "resume"])) {
        // Even a failed response may mean the resume request was accepted.
        let rollback = match parallel(targets, |target| execute(&[target, "pause"])) {
            Ok(()) => "all targets paused again".to_string(),
            Err(e) => format!("verify target state, re-pause failed: {e}"),
        };
        return Err(Error::other(format!("resume failed: {error}, {rollback}")));
    }
    println!("{}", json!({"paused":source,"running":targets}));
    Ok(())
}

fn execute(args: &[&str]) -> io::Result<()> {
    match args {
        ["timeline", store] => timeline::list(store),
        [socket, "checkpoint", root, store, label] => {
            timeline::checkpoint(socket, root, store, label)
        }
        [socket, "rewind", root, store, label] => timeline::rewind(socket, root, store, label),
        [socket, "start", kernel, root] => start(socket, kernel, root, Boot::Disk),
        [socket, "start-profile", kernel, root] => start(socket, kernel, root, Boot::Profile),
        [socket, "start-ram", kernel, root] => start(socket, kernel, root, Boot::Ram),
        [socket, op @ ("pause" | "resume")] => {
            let state = if *op == "pause" { "Paused" } else { "Resumed" };
            request(socket, "PATCH", "/vm", json!({"state":state}))?;
            Ok(())
        }
        [socket, op @ ("full" | "diff"), state, memory] => {
            // Leave the source paused so the caller can take a matching disk checkpoint.
            execute(&[socket, "pause"])?;
            let kind = if *op == "full" { "Full" } else { "Diff" };
            request(
                socket,
                "PUT",
                "/snapshot/create",
                json!({"snapshot_type":kind,"snapshot_path":state,"mem_file_path":memory}),
            )?;
            Ok(())
        }
        [socket, "restore", state, memory] => load(socket, state, memory, true),
        [source, "branch", root, state, memory, targets @ ..] => {
            branch(source, root, state, memory, targets)
        }
        _ => Err(Error::other(
            "usage: vm-freezer timeline STORE or vm-freezer SOCKET start KERNEL ROOT|start-profile KERNEL ROOT|start-ram KERNEL ROOT|pause|resume|full STATE MEMORY|diff STATE MEMORY|restore STATE MEMORY|branch ROOT STATE MEMORY TARGET...|checkpoint ROOT STORE LABEL|rewind ROOT STORE LABEL",
        )),
    }
}

fn main() -> io::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    execute(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn requires_pause_before_snapshot_and_reports_failure() {
        let path = std::env::temp_dir().join(format!("bonsai-fc-{}", std::process::id()));
        let listener = UnixListener::bind(&path).unwrap();
        let worker = std::thread::spawn(move || {
            for (start, code) in [("PATCH /vm ", 204), ("PUT /snapshot/create ", 400)] {
                let mut conn = listener.accept().unwrap().0;
                let mut first = String::new();
                let mut reader = BufReader::new(&conn);
                reader.read_line(&mut first).unwrap();
                assert!(first.starts_with(start));
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(s) = line.strip_prefix("Content-Length: ") {
                        len = s.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let value: Value = serde_json::from_slice(&body).unwrap();
                assert!(value["state"] == "Paused" || value["snapshot_type"] == "Full");
                write!(conn, "HTTP/1.1 {code} test\r\n\r\n").unwrap();
            }
        });
        let error = execute(&[path.to_str().unwrap(), "full", "state", "mem"]).unwrap_err();
        assert!(error.to_string().contains("400"));
        worker.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
