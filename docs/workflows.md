# Predictive tests, speculative work and task memory

[These host functions](../tools/workflows.mjs) use the existing guest MCP tools.
Run them in a trusted, exclusive controller. The async `call(name, args)` function
must return the tool's structured result or throw on failure. Finish other jobs
before changing workspace state. The [integration test](../tests/external_mcp/workflows.mjs)
shows how to connect from Node.js with the installed MCP SDK.

Use a fresh checkpoint label each time. Keep command plans and approval logic
under operator control. Test and operation IDs use 1–64 ASCII letters, digits,
hyphens or underscores. Each step accepts a guest executable directly under
`/bin` or `/usr/bin` and an optional array of argument strings. No egress grant
is allowed. Never interpolate a model's output into shell commands.

## Run related tests first

The operator supplies `runtime`, a lowercase SHA-256 digest of the pinned
runtime configuration including its kernel, root image and dependencies.
Recompute it independently when reconnecting. The helpers use it to detect
configuration changes. They cannot attest which images a VM actually loaded.

```js
import {runTests, speculate, saveTask, resumeTask} from "./tools/workflows.mjs";

const tests = [
  {id:"cart", program:"/bin/sh", args:["test-cart.sh"]},
  {id:"prices", program:"/bin/sh", args:["test-prices.sh"]},
];
const {snapshot} = await call("sys.state.checkpoint", {label:"before"});
const history = await runTests(call, {snapshot, runtime, tests});
```

Each test runs from its own clean branch. The controller records the exit
status, timeout and observed file-open paths. It uses a unique temporary open
inside each test's private tmpfs to identify the test's cgroup after exit.
Retain `history` privately. It includes file names. Reuse it with the next
sealed snapshot and a complete `sys.state.diff` summary for the edits.

```js
const {snapshot: edited} = await call("sys.state.checkpoint", {label:"after"});
const rerun = await runTests(call, {snapshot:edited, runtime, tests, history, diff});
console.log(rerun.priority, rerun.passed);
```

Tests associated with changed paths run first, preserving the supplied order
within each group. All tests still run. No match for a changed file, a truncated
change list, missing history, changed plans or runtime, or unusable traces
restore the original order. A dropped event, missing marker, empty input
set or potentially truncated path invalidates learning for that test.
These are hints from recent attempted opens. Relative paths assume the
workspace root. Directory changes, system dependencies, log rotation, other
system calls and dynamic behavior can produce inaccurate hints. Use the
full suite result for release decisions. Each suite accepts 1–32 tests.

## Start likely operations while deciding what to keep

```js
const pending = speculate(call, {
  label:"before-variants",
  operations:[
    {id:"plain", program:"/bin/sh", args:["render.sh", "plain"]},
    {id:"compact", program:"/bin/sh", args:["render.sh", "compact"]},
  ],
}, async rows => {
  // Your operator UI can inspect each branch here. Null discards everything.
  return await requestOperatorChoice(rows);
});
// Continue independent host-side work while the operations execute.
const receipt = await pending;
```

The controller checkpoints the workspace, spawns up to eight operations in
separate branches and waits for all of them to finish. The optional callback
receives the branch IDs, outcomes and bounded change summaries for successful
operations. Return an operation ID to replace the active workspace with that
entire branch. Omit the callback or return null to keep the current workspace.
The controller rejects unsuccessful operations, truncated summaries and stale
workspace or branch fingerprints. It attempts to discard all unused branches.
Use the selected result row as `diff` in the test example above.

The summary omits metadata-only edits and empty directories. Promotion grants
the entire branch, including effects outside the summary. Approve only reviewed
results. The controller checks guest tar stream hashes before promotion, which
adds full-tree reads and requires tar and sha256sum. Keep the operator session
exclusive throughout review. A fingerprint comparison cannot lock out a
concurrent writer. Operations and tests default to a 30-second execution
timeout, adjustable with `timeoutMs` from 1 through 30,000 ms. Polling depends
on a responsive MCP connection. The deadline excludes review and cleanup.
After a transport or publication error inspect `sys.state.list` before retrying.
An ambiguous commit may already have succeeded.

## Resume after changing models or restarting the VM

Attach a [private workspace volume](../tests/persistence/README.md). Use a
new file in a trusted host directory for each handoff.

```js
const saved = await saveTask(call, "build/task-1.json", {
  runtime, goal:"Fix cart totals", decisions:["Use integer cents"],
  next:"Check rounding", tests:rerun.results,
});
// Keep saved.digest separately. Reconnect to the same volume with a new client.
const task = await resumeTask(newCall, "build/task-1.json", {runtime, digest:saved.digest});
const {branches:[branch]} = await newCall("sys.state.branch", {snapshot:task.snapshot, count:1});
```

Saving pins a persistent checkpoint, syncs the workspace and publishes a
private mode-0600 JSON file without replacing earlier records. A failed sync
can leave an extra sealed checkpoint. The record contains the runtime and
checkpoint identifiers, goal, decisions, next step and test IDs with pass
flags. No command, prompt, raw output or file content is collected implicitly.
Review your text for secrets. Use up to 32 decisions and 32 test outcomes,
2,048 UTF-16 units per text field and 64 KiB total.

Resuming checks the file owner, permissions, digest, runtime and checkpoint
mapping. It returns data only and preserves newer work. The controller can
branch from the saved checkpoint as shown above. Discard that branch after
review if unused. Keep the expected digest with the trusted operator. It
cannot authenticate a record when an untrusted party supplies both values.

## Verify

After building the guest and installing the external SDK as described in the
[project README](../README.md), use the project's QEMU settings and a running
Podman builder. The test creates and removes its own 64 MiB volume.

```sh
ACCEL=hvf QEMU="$PWD/build/qemu-small/qemu-system-aarch64" node tests/external_mcp/workflows.mjs
```
