//! Scripted Firecracker endpoints exercise the real host CLI without /dev/kvm.
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn request(listener: &UnixListener, method: &str, expected: Value) -> UnixStream {
    let (stream, data) = receive(listener, method);
    if expected.is_null() {
        assert!(data.is_empty());
    } else {
        assert_eq!(serde_json::from_slice::<Value>(&data).unwrap(), expected);
    }
    stream
}

fn receive(listener: &UnixListener, method: &str) -> (UnixStream, Vec<u8>) {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(Instant::now() < deadline, "missing {method}");
        std::thread::sleep(Duration::from_millis(1));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut headers = (&mut reader).lines();
    assert_eq!(
        headers.next().unwrap().unwrap(),
        format!("{method} HTTP/1.1")
    );
    let mut len = 0;
    for line in headers {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            len = value.parse().unwrap();
        }
    }
    let mut data = vec![0; len];
    reader.read_exact(&mut data).unwrap();
    (stream, data)
}

fn reply(mut socket: UnixStream, code: u16, value: Value) {
    let body = if value.is_null() {
        String::new()
    } else {
        value.to_string()
    };
    write!(
        socket,
        "HTTP/1.1 {code} mock\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

#[test]
fn ram_boot_supplies_immutable_image_without_a_drive() {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("fc-{}-initrd", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let root = dir.join("root");
    let kernel = dir.join("kernel");
    let socket = dir.join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    fs::write(&kernel, b"test").unwrap();
    fs::write(&root, b"hsqs").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_vm-freezer"));
    command
        .arg(&socket)
        .arg("start-ram")
        .arg(&kernel)
        .arg(&root)
        .stderr(Stdio::piped());
    assert!(!command.output().unwrap().status.success());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o444)).unwrap();
    let mut child = command.spawn().unwrap();
    reply(
        request(
            &listener,
            "PUT /machine-config",
            json!({"vcpu_count":1,"mem_size_mib":128}),
        ),
        204,
        Value::Null,
    );
    let (stream, data) = receive(&listener, "PUT /boot-source");
    let body: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(body["initrd_path"], json!(root));
    assert_eq!(body["kernel_image_path"], json!(kernel));
    assert!(
        body["boot_args"]
            .as_str()
            .unwrap()
            .ends_with(" root=/dev/ram0 ro")
    );
    reply(stream, 204, Value::Null);
    reply(
        request(
            &listener,
            "PUT /actions",
            json!({"action_type":"InstanceStart"}),
        ),
        204,
        Value::Null,
    );
    assert!(child.wait().unwrap().success());
    fs::remove_dir_all(dir).unwrap();
}

fn run(case: &str) {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("fc-{}-{case}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let [source, first, second] = ["s", "a", "b"].map(|n| UnixListener::bind(dir.join(n)).unwrap());
    let root = dir.join("root");
    let state = dir.join("state");
    let memory = dir.join("ram");
    fs::write(&root, b"hsqs").unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o444)).unwrap();
    if case == "existing" {
        fs::write(&memory, b"prior data").unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_vm-freezer"));
    command
        .arg(dir.join("s"))
        .arg("branch")
        .arg(&root)
        .arg(&state)
        .arg(&memory)
        .arg(dir.join("a"));
    let child = command
        .arg(dir.join(if case == "duplicate" { "a" } else { "b" }))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut config = json!({"drives":[{"drive_id":"root","path_on_host":root,
        "is_root_device":true,"is_read_only":case != "writable"}],
        "machine-config":{"vcpu_count":1,"mem_size_mib":8}});
    if case == "extra" {
        config["drives"]
            .as_array_mut()
            .unwrap()
            .push(json!({"drive_id":"extra","is_read_only":false}));
    }
    if !matches!(case, "duplicate" | "existing") {
        reply(
            request(&source, "GET /vm/config", Value::Null),
            200,
            config.clone(),
        );
    }
    let pause = json!({"state":"Paused"});
    if !matches!(case, "duplicate" | "existing" | "writable" | "extra") {
        reply(
            request(&source, "PATCH /vm", pause.clone()),
            204,
            Value::Null,
        );
        let snapshot = request(
            &source,
            "PUT /snapshot/create",
            json!({
            "snapshot_type":"Full","snapshot_path":state,"mem_file_path":memory}),
        );
        fs::write(&state, b"state").unwrap();
        fs::File::create(&memory)
            .unwrap()
            .set_len(if case == "short" { 1 } else { 8 * 1024 * 1024 })
            .unwrap();
        reply(snapshot, 204, Value::Null);
    }
    if matches!(case, "pass" | "load" | "memory" | "resume" | "changed") {
        let load = json!({"snapshot_path":state,"mem_backend":{"backend_type":"File","backend_path":memory},"resume_vm":false});
        // Withhold both replies until both loads have arrived.
        let [a, b] = [&first, &second].map(|s| request(s, "PUT /snapshot/load", load.clone()));
        reply(a, 204, Value::Null);
        reply(b, if case == "load" { 400 } else { 204 }, Value::Null);
        reply(
            request(&first, "GET /vm/config", Value::Null),
            200,
            config.clone(),
        );
        if case != "load" {
            if case == "memory" {
                config["machine-config"]["mem_size_mib"] = json!(16);
            }
            if case == "changed" {
                fs::write(&state, b"other changed").unwrap();
            }
            reply(request(&second, "GET /vm/config", Value::Null), 200, config);
        }
    }
    if matches!(case, "pass" | "resume") {
        let [a, b] = [&first, &second].map(|s| request(s, "PATCH /vm", json!({"state":"Resumed"})));
        reply(a, 204, Value::Null);
        reply(b, if case == "resume" { 500 } else { 204 }, Value::Null);
        if case == "resume" {
            for target in [&first, &second] {
                reply(
                    request(target, "PATCH /vm", pause.clone()),
                    204,
                    Value::Null,
                );
            }
        }
    }
    drop((source, first, second));
    let output = child.wait_with_output().unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.success(), case == "pass", "{case}: {error}");
    let expected = match case {
        "pass" => {
            let result: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(result["running"], json!([dir.join("a"), dir.join("b")]));
            ""
        }
        "duplicate" => "duplicate",
        "existing" => {
            assert_eq!(fs::read(&memory).unwrap(), b"prior data");
            "fresh"
        }
        "writable" | "extra" => "read-only root",
        "short" => "snapshot size",
        "load" => "400",
        "memory" => "mismatch",
        "changed" => "changed",
        "resume" => "all targets paused again",
        _ => unreachable!(),
    };
    assert!(error.contains(expected), "{case}: {error}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn branches_from_one_full_snapshot_or_reports_the_failed_stage() {
    for case in [
        "pass",
        "duplicate",
        "existing",
        "writable",
        "extra",
        "short",
        "load",
        "memory",
        "changed",
        "resume",
    ] {
        run(case);
    }
}

#[test]
fn timeline_refuses_stale_and_unsafe_snapshots_before_resume() {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("fc-{}-timeline", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let root = dir.join("root");
    let store = dir.join("history");
    let socket = dir.join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let path = store.join("good");
    let stage = store.join(".pending-good");
    fs::create_dir(&store).unwrap();
    fs::write(&root, b"hsqs").unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o444)).unwrap();
    let command = |op: &str, label: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vm-freezer"));
        cmd.arg(&socket)
            .arg(op)
            .arg(&root)
            .arg(&store)
            .arg(label)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    };
    let rejected = |op: &str, label: &str, expected: &str| {
        let out = command(op, label).output().unwrap();
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(
            !out.status.success() && message.contains(expected),
            "{message}"
        );
    };
    fs::set_permissions(&store, fs::Permissions::from_mode(0o755)).unwrap();
    rejected("checkpoint", "good", "0700");
    fs::set_permissions(&store, fs::Permissions::from_mode(0o700)).unwrap();
    rejected("checkpoint", "../other", "invalid checkpoint label");
    let get = || request(&listener, "GET /vm/config", Value::Null);
    let mut config = json!({"drives":[{"drive_id":"root","path_on_host":root,"is_root_device":true,
        "is_read_only":true}],"machine-config":{"vcpu_count":1,"mem_size_mib":1},"network-interfaces":[{}]});
    let child = command("checkpoint", "online").spawn().unwrap();
    reply(get(), 200, config.clone());
    assert!(!child.wait_with_output().unwrap().status.success());
    config["network-interfaces"] = json!([]);
    let child = command("checkpoint", "good").spawn().unwrap();
    reply(get(), 200, config.clone());
    reply(
        request(&listener, "PATCH /vm", json!({"state":"Paused"})),
        204,
        Value::Null,
    );
    let capture = request(
        &listener,
        "PUT /snapshot/create",
        json!({
        "snapshot_type":"Full","snapshot_path":stage.join("state"),"mem_file_path":stage.join("ram")}),
    );
    fs::write(stage.join("state"), b"state").unwrap();
    fs::File::create(stage.join("ram"))
        .unwrap()
        .set_len(1024 * 1024)
        .unwrap();
    reply(capture, 204, Value::Null);
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(!stage.exists());
    rejected("checkpoint", "good", "already occupied");
    let child = command("rewind", "good").spawn().unwrap();
    reply(
        request(
            &listener,
            "PUT /snapshot/load",
            json!({
        "snapshot_path":path.join("state"),"mem_backend":{"backend_type":"File","backend_path":path.join("ram")},
        "resume_vm":false}),
        ),
        204,
        Value::Null,
    );
    config["machine-config"]["vcpu_count"] = json!(2);
    reply(get(), 200, config);
    assert!(
        String::from_utf8(child.wait_with_output().unwrap().stderr)
            .unwrap()
            .contains("left paused")
    );
    let state = path.join("state");
    fs::remove_file(&state).unwrap();
    std::os::unix::fs::symlink(&root, &state).unwrap();
    rejected("rewind", "good", "private read-only");
    fs::remove_file(&state).unwrap();
    fs::write(&state, b"other").unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o400)).unwrap();
    rejected("rewind", "good", "backing image mismatch");
    assert!(listener.accept().is_err());
    fs::remove_dir_all(dir).unwrap();
}
