# Scheduling and automated branch selection

## Predict a repeated job's reservation

On the trusted MCP connection, submit `sys.proc.run` or `sys.proc.spawn` with a stable workload label. For example, this call exercises a short command inside a private temporary directory.

```json
{
  "program": "/bin/sh",
  "args": ["-ec", "dd if=/dev/zero of=/tmp/blob bs=1M count=12 2>/dev/null"],
  "memory_profile": "test-build"
}
```

Use a distinct label for each project, tool and workload size. The label accepts 1–64 ASCII letters, digits, dots, underscores or hyphens. No arguments, source files or telemetry leave the VM for prediction. The job response reports the label, `memory_history_samples`, the admitted `memory_request_bytes`, the hard `memory_limit_bytes` and the final `memory_peak_bytes` when available. The supervisor records cgroup v2 `memory.peak` before deleting the group. The unprivileged process receives standard input from /dev/null.

| Condition | Reservation |
| --- | --- |
| Explicit `memory_request_bytes` | Requested amount, subject to admission and the hard limit |
| Explicit `memory_limit_bytes` alone | Full specified cap |
| No profile or explicit budget | Existing 8 MiB default |
| New profile, failed sample or missing telemetry | Full default cap, normally 64 MiB |
| Successful profile history | Highest peak plus 25%, bounded between 8 MiB and the cap |

The predictor considers up to eight completed jobs with the same label, newest launch first, retained in the guest's bounded registry. History can be evicted and resets on VM exit. Check `sys.proc.memory` for aggregate headroom. A frozen job retains its reservation. The maximum job count remains 128, with eight by default. The supervisor needs at least `3 × MAX_JOBS + 64` available file descriptors.

A prediction can underestimate a larger input. For critical jobs, set a hard limit and reserve it in full. The profile is an operator hint, not a security boundary. The scheduling test checks a varying 13-job trace, overlapping profiled services, reservation reclamation, failure fallback and explicit overrides.

## Select candidate edits by tests

Use [the host-side selector](../tools/select.mjs) in a trusted, exclusive MCP session. The caller provides an async `call(name, args)` returning the tool's structured result or throwing on error. Keep the test plan on the host. Pass the worker proposals as a separate array of path-to-text objects.

```js
import {select} from "./tools/select.mjs";

const plan = {
  label: "before-total",
  allowed: ["total.sh"],
  tests: [
    {program:"/bin/sh", args:["total.sh", "3", "14"], stdout:"42\n"},
    {program:"/bin/sh", args:["total.sh", "0", "14"], stdout:"0\n"},
  ],
};
const receipt = await select(call, plan, [
  {"total.sh":"echo 42"},
  {"total.sh":'echo "$(($1 * $2))"'},
]);
// receipt.winner === 1. Restore the previous state if needed.
if (receipt.winner !== null) await call("sys.state.rollback", {snapshot:receipt.snapshot});
```

The selector checkpoints the current workspace using a fresh label. Each check runs on a new branch from that checkpoint. The host compares the exit status and exact stdout with its own expectation. Only the candidates passing each round advance. The selector discards the test branches and promotes just the first passing proposal's original allowed edits on a clean branch. This keeps test-generated files and mutations out of the active workspace. The result includes a zero-based winner, or `null` if no candidate passed, and per-check outcomes. If nothing passes the current workspace contents are preserved.

For bug fixes, set `requireRegression:true` on the plan. Bonsai checks the original checkpoint first, repeating the first failing test in a second fresh branch. A second failure with the same exit code lets the candidates proceed. The receipt includes the baseline attempts. If the original passed everything, the test timed out or the second attempt passed or changed exit status, selection stops with `already-passing`, `baseline-timeout` or `unstable-baseline`. A repeated failure alone cannot verify its cause. An output mismatch with exit status zero also counts as a failure.

Jobs use no egress grant. The operator owns the allowed paths, expected results and commands. Restrict tests to immutable runtime tools under `/bin` or `/usr/bin`. Keep test assertions outside candidate code. Passing checks does not establish that a program is safe, generalizes or cannot hardcode known outputs. Use independent held-out cases and review the selected edits before release. Do not let other clients modify the workspace during selection. On an infrastructure failure, inspect `sys.state.list` before attempting cleanup or retrying a publication.

Each invocation accepts up to eight candidates and 32 checks. Each proposal may replace up to 64 regular UTF-8 files under existing directories, 32 KiB per file and 60 KiB for the serialized transfer body. Use simple relative paths without hidden components. The output expectation must be under 8 KiB. The per-command deadline is 30 seconds by default and may be lowered via `timeoutMs`. This deadline covers command polling and excludes staging and cleanup. It assumes the MCP service stays responsive.

## Verify

After building the guest and installing the external MCP test dependencies, set `QEMU` and `ACCEL` as in the [project instructions](../README.md).

```sh
node tests/external_mcp/scheduling.mjs
node tests/external_mcp/select.mjs
```
