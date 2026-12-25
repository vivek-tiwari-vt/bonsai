//! Each operator connection owns a bounded set of immutable, explicitly granted objects.
use crate::{number, required};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{File, Permissions};
use std::io::{Error, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

// Connections run on dedicated threads. Disconnect drops unpublished grants automatically.
thread_local! {
    static OBJECTS: RefCell<BTreeMap<u64, File>> = const { RefCell::new(BTreeMap::new()) };
}
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn publish(args: &Value) -> Result<Value> {
    let content = required(args, "content")?;
    if content.len() > 32768 || OBJECTS.with_borrow(|objects| objects.len() >= 8) {
        return Err(Error::other("shared context limit exceeded"));
    }
    // SAFETY: the name is static and a successful call returns an owned descriptor.
    let fd = unsafe {
        libc::memfd_create(
            c"bonsai-context".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING | libc::MFD_NOEXEC_SEAL,
        )
    };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(content.as_bytes())?;
    file.set_permissions(Permissions::from_mode(0o444))?;
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
    // SAFETY: fd still belongs to file. Never publish a partially sealed object.
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
        return Err(Error::last_os_error());
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    OBJECTS.with_borrow_mut(|objects| objects.insert(id, file));
    Ok(json!({"shared_id":id, "bytes":content.len()}))
}

fn missing() -> Error {
    Error::other("no such shared context on this connection")
}

pub fn release(args: &Value) -> Result<Value> {
    let id = number(args, "shared_id", 0)?;
    OBJECTS
        .with_borrow_mut(|objects| objects.remove(&id))
        .ok_or_else(missing)?;
    Ok(json!({"released":true}))
}

pub fn attach(cmd: &mut Command, args: &Value) -> Result<()> {
    if args.get("shared_id").is_none() {
        return Ok(());
    }
    let id = number(args, "shared_id", 0)?;
    let file = OBJECTS.with_borrow(|objects| {
        let source = objects.get(&id).ok_or_else(missing)?;
        // A fresh open gives each consumer its own file offset over the same pages.
        File::open(format!("/proc/self/fd/{}", source.as_raw_fd()))
    })?;
    cmd.env("AGENT_SHARED_FD", file.as_raw_fd().to_string());
    // SAFETY: clear close-on-exec only in this child. The closure owns the open file
    // and fcntl is async-signal-safe. Other commands keep all descriptors private.
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                return Err(Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}

#[test]
fn grants_are_scoped_and_immutable() {
    let id = publish(&json!({"content":"immutable"})).unwrap()["shared_id"].clone();
    let args = json!({"shared_id":id});
    let mut command = Command::new("/bin/sh");
    command.args([
        "-ec",
        "f=/proc/self/fd/$AGENT_SHARED_FD; ! (echo changed > \"$f\") 2>/dev/null; cat \"$f\"",
    ]);
    attach(&mut command, &args).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| assert!(release(&args).is_err()));
    });
    release(&args).unwrap();
    assert!(attach(&mut Command::new("invalid"), &args).is_err());
    let result = command.output().unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"immutable");
}
