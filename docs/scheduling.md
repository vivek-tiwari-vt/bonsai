# Scheduling and automated branch selection

See [adaptive reservations](scheduler.md) for admission, demand-based borrowing, pool changes and model waits.

## Set a budget per subagent

Start each subagent with its own `sys.proc.spawn` or `sys.proc.run`. Bonsai places the workload and its descendants in one [Linux cgroup](https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html). The supervisor stays outside to reap PID 1 and release the workspace. A compiler that starts eight helpers shares the original budget with all eight. Two agents launched by the same shell share one budget. Use separate jobs for independent control.

| Launch field | Default | Meaning |
| --- | ---: | --- |
| `cpu_millicores` | 500 | 10 to 1,000 per available vCPU, up to 4,000 total. 250 allows at most 25 ms of CPU time each 100 ms period across the process tree. |
| `cpu_weight` | 100 | 1 through 10,000. Higher weights get a larger share when runnable peers compete. Idle peers use no share. |
| `pids_limit` | 64 | 2 through 512 tasks, including the command and all threads. Leave room for helpers. |
| `resources_locked` | false | True locks both CPU settings until exit. The operator can still freeze, wake and stop the job. |
| `memory_limit_bytes` | 64 MiB or less | Hard RAM ceiling. See admission rules below. RAM and task ceilings are fixed at launch. |

These are guest limits. CPU bandwidth can be used early in a period, so a short measurement may cross a period boundary. Weight allows borrowing unused capacity up to the ceiling. Neither control guarantees minimum CPU time on a busy host. They do not meter a remote model, its tokens or GPU use.

For example, launch a background service using this argument to `sys.proc.spawn`. Replace the sleep command with the actual agent command in an image containing its executable.

```json
{"program":"/bin/sleep","args":["60"],"idle_ms":60000,"cpu_millicores":250,"cpu_weight":50,"pids_limit":16,"memory_limit_bytes":33554432}
```

Call `sys.proc.list` with `{}` for live jobs, without their logs. Match the returned job `id` to the value from spawn. `sys.proc.inspect` with that ID adds output, cumulative `cpu_us`, memory and freeze state. A starting job can have a null `pid` until its namespace exists. The PID is the workload leader as seen inside the outer guest. Within its private namespace the agent sees PID 1.

To give job 7 with guest PID 42 up to 75% of a vCPU and fix its budget, send the following to `sys.proc.resources`. Substitute both IDs from the same live VM.

```json
{"id":7,"pid":42,"cpu_millicores":750,"resources_locked":true}
```

Supply one CPU field per update. You may set `resources_locked:true` on that call or send it alone with the IDs. A change writes just one cgroup file, then records the new policy and optional lock under the registry mutex. A stale or mismatched pair, an exited job, an unlock request or a second CPU field is rejected. Inspecting or updating a frozen service leaves it frozen and does not renew its idle lease. A locked policy can be replaced by starting a new job. Keep the MCP endpoint private. A trusted guest administrator retains control over Linux.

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

The predictor considers up to eight completed jobs with the same label, newest launch first, retained in the guest's bounded registry. History can be evicted and resets on VM exit. Check `sys.proc.memory` for aggregate headroom. A frozen job retains its reservation. The maximum job count is 512, with eight by default. The supervisor needs at least `3 × MAX_JOBS + 128` available file descriptors.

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
node tests/external_mcp/resources.mjs
node tests/external_mcp/select.mjs
```
