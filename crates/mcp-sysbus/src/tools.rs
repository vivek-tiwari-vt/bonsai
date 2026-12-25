use crate::{Result, frame, jobs, number, optional, required};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Error, Read, Seek, SeekFrom, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const UI: &str = "/run/agentos/ui.sock";

pub fn list() -> &'static [Value] {
    // Avoid rebuilding all JSON schemas on every request, while tracking live desktop changes.
    static HEADLESS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    static HEADFUL: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    if Path::new(UI).exists() {
        HEADFUL.get_or_init(|| schemas(true))
    } else {
        HEADLESS.get_or_init(|| schemas(false))
    }
}

pub(crate) fn schemas(desktop: bool) -> Vec<Value> {
    let mut tools = Vec::new();
    let mut add = |name: &str, description: &str, properties: Value, required: &[&str]| {
        tools.push(json!({"name":name,"description":description,"inputSchema":{
            "type":"object","properties":properties,"required":required,"additionalProperties":false
        }}));
    };
    let s = json!({"type":"string"});
    let i = json!({"type":"integer","minimum":1});
    add(
        "sys.mem.publish",
        "Seal up to 32 KiB of UTF-8 context on this connection. Supply shared_id at launch to grant access via BONSAI_SHARED_PATH.",
        json!({"content":{"type":"string","maxLength":32768}}),
        &["content"],
    );
    add(
        "sys.mem.release",
        "Prevent future grants. Existing readers keep access until they close the object.",
        json!({"shared_id":i}),
        &["shared_id"],
    );
    add(
        "sys.state.list",
        "List active view, writable branches, snapshots and persistence mode",
        json!({}),
        &[],
    );
    add(
        "sys.state.sync",
        "Flush workspace changes to an attached persistent volume",
        json!({}),
        &[],
    );
    add(
        "sys.state.checkpoint",
        "Seal workspace and return snapshot ID",
        json!({"label":s}),
        &["label"],
    );
    add(
        "sys.state.branch",
        "Create writable clones",
        json!({"snapshot":s,"count":i}),
        &["snapshot"],
    );
    add(
        "sys.state.diff",
        "Return byte changes, or summary:true for paths, types and before/after sizes only. Summary limit defaults to 100.",
        json!({"branch":s,"summary":{"type":"boolean","default":false},"limit":i}),
        &["branch"],
    );
    for (tool, desc) in [
        ("sys.state.commit", "Promote branch and discard active view"),
        ("sys.state.discard", "Drop uncommitted branch"),
    ] {
        add(tool, desc, json!({"branch":s}), &["branch"]);
    }
    add(
        "sys.state.rollback",
        "Restore checkpoint and discard active view",
        json!({"snapshot":s}),
        &["snapshot"],
    );
    let cpu = json!({"type":"integer","minimum":10,"maximum":4000,
        "description":"CPU ceiling across the process tree. 1000 = one vCPU. Cannot exceed VM size."});
    let weight = json!({"type":"integer","minimum":1,"maximum":10000,
        "description":"Relative CPU share under contention, subject to the ceiling"});
    let lock =
        json!({"type":"boolean","description":"True permanently locks the job's CPU settings"});
    for (tool, desc) in [
        (
            "sys.proc.run",
            "Run an isolated command, returning a job handle if still running after 5 s",
        ),
        (
            "sys.proc.spawn",
            "Start an isolated service, frozen after idle_ms without a wake request (default 500)",
        ),
    ] {
        add(
            tool,
            desc,
            json!({"program":s,"args":{"type":"array","items":s},"branch":s,"idle_ms":i,
                   "shared_id":i,
                   "cpu_reserve_millicores":{"type":"integer","minimum":10,"maximum":4000,
                       "description":"Opt into adaptive scheduling with a reserved share of the managed pool, bounded by the CPU ceiling."},
                   "cpu_millicores":cpu,"cpu_weight":weight,"resources_locked":lock,
                   "pids_limit":{"type":"integer","minimum":2,"maximum":512,"description":"Maximum tasks including command, descendants and threads"},
                   "wall_ms":{"type":"integer","minimum":25,"maximum":86400000,"description":"Freeze on elapsed time, including idle time"},
                   "output_bytes":{"type":"integer","minimum":1,"description":"Freeze on combined stdout and stderr bytes"},
                   "repeat_lines":{"type":"integer","minimum":2,"description":"Freeze on consecutive identical nonempty lines of at most 1024 bytes on either stream"},
                   "memory_request_bytes":{"type":"integer","minimum":1048576,"description":"Expected usage. Default 8 MiB or the explicit memory limit."},
                   "memory_profile":{"type":"string","maxLength":64,"description":"Opt into peak-based reservations for repeated jobs with this workload name. Explicit budgets override predictions."},
                   "memory_limit_bytes":{"type":"integer","minimum":1048576,"description":"Cgroup RAM limit. Default 64 MiB, bounded by the guest budget."},
                   "egress":{"type":"boolean","default":false,"description":"Grant access to the host credential broker for this session"}}),
            &["program"],
        );
    }
    add(
        "sys.proc.list",
        "List live jobs with guest PIDs and budgets, without logs or wakeups",
        json!({}),
        &[],
    );
    add(
        "sys.proc.resources",
        "Set one CPU ceiling or weight and optionally lock, or lock alone. Use id and pid from sys.proc.list.",
        json!({"id":i,"pid":i,"cpu_millicores":cpu,"cpu_weight":weight,"resources_locked":lock}),
        &["id", "pid"],
    );
    add(
        "sys.proc.wait_model",
        "Return unused CPU to the pool while waiting for inference. Zero resumes the job.",
        json!({"id":i,"pid":i,"wait_ms":{"type":"integer","minimum":0,"maximum":60000}}),
        &["id", "pid", "wait_ms"],
    );
    add(
        "sys.proc.rebalance",
        "Recompute adaptive CPU quotas. An optional pool limit of zero restores guest capacity.",
        json!({"pool_millicores":{"type":"integer","minimum":0,"maximum":256000}}),
        &[],
    );
    add(
        "sys.proc.memory",
        "Read guest RAM, reservations and admission capacity in bytes",
        json!({}),
        &[],
    );
    add(
        "sys.mode.set",
        "Attach or detach the operator-provided desktop image",
        json!({"mode":{"type":"string","enum":["headful","headless"]},
        "backend":{"type":"string","enum":["virtual","niri"],"default":"niri"}}),
        &["mode"],
    );
    for (tool, desc) in [
        (
            "sys.proc.inspect",
            "Inspect exit code, resource use and trailing 8 KiB of each output stream without waking",
        ),
        ("sys.proc.freeze", "Freeze a service"),
        ("sys.proc.stop", "Terminate a service cgroup"),
    ] {
        add(tool, desc, json!({"id":i}), &["id"]);
    }
    add(
        "sys.proc.wake",
        "Resume a service. A tripped breaker requires explicit acknowledgment to renew budgets.",
        json!({"id":i,"acknowledge":{"type":"boolean","default":false}}),
        &["id"],
    );
    add(
        "sys.fs.read",
        "Read UTF-8 file up to 32 KiB, or pass byte offset 0 and follow next_offset for larger files. Start at a character boundary.",
        json!({"path":s,"branch":s,"offset":{"type":"integer","minimum":0},
            "chunk_bytes":{"type":"integer","minimum":4,"maximum":32768}}),
        &["path"],
    );
    add(
        "sys.fs.write",
        "Atomically replace workspace file",
        json!({"path":s,"branch":s,"content":s}),
        &["path", "content"],
    );
    let strings = json!({"type":"array","items":s,"minItems":1,"maxItems":64});
    add(
        "sys.fs.transfer",
        "Read up to 64 paths in order. Supply matching contents to write UTF-8 files, atomic per file only. Use a branch for group rollback.",
        json!({"paths":strings,"contents":strings,"branch":s,"reusable":{"type":"boolean","default":false}}),
        &["paths"],
    );
    add(
        "sys.fs.context",
        "List paths recursively or supply a literal query for matching lines. Filter by path_contains or directory. Check truncated and skipped before inferring absence.",
        json!({"directory":s,"query":s,"path_contains":s,"branch":s,"limit":i,
               "indexed":{"type":"boolean","default":false},
               "offset":{"type":"integer","minimum":0},"include_hidden":{"type":"boolean","default":false}}),
        &[],
    );
    add(
        "sys.fs.patch",
        "Replace existing JSON node by JSON Pointer",
        json!({"path":s,"branch":s,"pointer":s,"value":{}}),
        &["path", "pointer", "value"],
    );
    add(
        "sys.fs.index",
        "Build a branch-local word index over up to 64 selected text files",
        json!({"paths":{"type":"array","items":s},"branch":s}),
        &["paths"],
    );
    add(
        "sys.fs.search",
        "Find a substring in one path or an exact case-sensitive word in the workspace index",
        json!({"path":s,"branch":s,"query":s}),
        &["query"],
    );
    add(
        "sys.flight.logs",
        "Read recent kernel events, optionally filtered by cgroup",
        json!({"cgroup":i,"limit":i}),
        &[],
    );
    add(
        "sys.pkg.list",
        "List the workspace's tool attachments",
        json!({"branch":s}),
        &[],
    );
    for (tool, description) in [
        (
            "sys.pkg.attach",
            "Append existing tools/<name>/bin to PATH in future unprivileged sessions",
        ),
        (
            "sys.pkg.detach",
            "Remove a workspace tool directory from future sessions",
        ),
    ] {
        add(tool, description, json!({"branch":s,"name":s}), &["name"]);
    }
    if desktop {
        add(
            "sys.ui.get_tree",
            "Read current desktop tree",
            json!({"widgets":{"type":"boolean","default":false,"description":"Include the focused application text field via AT-SPI"},
                "compact":{"type":"boolean","default":false,"description":"Maps keyed by node_id. b buttons and w windows map to labels (click). i inputs and l labels map to values (set_text). search also supports submit. s selected IDs. t [task ID, task text] omits text when equal to i.search."}}),
            &[],
        );
        add(
            "sys.ui.act",
            "Dispatch an accessible widget action",
            json!({"node_id":s,"action":{"type":"string","enum":["click","set_text","submit"]},
                   "value":{"type":"string","maxLength":4096,"description":"Up to 4096 UTF-8 bytes"}}),
            &["node_id", "action"],
        );
    }
    tools
}

