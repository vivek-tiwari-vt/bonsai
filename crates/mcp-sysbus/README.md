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

- `sys.fs.read`, `write`, `patch` and `search` operate on relative paths under
  the active workspace or a selected branch. The helpers run through
  `agentd run` as the session UID. They reject symlinks, special files and
  traversal, and limit text files to 32 KiB. Patch replaces one existing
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
- `sys.state.checkpoint`, `branch`, `diff`, `commit`, `discard` and `rollback`
  use the same publication and lease checks as `agentctl`. Finish all active
  and frozen jobs before changing branch metadata.
- `sys.proc.run` waits up to five seconds. Longer jobs continue as services.
  `sys.proc.spawn` starts a background job immediately. Pass an absolute guest
  program path and an argument array. The default is eight active jobs.
  Set `BONSAI_MAX_JOBS` to 1–128 at bus startup to change this limit.
  The registry retains up to four times this many jobs including completed
  ones, capped at 128 total. The oldest finished job is evicted first.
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
  `sys.proc.memory` returns guest total, available and used bytes.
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

Run `tests/mcp/probe.sh` inside a fresh disposable guest only. It mutates the
active workspace, verifies five simultaneous branch jobs, patches and
indexes a JSON document, commits a branch, rolls back, and verifies that the CPU
counter of a busy session stops changing while frozen. The reported wake time
spans the cgroup write through observing the updated kernel state.
