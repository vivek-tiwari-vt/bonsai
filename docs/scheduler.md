# Adaptive CPU reservations

Use one [supervised job](scheduling.md) per independently controlled process tree. Issue commands on the private MCP connection. To reserve 20% of one guest CPU and allow up to 90%, pass these arguments to `sys.proc.spawn` or `sys.proc.run`.

```json
{"program":"/bin/sh","args":["-ec","while :; do :; done"],"idle_ms":60000,
 "cpu_reserve_millicores":200,"cpu_millicores":900,"cpu_weight":100}
```

This example runs a busy loop. Stop it with `sys.proc.stop` and the returned `id`. Read `sys.proc.list` to obtain the guest PID after startup. Fields on an adaptive job include the immutable `cpu_reserve_millicores`, configured `cpu_millicores`, applied `cpu_effective_millicores` and `waiting_model`. Inspect `cpu_us` before and after a workload to measure actual CPU time.

## Admission and borrowing

* One vCPU supplies 1,000 millicores. A reservation is at least 10 millicores and at most the configured ceiling, which defaults to 500. Each powered-on guest supplies its own capacity. A nonzero pool limit may lower it.
* The scheduler charges **every fixed job at its full ceiling**, including locked and frozen jobs. It charges adaptive jobs at their reservation. A new reservation, fixed job, fixed ceiling increase or pool reduction that would exceed the budget fails. Ordinary jobs retain their previous overcommit behavior when no reservation or explicit pool is active.
* New adaptive jobs start at the reservation. About every 200 ms the monitor reads cumulative cgroup CPU time. Using at least half the reserved CPU qualifies the job to borrow for 600 ms. This tolerates a missed sample under contention. Missing counters, a freeze, a tripped breaker or an active model wait exclude a job from borrowing. Frozen and waiting jobs retain the reservation.
* Eligible jobs divide spare CPU in proportion to `cpu_weight`, up to their ceilings. The scheduler gives any excess to remaining borrowers. It changes kernel quotas under the same lock as admission and confirms all reductions before granting increases. On a write error the monitor retries from the last applied limits. A failed pass can leave partial reductions or a changed pool. Inspect the live values before retrying an explicit request.
* Use `sys.proc.resources` with a matching job ID and PID to change one CPU weight or ceiling at a time. A new ceiling cannot fall below the reservation. A weight change or raised adaptive ceiling takes effect on the next allocation. A lifetime lock requires a fixed job. Adaptive mode and locking are mutually exclusive.

On one vCPU, consider two busy jobs reserving 200 and 100, with weights 100 and 300 and sufficiently high ceilings. A third fixed job has a 200 ceiling. The remaining 500 splits into 125 and 375. The applied ceilings become 325, 475 and 200. If the first job starts a model wait, the second can rise to 600.

This guarantees room in the **managed quota budget**. The Linux controller enforces maximum CPU bandwidth across each process tree using a 100 ms period. Host scheduling, kernel work, workloads outside this registry, affinity, task parallelism and period boundaries can all reduce or shift delivered CPU time. Changing a quota can unthrottle a cgroup immediately. Avoid repeated rapid policy changes for sustained CPU accounting. [Linux cgroup v2 CPU controls](https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html) and [bandwidth accounting](https://docs.kernel.org/6.12/scheduler/sched-bwc.html) describe the underlying behavior.

## Change the pool or signal model waits

| MCP call | Example arguments | Effect |
| --- | --- | --- |
| `sys.proc.rebalance` | `{"pool_millicores":750}` | Applies a guest-wide managed limit in one pass using the latest demand samples. |
| `sys.proc.rebalance` | `{}` | Recomputes the current policy. Reports capacity, commitments, changed jobs and guest processing time in microseconds. |
| `sys.proc.rebalance` | `{"pool_millicores":0}` | Removes the explicit cap. Reservations still protect capacity. |
| `sys.proc.wait_model` | `{"id":7,"pid":42,"wait_ms":5000}` | Immediately returns borrowed quota for up to five seconds. |
| `sys.proc.wait_model` | `{"id":7,"pid":42,"wait_ms":0}` | Restores eligibility for the next allocation. |

Replace the IDs with a pair from the same live guest. The wait accepts 1–60,000 ms and rejects overlapping waits. A caller should clear it in a `finally` block, as in [the host inference helper](../tools/inference-job.mjs). Waits never freeze, wake, clear a breaker or extend a job's idle lease. The scheduler has no access to prompts. Model cost, GPU capacity and token budgets are separate host controls.

## Verify

With a built image and the external MCP SDK installed, run `node tests/external_mcp/scheduler.mjs` using [the configured QEMU and accelerator](../README.md). The first disposable guest reads the actual kernel quotas, compares CPU use, tests rejected changes and exercises freeze, timeout and resume. The second runs 128 busy shell jobs on four vCPUs. It alternates 1,280 and 2,560 millicore pools for 50 burst passes and 50 passes spaced by at least one quota period. Each pass checks how many kernel limits changed. The output records every host round trip and guest allocation time, including misses. Guest timing excludes transport and lock acquisition. These results measure scheduling overhead for offline CPU workloads.