fn command(cmd: &mut Command) -> Result<String> {
    let mut child = cmd
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let mut out = vec![];
    let result = (&mut pipe).take(256 * 1024 + 1).read_to_end(&mut out);
    // Drain even on oversized diffs so agentctl can restore its temporary read-only mount.
    let drain = io::copy(&mut pipe, &mut io::sink());
    let status = child.wait()?;
    result?;
    drain?;
    if !status.success() {
        return Err(Error::other(format!("guest tool failed ({status})")));
    }
    if out.len() > 256 * 1024 {
        return Err(Error::other("result exceeds 256 KiB"));
    }
    String::from_utf8(out).map_err(Error::other)
}

fn state(name: &str, args: &Value) -> Result<Value> {
    let mut cmd = Command::new("/bin/agentctl");
    match name {
        "sys.state.list" => {
            let output = command(cmd.args(["branch", "list"]))?;
            serde_json::from_str(&output).map_err(Error::other)
        }
        "sys.state.sync" => {
            command(cmd.arg("sync"))?;
            Ok(json!({"synced":true}))
        }
        "sys.state.checkpoint" => {
            let output = command(cmd.args(["checkpoint", "create", required(args, "label")?]))?;
            Ok(json!({"snapshot":output.trim()}))
        }
        "sys.state.branch" => {
            let output = command(cmd.args([
                "branch",
                "spawn",
                required(args, "snapshot")?,
                "--count",
                &number(args, "count", 1)?.to_string(),
            ]))?;
            Ok(json!({"branches":output.lines().collect::<Vec<_>>()}))
        }
        "sys.state.diff" if args["summary"] == true => {
            let output = command(cmd.args([
                "branch",
                "diff",
                required(args, "branch")?,
                "--summary",
                &number(args, "limit", 100)?.to_string(),
            ]))?;
            serde_json::from_str(&output).map_err(Error::other)
        }
        "sys.state.diff" if args.get("limit").is_some() => {
            Err(Error::other("limit requires summary:true"))
        }
        _ => {
            let op = name.strip_prefix("sys.state.").unwrap();
            let arg = if op == "rollback" {
                "snapshot"
            } else {
                "branch"
            };
            let output = command(cmd.args(["branch", op, required(args, arg)?]))?;
            if op == "diff" {
                Ok(json!({"changes":serde_json::from_str::<Value>(&output)?}))
            } else {
                Ok(json!({"ok":true}))
            }
        }
    }
}

