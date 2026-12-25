//! The production preview needs neither a credential nor a live upstream.
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

fn run(args: &[&str], input: &Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_secret-proxy"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{input}").unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn preview_never_grants_authority_or_accepts_secrets() {
    let mut request =
        json!({"handle":"agentos_secret_ref://test", "url":"https://api.example.test/v1/me"});
    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let output = run(&["--preview"], &request);
    assert!(output.status.success());
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["approved"], false);
    assert_eq!(preview["grant"]["method"], "GET");
    assert_eq!(preview["grant"]["url"], request["url"]);
    assert_eq!(preview["grant"]["handle"], request["handle"]);
    assert_eq!(preview["grant"]["max_uses"], 1);
    assert_eq!(preview["grant"]["max_response_bytes"], 65536);
    assert!(preview["grant"]["expires_at"].as_u64().unwrap() >= before + 300);
    let denied = run(&["--approve", "unused.sock"], &preview);
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("operator approval required"));
    request["token"] = json!("fixture-private");
    let rejected = run(&["--preview"], &request);
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&rejected.stderr).contains("fixture-private"));
    let long = json!({"handle":"agentos_secret_ref://test",
        "url":format!("https://api.example.test/{}", "a".repeat(3950))});
    assert!(!run(&["--preview"], &long).status.success());
}
