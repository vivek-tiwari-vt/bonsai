# Bonsai v8 measurements

[Runtime 99ed328](https://github.com/vivek-tiwari-vt/bonsai/commit/99ed328489a0f2da17a38b5a7749448bd7a9b3f7781f60d9ba7c232c1ba06e97) · [Image hashes](SHA256SUMS) · [Verification and earlier failures](verification.txt) · [v7](../v7/README.md)

Apple M2 with 8 GiB RAM, macOS ARM64, Linux 6.12.123. QEMU used Apple HVF and the project's installed small launcher. The alternate direct HVF launcher uses a RAM disk and a private console. Its guest has no external MCP transport. All measurements below include the first sample. Medians and p95 values use the repository [reporter](../../../tests/benchmarks/report.mjs), except for scheduler rows which use the test's order statistics.

## Image and comparable boots

The read-only ARM64 base is **1,765,376 bytes (1.68 MiB)**, down 20.2% from v7. `agentd`, `agentctl` and the flight recorder share one static executable through hard links. Their processes and access controls remain separate. Compression remains SquashFS LZ4 HC. The base excludes the 9,179,144-byte QEMU kernel or 8,345,608-byte direct kernel as well as the hypervisor, model, desktop and optional developer tools. The build rejects an ARM64 base at or above 2 MiB.

[30 rotating trials per image](latency.jsonl) with the same kernel, hypervisor, one vCPU and 128 MiB. Time starts at launch. The [baseline fixtures](../../../tests/benchmarks/baselines.sh) mount filesystems, signal readiness and run `true` directly. Bonsai starts the recorder, MCP service and operator shell, then executes the command inside a new isolated session. These measurements compare the cost of those configurations.

| System | Root bytes | Ready median / p95, ms | First command median / p95, ms |
| --- | ---: | ---: | ---: |
| BusyBox static | 770,048 | 37.18 / 47.05 | 39.22 / 49.52 |
| Alpine 3.25.1 | 4,743,168 | 38.57 / 48.27 | 41.20 / 52.68 |
| Bonsai | 1,765,376 | 44.09 / 56.05 | 50.38 / 61.04 |

Bonsai's base is 62.8% smaller than Alpine and 2.29 times the size of BusyBox. Its QEMU median missed the 30 ms target and trailed both fixtures. V7 measured 43.33 ms. The developer image used 256 MiB. It reached the external MCP SDK in 85.78 ms median and 97.40 ms p95. From launch through first Python completion took 132.54 ms median.

[100 warm samples](warm.jsonl) per command on one running developer VM gave 1.13 ms median for isolated `true`, 10.09 ms for Python and 22.39 ms for Node. V7 recorded 1.05, 12.87 and 22.95 ms respectively. The 0.5 ms isolated command target remains open. The shorter 30-sample series recorded 0.98 ms for `true`. Node's worst run in the longer series was 230.89 ms.

## Cold launch reliability

Each [strict attempt](../../../tests/benchmarks/boot.mjs) starts a new process and a cold one-vCPU, 128 MiB guest. The clock includes process startup through the MCP service marker and then the BusyBox recovery shell on the private operator console. The [probe](../../../tests/boot_bench/run.rs) checks isolation, init under 15 ms and memory under 30 MB. The external SDK has a separate clock. An external MCP guest skips the shell.

| Configuration | Strict passes | MCP median, ms | Shell median / p95 / worst, ms |
| --- | ---: | ---: | ---: |
| [Installed QEMU](qemu.jsonl) | 100/100 | 39.96 | 41.12 / 47.01 / 56.16 |
| [Installed direct HVF](installed.jsonl) | 100/100 | 30.64 | 31.68 / 34.51 / 38.23 |
| [Fresh direct HVF](fresh.jsonl) | 97/100 | 76.88 | 77.84 / 94.30 / 265.42 |
| [Fresh direct HVF under load](loaded.jsonl) | 81/100 | 77.34 | 79.17 / 216.78 / 473.95 |
| [Fresh direct HVF, utility load](utility.jsonl) | 96/100 | 62.47 | 63.61 / 85.84 / 319.32 |
| [Installed direct HVF, fresh root under load](root.jsonl) | 100/100 | 34.42 | 36.13 / 41.15 / 45.95 |

For guest image updates, the strongest result came from keeping the signed launcher and kernel installed and using a fresh root each time. With the same normal-priority load, 100/100 finished within 46 ms. This deployment choice assumes a previously installed launcher. First installation remains a separate case.

Fresh installation uses new APFS clones of the signed launcher, kernel and root image per attempt. The fresh-root series replaces only the guest root. The timer starts after staging. No warm-up guest, snapshots, retry filtering, physical host reboots or cache flushes. The [load test](../../../tests/benchmarks/sustained.mjs) runs 128 busy shell jobs in a second VM with four vCPUs. It requires every worker to make progress. The utility series lowers the competing guest's host priority.

**Consistent fresh boots below 100 ms remain an open target.** The first fresh attempt took 265.42 ms, with 224.61 ms elapsed before the launcher's first marker. Under normal load, the worst took 473.95 ms including 440.19 ms to that marker. Across the three full-install series, 17 of the 26 misses had already exceeded the target by the first marker. Those timings include host process launch and scheduling. They cannot be fixed solely by accelerating guest init. The remaining nine misses also need investigation.

A kernel trace showed about 5 ms waiting for tracing metadata during startup. Compiling only `trace_events.o` at `-O3` preserves the recorder, kernel configuration and image size. In a 20-boot development comparison, the [original](ram-kernel.jsonl) and [optimized](trace-kernel.jsonl) direct images had medians of 32.33 and 27.09 ms. Five-boot batches ran in A/B/B/A order during other work. Host costs varied across batches. Use the 100-sample final series for the release estimate.

## Workspace operations

[Live](live.jsonl) and [reusable](reuse.jsonl) transfers ran against 8,192 files in a branch. Each value is a median of 256 batches with 32 one-KiB files, measured through the external SDK. Reuse keeps a guarded, branch-scoped worker on the connection. The ordinary request path starts a new isolated session for every batch.

| Transfer mode | Write MiB/s | Read MiB/s |
| --- | ---: | ---: |
| V7 live | 17.32 | 22.43 |
| V8 live | 17.54 | 23.19 |
| V8 reusable | 41.61 | 52.09 |
| V8 reusable, [four 30 KiB files](transfer.jsonl) | 115.07 | 172.48 |

The 100 MiB/s goal passed for the larger payloads only. Each of the 100 large rounds wrote 120 KiB across two requests to respect the 64 KiB encoded frame limit, read the files in one request and compared their full contents. All writes remain atomic per file. The shared-memory test checks isolation independently of transfer throughput.

[Indexed search](indexed.jsonl) used the same file count and total of 8 MiB. Building the first catalog took 106.76 ms. It stores paths and trigram filters, reopens candidates and refreshes changed files through inotify. The literal fixture has a single match in repetitive synthetic text. More candidates, short queries or different contents can increase costs.

| Query | Live median, ms | Indexed median, ms | Indexed p95 / worst, ms |
| --- | ---: | ---: | ---: |
| Find a path | 5.54 | 0.280 | 0.324 / 0.398 |
| Literal | 49.02 | 0.256 | 0.344 / 25.643 |
| Refresh one edited file and search | — | 0.284 | 0.392 / 0.431 |

The indexed calls passed both median targets. One literal search exceeded 10 ms. The test includes 30 repetitions of each indexed query and ten of each live query. The stress fixture forced a rebuild after 9,001 writes and verified live search after watch exhaustion. Use [live search](../../context.md) for changes that can bypass directory watches, including memory-mapped writes. A connection holding an indexed session can delay changes to branch state from other clients.

## CPU scheduling and concurrency

[On one vCPU](scheduler.jsonl), reservations of 200 and 100 millicores plus a 200-millicore fixed job left 500 to borrow. With weights 100 and 300, applied quotas were 325 and 475. The workers consumed 327 and 475 millicores in the test window. [Managed reservations](../../scheduler.md) guarantee budget admission inside the guest. Host contention, tasks outside the managed pool and VM scheduling affect actual execution.

The second guest ran 128 busy jobs on four vCPUs. All 100 passes changed 128 cgroup quotas. Each pass used a single pool request, alternating between 1,280 and 2,560 millicores. The guest timer excludes transport and waiting for the registry lock. Changes can immediately unthrottle jobs, so a burst stresses the scheduler beyond its ordinary 200 ms sampling rate.

| 128 quotas per request | Guest median / p95, ms | SDK median / p95, ms | SDK below 5 ms |
| --- | ---: | ---: | ---: |
| Burst | 0.381 / 1.485 | 5.09 / 9.46 | 20/50 |
| Spaced 100 ms apart | 0.450 / 1.132 | 2.96 / 6.45 | 41/50 |

The 5 ms target passed for the paced median only. The earlier 24.21 ms reference involved 128 separate PID-checked changes. A pool update redistributes CPU according to the preconfigured policies. It cannot replace an arbitrary list of 128 individual assignments.

The [application sweep](stress.jsonl) passed all 72 batches, three rounds each at 8, 16, 32, 64, 96 and 128 workers per workload. Each used four vCPUs and 2 GiB. Each worker had its own writable branch, PID and cgroup. All 12 full batches refused job 129. The Codex guest used the offline app server with a larger recorder ring. No Codex model turn ran.

| 128 simultaneous jobs | Ready median, ms | List median, ms | Set 128 individual ceilings and locks, ms |
| --- | ---: | ---: | ---: |
| Shell | 153.85 | 0.47 | 21.30 |
| Python | 734.13 | 0.45 | 20.96 |
| Node | 1,365.14 | 0.58 | 28.19 |
| Codex local RPC | 1,496.64 | 0.52 | 22.08 |

[Three larger batches](capacity.jsonl) each launched 512 shell workers, verified unique PID and cgroup membership, set and locked each job's quota, refused job 513, validated every worker's output and discarded every branch. Median time to ready was **983.58 ms**, median completion 2.46 s and median guest usage at the barrier 592.6 MiB. No recorder drops were reported in the 75 batches. The large shell test explicitly requested 2 MiB with an 8 MiB ceiling per worker. The ordinary limit stays at eight jobs. 512 is the configured maximum, and applies to supervised processes. The live Metal test below used two inference slots.

## Shared data, prediction and inference

Four guarded jobs read the same 32 KiB sealed object, including after release. The test rejected a ninth published grant, a stale handle, mutation and access from an unassigned job. The [prefetch test](../../../tests/external_mcp/predict.mjs) checked that two successful transitions permit one bounded preload, and that a failed command breaks the chain. It verified side effects were never replayed. The [host helper](../../sharing.md) is opt-in. An end-to-end application speedup from prefetching has yet to be demonstrated.

[Four warm Metal trials](inference.jsonl) on a dedicated local Ollama 0.20.2 instance used Qwen2.5-Coder 0.5B with two agent accounts and two inference slots. All 128 requests completed, each generating 12 output tokens. Median aggregate throughput was 69.38 output tokens/s, ranging from 46.83 to 83.94. The host was shared with other development work. All 1,536 output tokens and the configured spend matched the controller's accounting. Each trial rejected a budget below the reported 805,522,944-byte GPU allocation. No external provider was used.

The [inference controller](../../inference.md#budget-inference-by-agent) reserves token and spend allowances, orders the bounded queue by priority, and checks the loaded model digest and reported GPU memory before dispatch. It does not partition hardware. Counters reset on controller restart. The trusted host binds account IDs and must protect the daemon. A separate live helper check reduced the waiting guest job to 20 millicores during inference and then cleared the wait.

## Reproduce

Follow the [build instructions](../../../README.md) on a matching Mac. Run the series sequentially. Inspect all JSONL output even if a strict test exits nonzero.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
make kernel build/ram-kernel build/direct-hvf build/bench check developer-image baselines
make verify verify-http verify-compact verify-attachments verify-codex
node tests/external_mcp/latency.mjs > build/latency.jsonl
GROUPS_TO_RUN=warm SAMPLES=100 node tests/external_mcp/latency.mjs > build/warm.jsonl
node tests/external_mcp/scheduler.mjs > build/scheduler.jsonl
CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs > build/live.jsonl
REUSE_TRANSFER=1 CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs > build/reuse.jsonl
node tests/external_mcp/transfer.mjs > build/transfer.jsonl
INDEX_STRESS=1 node tests/external_mcp/indexed.mjs > build/indexed.jsonl
WORKLOADS=shell,python,node,codex node tests/external_mcp/stress.mjs > build/stress.jsonl
WORKLOADS=shell LEVELS=512 node tests/external_mcp/stress.mjs > build/capacity.jsonl
BOOT_RUNS=100 node tests/benchmarks/boot.mjs > build/qemu.jsonl
export BONSAI_HVF="$PWD/build/direct-hvf" BONSAI_BOOT_TRACE=1 BOOT_RUNS=100
node tests/benchmarks/boot.mjs > build/installed.jsonl
FRESH_INSTALL=1 node tests/benchmarks/boot.mjs > build/fresh.jsonl
FRESH_INSTALL=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs > build/loaded.jsonl
FRESH_INSTALL=1 WORKER_CPUS=4 BULK_QOS=utility node tests/benchmarks/sustained.mjs > build/utility.jsonl
FRESH_INSTALL=guest WORKER_CPUS=4 node tests/benchmarks/sustained.mjs > build/root.jsonl
node tests/boot_bench/hvf.mjs
node tests/benchmarks/report.mjs build/installed.jsonl
```

Run the reporter separately for each series to keep guest configurations distinct. [Live inference](../../../tests/inference/budget-live.mjs) requires the dedicated local model described in [the inference guide](../../inference.md). The [emulated ARM KVM check](../../../tests/firecracker/nested.sh) passed Firecracker 1.18 snapshot and rewind. No native Linux KVM or Firecracker timings were collected for this revision. Earlier [v6 measurements](../v6/README.md) used a different host and kernel.