fn flight(args: &Value) -> Result<Value> {
    let mut input = File::open("/run/agentos/flight.jsonl")?;
    let offset = input.metadata()?.len().saturating_sub(65536);
    input.seek(SeekFrom::Start(offset))?;
    let limit = number(args, "limit", 50)?.min(100) as usize;
    let filter = args.get("cgroup");
    let mut events = Vec::new();
    for line in BufReader::new(input.take(65536))
        .lines()
        .skip(usize::from(offset != 0))
    {
        if let Ok(event) = serde_json::from_str::<Value>(&line?) {
            if filter.is_none_or(|id| event["cgroup"] == *id) {
                events.push(event);
            }
        }
    }
    events.drain(..events.len().saturating_sub(limit));
    let dropped = std::fs::read_to_string("/run/agentos/flight.dropped")?
        .parse::<u64>()
        .map_err(Error::other)?;
    Ok(json!({"events":events,"guest_dropped_events":dropped}))
}

// Preserve actionable IDs without repeating property names and action lists.
fn compact(tree: &Value) -> Result<Value> {
    let mut view = json!({});
    let mut selected = Vec::new();
    let invalid = || Error::other("invalid desktop tree");
    for node in tree["nodes"].as_array().ok_or_else(invalid)? {
        let id = node["node_id"].as_str().ok_or_else(invalid)?;
        let (group, field) = match node["role"].as_str() {
            Some("Button") => ("b", "label"),
            Some("Window") => ("w", "label"),
            Some("TextInput") => ("i", "value"),
            Some("Label") => ("l", "value"),
            _ => return Err(invalid()),
        };
        let value = node[field].as_str().unwrap_or_default();
        view[group][id] = if group == "b" && value.eq_ignore_ascii_case(id) {
            json!("")
        } else {
            json!(value)
        };
        if node["selected"] == true {
            selected.push(id);
        }
    }
    if !selected.is_empty() {
        view["s"] = json!(selected);
    }
    let request = &tree["task_request"];
    if !request.is_null() {
        view["t"] = if request["task"] == view["i"]["search"] {
            json!([request["id"]])
        } else {
            json!([request["id"], request["task"]])
        };
    }
    Ok(view)
}

