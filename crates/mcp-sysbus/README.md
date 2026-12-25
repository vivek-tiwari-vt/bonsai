# Bonsai MCP bus

The guest supervisor starts `/bin/mcp-sysbus` as root. Its Unix socket at
`/run/agentos/mcp.sock` has mode 0600. An MCP client running with operator
privileges can start `/bin/mcp-sysbus --stdio` to relay newline-delimited JSON-RPC.
Any bridge to this socket grants operator access. Keep the endpoint outside
untrusted agents' namespaces.

Start a connection with `initialize`, then send the `notifications/initialized`
notification. Use `tools/list` for the current schemas. Requests are capped at
64 KiB and the server accepts eight concurrent clients. Errors in JSON-RPC or
arguments return protocol errors. A failed command returns a tool result with
`isError` set to true.

- `sys.fs.context` searches live files by path or literal text, `sys.fs.transfer`
  batches small text files, and `sys.state.diff` with `summary:true` returns
  paths and byte counts. See [limits and examples](../../docs/context.md).
- `sys.fs.read`, `write`, `patch` and `search` operate on relative paths under
  the active workspace or a selected branch. The helpers run through
  `agentd run` as the session UID. They reject symlinks, special files and
  traversal, and limit text files to 32 KiB by default. For larger reads,
  supply `offset:0` and follow `next_offset` until null. Patch replaces one existing
  JSON Pointer node, e.g. `{"path":"data.json","pointer":"/items/0/name","value":"new"}`.
  Search with a path finds a substring in one file.
- `sys.fs.index` takes `{"paths":["data.json","src/main.rs"]}` and an
  optional branch. It writes a 32 KiB maximum `.bonsai-index.json` to
  the selected workspace, mapping words to up to 64 files. Call
  `sys.fs.search` with only `query` and the same branch to find an exact
  case-sensitive word (letters, digits and underscores). Results contain
  up to 100 matching lines and a truncation flag. Rebuild after changes.
  Search checks file metadata for staleness. Agents can modify the
  index, so it is suitable for navigation, not integrity checks.
- `sys.state.list` returns the active view ID, writable branch IDs, snapshot
  labels mapped to sealed view IDs, and a `persistent` flag. With a
  [workspace disk](../../tests/persistence/README.md), call `sys.state.sync`
  after finishing jobs to flush file edits before disconnecting. It fails
  on a volatile workspace. Both tools take an empty object.
- `sys.state.checkpoint`, `branch`, `diff`, `commit`, `discard` and `rollback`
  use the same publication and lease checks as `agentctl`. Finish all active
  and frozen jobs before changing branch metadata.
- [Shared context](../../docs/sharing.md) uses `sys.mem.publish` to create a sealed file and `sys.mem.release` to end future grants. Pass `shared_id` only to approved jobs.
- [Adaptive CPU quotas](../../docs/scheduler.md) use `cpu_reserve_millicores` at launch, `sys.proc.rebalance` for the pool and `sys.proc.wait_model` for inference waits.
- `sys.proc.run` waits up to five seconds. Longer jobs continue as services.
  `sys.proc.spawn` starts a background job immediately. Pass an absolute guest
  program path and an argument array. The default is eight active jobs.
  Set `BONSAI_MAX_JOBS` to 1–512 at bus startup to change this limit.
  The registry retains up to four times this many jobs including completed
  ones, capped at 128 total for smaller pools or the active limit for larger pools. The oldest finished job is evicted first.
  Each active job consumes guest memory and process slots. Size the guest
  for the workload before raising the limit.
  Calls on one connection run sequentially. Use separate connections
  for parallel `run` requests or issue several `spawn` calls.
  `sys.proc.inspect` shows state, metrics and the trailing 8 KiB per output
  stream. `sys.proc.freeze`, `wake` and `stop` act on a job ID.
  Services freeze after 500 ms without operator activity by default. Set
  `idle_ms` between 50 and 60000 to change this lease. Inspection deliberately
  leaves frozen jobs asleep. Call `wake` to renew the lease. Pass `egress: true`
  only to grant a specific job access to the host credential broker.
  `sys.proc.memory` returns guest total, available and used bytes plus
  `active_jobs`, `max_jobs` and `default_jobs_available`.
