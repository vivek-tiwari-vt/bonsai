//! Workspace helpers shared by the unprivileged session launcher and MCP file tools.
pub mod workspace;

use serde_json::Value;
use std::io::{Error, Result};

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::other(format!("expected {key} string")))
}

/// Call only after dropping privileges and switching to the private workspace.
pub fn session_path() -> String {
    workspace::session_path(std::path::Path::new("/workspace"))
}