#[test]
fn compact_keeps_task_after_input_changes() {
    let mut tree = json!({
        "nodes":[{"node_id":"search","role":"TextInput","value":"task"},
                 {"node_id":"tiles","role":"Button","label":"Tiles","selected":true},
                 {"node_id":"atspi-1","role":"TextInput","value":"text"}],
        "task_request":{"id":"abc","task":"task"}
    });
    assert_eq!(
        compact(&tree).unwrap(),
        json!({"i":{"search":"task","atspi-1":"text"},
        "b":{"tiles":""},"s":["tiles"],"t":["abc"]})
    );
    tree["nodes"][0]["value"] = json!("");
    assert_eq!(compact(&tree).unwrap()["t"], json!(["abc", "task"]));
}

fn ui(name: &str, args: &Value) -> Result<Value> {
    let mut socket = UnixStream::connect(UI)?;
    let timeout = Some(Duration::from_secs(2));
    socket.set_read_timeout(timeout)?;
    socket.set_write_timeout(timeout)?;
    writeln!(socket, "{}", json!({"name":name,"arguments":args}))?;
    let value: Value = serde_json::from_slice(&frame(&mut BufReader::new(socket))?)?;
    if let Some(error) = value["error"].as_str() {
        return Err(Error::other(error.to_string()));
    }
    if name == "sys.ui.get_tree" && args["compact"] == true {
        return compact(&value);
    }
    Ok(value)
}

fn mode(args: &Value) -> Result<Value> {
    let mode = required(args, "mode")?;
    let mut cmd = Command::new("/bin/agentctl");
    cmd.env_clear().env("PATH", "/bin:/sbin:/usr/bin:/usr/sbin");
    if args["backend"] == "virtual" {
        cmd.env("DESKTOP_BACKEND", "virtual");
    }
    let status = cmd
        .args(["mode", "set", mode])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(Error::other("desktop mode switch failed"));
    }
    Ok(json!({"mode":mode}))
}

pub fn call(registry: &jobs::Registry, name: &str, args: &Value) -> Result<Value> {
    if name == "sys.fs.transfer" && args["reusable"] == true {
        return mcp_sysbus::workspace::reusing(name, args);
    }
    if name == "sys.fs.context" && args["indexed"] == true {
        return mcp_sysbus::workspace::reusing(name, args);
    }
    if name.starts_with("sys.state.") || matches!(name, "sys.mode.set" | "sys.fs.context") {
        mcp_sysbus::workspace::release_index();
    }
    match name {
        "sys.mem.publish" => crate::shared::publish(args),
        "sys.mem.release" => crate::shared::release(args),
        "sys.mode.set" => mode(args),
        "sys.flight.logs" => flight(args),
        _ if name.starts_with("sys.state.") => state(name, args),
        _ if name.starts_with("sys.proc.") => jobs::tool(registry, name, args),
        _ if name.starts_with("sys.ui.") => ui(name, args),
        _ if name.starts_with("sys.fs.") || name.starts_with("sys.pkg.") => {
            let mut cmd = Command::new("/sbin/agentd");
            cmd.arg("run");
            if let Some(id) = optional(args, "branch")? {
                cmd.args(["--branch", id]);
            }
            let output = command(cmd.args(["--workspace", name, &args.to_string()]))?;
            Ok(serde_json::from_str(&output)?)
        }
        _ => Err(Error::other("unsupported tool")),
    }
}