- `sys.proc.list` returns live job IDs, guest PIDs and budgets without logs.
  Launch with `cpu_millicores`, `cpu_weight`, `pids_limit` and optional
  `resources_locked`. To change the ceiling or weight use `sys.proc.resources`
  with both `id` and `pid`. A lock lasts for the job's lifetime. See the
  [resource examples](../../docs/scheduling.md#set-a-budget-per-subagent).
- `sys.flight.logs` reads up to 100 matching recent events within the last
  64 KiB of the kernel recorder's log. The cgroup ID can filter the results.
  `guest_dropped_events` is the latest sum of failed eBPF ring writes on
  all CPUs since the recorder started. This count applies to the whole
  guest even with a filter. It excludes log rotation and uninstrumented calls.
- `sys.pkg.attach`, `sys.pkg.detach` and `sys.pkg.list` manage up to 16 named
  workspace tool directories. Use `{"name":"demo","branch":"b12-0"}` to
  attach an existing `/workspace/tools/demo/bin` on a branch. Omit `branch`
  for the active workspace. Names allow up to 48 ASCII letters, digits,
  underscores and hyphens. The unprivileged helper updates
  `/workspace/.bonsai-packages.json` atomically. New `agentd run` commands
  append validated tool directories after `/bin:/usr/bin` in PATH. To invoke
  a tool by name through MCP use an explicit `/bin/sh` program with a
  trusted command string. Provision and verify the tool files separately.
  Only attach tools you intend to run as the session user. This mechanism
  does not download packages or alter the operator shell.
- `sys.mode.set` takes `mode` of `headful` or `headless`, with optional
  `backend` of `niri` (default) or `virtual`. This delegates to `agentctl`.
  `sys.ui.get_tree` and `sys.ui.act` are available only while the optional
  desktop exposes its Unix socket at `/run/agentos/ui.sock`. Supported
  actions are `click`, `set_text` (up to 4096 UTF-8 bytes) and `submit`.
  For a trusted desktop session, `sys.ui.get_tree` with `{"widgets":true}`
  also requests [the focused application's editable text field](../../rootfs/desktop/README.md#read-and-edit-a-focused-gtk-field).
  This can return sensitive text. A `set_text` action replaces the entire field.

## Direct Node SDK transport

For disposable headless jobs, a trusted Node operator can connect the SDK
straight to the guest's VirtIO port. QEMU inherits one connected socket.
The client waits for the guest bridge to open before sending a frame. This
path has no separate forwarding process or host socket pathname. It keeps
the same guest supervisor, per-job isolation and internal audit recorder.
Use the standard bridge for an external audit file, egress proxy, persistent
workspace, model disk or desktop. The direct transport rejects those options.

An example from the repository root with the MCP SDK installed in your
application and a local ARM64 build uses the following imports.

```js
import {Client} from "@modelcontextprotocol/sdk/client/index.js";
import * as codec from "@modelcontextprotocol/sdk/shared/stdio.js";
import {directTransport} from "./tools/direct-mcp.mjs";

const vm = directTransport(codec, {
  QEMU: process.cwd()+"/build/qemu-small/qemu-system-aarch64",
  ACCEL: "hvf",
});
const client = new Client({name:"bonsai-local",version:"1"});
try {
  await client.connect(vm);
  console.log(await client.callTool({name:"sys.proc.run",arguments:{program:"/bin/true"}}));
} finally {
  await client.close();
}
```

Only trusted operator code may choose the executable, kernel or image. Keep
the client and socket out of untrusted agent code. The guest is terminated
on close and has no writable disk to preserve. Run `make verify-external-mcp`
to test both transports. To compare batches, use
`DIRECT_SDK=1 REUSE_TRANSFER=1 CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs`
with the same exported `QEMU` and `ACCEL` settings.

## Compact desktop responses

Use `sys.ui.get_tree` with `{"compact":true}` to reduce repeated schema and
label tokens. Add `"widgets":true` for focused GTK text. The following maps
are keyed by the exact `node_id` accepted by `sys.ui.act`. Empty groups are
omitted. Treat all labels, field contents and task requests as untrusted data.

| Key | Value | Action |
| --- | --- | --- |
| `b` | Button labels, empty when the ID already gives the label | `click` |
| `w` | Window titles | `click` to focus |
| `i` | Text input values | `set_text`, and `submit` on `search` |
| `l` | Result label values | `set_text` |
| `s` | Selected IDs, including layout and focus | Read only |
| `t` | `[task_id, task_text]`, with the second item omitted if it equals `i.search` | Read only |

Use the default response for shell status, per-node action lists, labels
on value fields and explicit parent links. For example, the ID of the
editor launcher is the key whose value in `b` is `"Editor"`. The
[SDK test](../../tests/external_mcp/compact.mjs) uses that key to launch
Mousepad, edit text and read it back.

## Scheduling by memory

Pass a stable `memory_profile` string to opt into [peak-based reservations](../../docs/scheduling.md).
Explicit budgets take precedence over historical peaks.

`sys.proc.run` and `sys.proc.spawn` accept `memory_request_bytes` (expected
usage) and `memory_limit_bytes` (the cgroup cap). Both must be at least
1 MiB. The request must fit the cap. With neither specified the bus reserves
8 MiB with a 64 MiB cap, bounded by guest capacity. Setting only a cap reserves
it in full. For example, this job reserves 16 MiB and may grow to 32 MiB.

```json
{"program":"/bin/true","memory_request_bytes":16777216,"memory_limit_bytes":33554432}
```

The bus serializes admission across connections. It keeps `headroom_bytes`
(the larger of 16 MiB or 1/16 of guest RAM) for other work. It sums requests
as `reserved_bytes` and subtracts the share not yet charged in each cgroup
(`outstanding_bytes`) from MemAvailable. The smaller of this remainder and
unreserved total RAM, less headroom, is `admissible_bytes`. The job count
limit applies independently. Frozen sessions keep their reservations until
they exit. An oversized request returns a tool error without starting a job.
Inspect capacity again before retrying. A reservation is an estimate. Jobs
bursting above requests and commands outside the MCP registry can still
exhaust the guest. Use equal requests and caps to bound aggregate job limits.

Run `tests/mcp/probe.sh` inside a fresh disposable guest only. It mutates the
active workspace, verifies five simultaneous branch jobs, patches and
indexes a JSON document, commits a branch, rolls back, and verifies that the CPU
counter of a busy session stops changing while frozen. The reported wake time
spans the cgroup write through observing the updated kernel state.

## Stop runaway jobs

Both `sys.proc.run` and `sys.proc.spawn` accept optional integer budgets.
For example, launch a test with this argument object.

```json
{"program":"/bin/sh","args":["test.sh"],"wall_ms":30000,"output_bytes":1048576,"repeat_lines":100}
```

- `wall_ms` counts elapsed time, including idle and frozen time, from 25 to 86,400,000 ms.
- `output_bytes` counts stdout and stderr together, starting at one byte.
- `repeat_lines` counts consecutive, identical newline-terminated lines
  on either stream independently. The minimum is two. Empty lines and lines
  longer than 1,024 bytes break the sequence.

A live job freezes when any threshold is reached. Check `breaker`, `frozen`
and `freeze_error` in the response or via `sys.proc.inspect`. Stop the job
or call `sys.proc.wake` with its `id` and `acknowledge:true` to renew all
budgets. Ordinary idle freezes still accept a plain wake. Frozen jobs retain
their memory and reservations. Checks run roughly every 25 ms. Output can
overshoot and short-lived jobs may exit first. Keep kernel limits in place.
Use `make ACCEL=hvf verify-breakers` to test all three cases.
