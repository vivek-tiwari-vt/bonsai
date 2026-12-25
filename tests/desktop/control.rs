//! Exercise the actual desktop server, including the Niri protocol boundary.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

struct Fixture {
    proc: Child,
    dir: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.proc.kill();
        let _ = self.proc.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn request(socket: &Path, request: Value) -> Value {
    let mut client = UnixStream::connect(socket).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    writeln!(client, "{request}").unwrap();
    let mut reply = String::new();
    BufReader::new(client).read_line(&mut reply).unwrap();
    serde_json::from_str(&reply).unwrap()
}

#[test]
fn launcher_and_window_actions() {
    let dir = Path::new("/tmp").join(format!("bonsai-ui-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let socket = dir.join("ui.sock");
    let niri = dir.join("niri.sock");
    let catalog = dir.join("catalog.json");
    fs::write(
        &catalog,
        r#"[{"kind":"native","name":"Test","target":"true"}]"#,
    )
    .unwrap();
    let listener = UnixListener::bind(&niri).unwrap();
    let focused = Arc::new(AtomicBool::new(false));
    let seen = focused.clone();
    thread::spawn(move || {
        for mut peer in listener.incoming().flatten() {
            let mut line = String::new();
            BufReader::new(&peer).read_line(&mut line).unwrap();
            let action: Value = serde_json::from_str(&line).unwrap();
            let reply = if action == "Windows" {
                json!({"Ok":{"Windows":[{"title":"Editor","id":42,"is_focused":seen.load(Ordering::SeqCst)}]}})
            } else {
                assert_eq!(action, json!({"Action":{"FocusWindow":{"id":42}}}));
                seen.store(true, Ordering::SeqCst);
                json!({"Ok":"Handled"})
            };
            writeln!(peer, "{reply}").unwrap();
        }
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_semantic-desktop"));
    if std::env::var_os("BONSAI_TEST_GUI").is_none() {
        command.arg("--control-only");
    }
    let proc = command
        .env("NIRI_SOCKET", niri)
        .arg("--socket")
        .arg(&socket)
        .arg("--catalog")
        .arg(catalog)
        .spawn()
        .unwrap();
    let mut fixture = Fixture { proc, dir };
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if std::env::var_os("BONSAI_TEST_GUI").is_some() {
        thread::sleep(Duration::from_secs(2));
        assert!(fixture.proc.try_wait().unwrap().is_none());
    }
    let tree = || request(&socket, json!({"name":"sys.ui.get_tree"}));
    let act = |id, action, value| {
        request(
            &socket,
            json!({"name":"sys.ui.act",
        "arguments":{"node_id":id,"action":action,"value":value}}),
        )
    };
    assert_eq!(tree()["layout"], "dock");
    assert!(tree()["task_request"].is_null());
    assert!(act("search", "submit", "")["error"].is_string());
    assert_eq!(act("search", "set_text", "Demo")["ok"], true);
    let submitted = act("search", "submit", "")["task_request"].clone();
    assert_eq!(submitted["task"], "Demo");
    assert_eq!(tree()["task_request"], submitted);
    assert_ne!(
        act("search", "submit", "")["task_request"]["id"],
        submitted["id"]
    );
    assert_eq!(act("result", "set_text", "demo\npassed")["ok"], true);
    assert_eq!(tree()["nodes"][4]["value"], "demo\npassed");
    assert!(act("result", "submit", "")["error"].is_string());
    assert!(act("app-0", "click", "")["error"].is_string());
    assert_eq!(tree()["nodes"][0]["value"], "Demo");
    assert_eq!(act("clear", "click", "")["ok"], true);
    assert_eq!(act("tiles", "click", "")["ok"], true);
    assert_eq!(tree()["layout"], "tiles");
    assert_eq!(act("app-0", "click", "")["ok"], true);
    assert_eq!(act("window-42", "click", "")["ok"], true);
    assert!(focused.load(Ordering::SeqCst));
    assert_eq!(tree()["nodes"][6]["selected"], true);
    assert!(act("window-42", "set_text", "invalid")["error"].is_string());
    assert!(act("app-99", "click", "")["error"].is_string());
    assert!(act("search", "set_text", &"a".repeat(4100))["error"].is_string());
    assert!(fixture.proc.try_wait().unwrap().is_none());
}
