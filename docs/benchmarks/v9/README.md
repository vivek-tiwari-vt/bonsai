# Bonsai v9 measurements

**Unprepared boots still miss the 100 ms deadline.** In two 100-attempt runs with 128 competing workers and a fresh launcher, kernel and root on each attempt, 192 finished below 100 ms. The combined median was 73.88 ms, p95 was 97.79 ms and the slowest boot took 225.13 ms. An installed launcher and kernel with only the guest root replaced passed 100/100 under the same load.

[ARM runtime f6f965f](https://github.com/vivek-tiwari-vt/bonsai/commit/f6f965f95b6634a738d2718d504673071c43217bf4caf80fb0c9ce98015c7243) · [Intel mitigation 3deae2a](https://github.com/vivek-tiwari-vt/bonsai/commit/3deae2adda1c5dcfc9d1da69acff347f9bc76611fe429e91a6325d0113e4f12e) · [Image hashes](SHA256SUMS) · [Checks and limitations](verification.txt) · [Previous release](../v8/README.md)

See the [pass and miss summary](targets.txt) for the current thresholds.

## Cold launches on Apple M2

8 GiB macOS ARM64 host, Linux 6.12.123, one vCPU, 128 MiB guest. Each [strict launch](../../../tests/boot_bench/run.rs) starts the timer before creating the VMM process. The endpoints are the in-guest MCP service and the first private operator shell prompt. This is a BusyBox command shell. External MCP guests skip it. The [SDK timings](latency.jsonl) include the connection from an external client.

| Configuration | Passed | MCP median, ms | Shell median / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [Installed QEMU](qemu.jsonl) | 100/100 | 36.14 | 37.48 / 42.13 / 47.10 |
| [Fresh QEMU, busy workers](qloaded.jsonl) | 0/100 | 174.47 | 178.14 / 307.88 / 706.09 |
| [Installed direct HVF](installed.jsonl) | 100/100 | 29.77 | 30.79 / 33.74 / 34.55 |
| [Fresh direct HVF](fresh.jsonl) | 94/100 | 81.81 | 82.79 / 103.27 / 307.34 |
| [Fresh direct HVF, busy workers](loaded.jsonl) | 99/100 | 71.88 | 73.21 / 91.97 / 109.63 |
| [Repeat with busy workers](repeat.jsonl) | 93/100 | 73.51 | 74.56 / 120.40 / 225.13 |
| [Fresh direct HVF, utility workers](utility.jsonl) | 96/100 | 61.50 | 62.50 / 94.27 / 184.43 |
| [Installed direct HVF, fresh root, busy workers](root.jsonl) | 100/100 | 32.17 | 33.77 / 38.93 / 45.77 |

The [fresh-install harness](../../../tests/benchmarks/boot.mjs) creates APFS clones of the signed VMM, kernel and read-only root at new paths before every attempt. Staging is separate from the launch clock. Adding recorded staging time to shell time puts 179/200 normal-load direct attempts below 100 ms. That sum excludes test harness overhead. Fresh paths do not reproduce a power cycle, empty host page cache, new executable signature or physical disk download. No prepared-host step, VM restore, dropped first sample or retry filtering was used.

The [load fixture](../../../tests/benchmarks/sustained.mjs) uses a second guest with 2 GiB, four vCPUs, 128 unique cgroups and a CPU loop in each. It checks progress for every worker before and after each series. Utility lowers the competing VM's host priority. The main series uses the default. The installed QEMU path skips an extra shell process for the exact fixed profile. The fresh QEMU run uses the general launcher for its custom kernel path. The direct launcher has a RAM disk, no VirtIO port or persistent disk and a private operator console. Its time is relevant to that smaller profile.

V8 passed 97/100 fresh direct boots alone, 81/100 under normal load and 96/100 with utility load. Performance varied substantially even between back-to-back v9 series. Ten of the 18 missed deadlines in the four fresh direct series occurred before the first VMM marker. The first unloaded attempt took 307.34 ms, including 264.12 ms to that marker. On fresh QEMU, 82 launches had already exceeded the deadline at the first marker. The marker measures when the host reader sees output. It includes process creation, scheduling and runtime startup.

A separate A/B/B/A trial instrumented process creation and tried user-initiated scheduling on the benchmark caller while keeping the competing VM at normal priority. The [first](plain1.jsonl) and [last](plain2.jsonl) control batches passed 98/100 combined. The [two](priority1.jsonl) [priority batches](priority2.jsonl) passed 93/100. The worst attempt took 453.33 ms, with 422.96 ms to the first marker. We kept the existing scheduling policy. The release harness records `spawnMs` on traced launches. The original main series predates that extra field.

## Firecracker on x86_64 Linux KVM

The [workflow](../../../.github/workflows/firecracker.yml) checked VT-x or AMD-V, required a real `/dev/kvm` device and ran Firecracker 1.18.0 in a network-disabled container. These are hardware-backed nested guests on GitHub-hosted runners. No bare-metal or native ARM64 KVM host was available. The [ARM emulation check](../../../tests/firecracker/nested.sh) contributes no latency samples.

Each row below summarizes 100 new VMs. The installed profile still copies a fresh root. Unlike the APFS series, the [Firecracker clock](../../../tests/firecracker/benchmark.mjs) includes file staging. The pressure workload pins the launcher to one available logical CPU and runs 128 competing host processes on the rest. It requires measurable CPU progress from every process. The results include first attempts.

| Runtime and runner | Installed median, ms | Fresh median, ms | Fresh under pressure median / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [8460265, Xeon Platinum 8573C](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51822432233) | [109.07](kvm-51822432233/boots.jsonl) | [117.21](kvm-51822432233/fresh.jsonl) | [166.05 / 175.37 / 203.11](kvm-51822432233/pressure.jsonl) |
| [f6f965f, Xeon 6975P-C](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51823260869) | [121.62](kvm-51823260869/boots.jsonl) | [131.12](kvm-51823260869/fresh.jsonl) | [161.99 / 168.05 / 201.65](kvm-51823260869/pressure.jsonl) |
| [3deae2a, Xeon Platinum 8573C](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51824214935) | [163.68](kvm-51824214935/boots.jsonl) | [172.92](kvm-51824214935/fresh.jsonl) | [239.74 / 248.45 / 301.36](kvm-51824214935/pressure.jsonl) |

In the [first diagnostic guest](kvm-51822432233/verification.txt) Linux warned that RETBleed protection was insufficient. The [second guest](kvm-51823260869/verification.txt) completed the isolation and rewind checks without positive mitigation evidence. We then required Intel call-depth tracking support in the kernel, requested it on Intel Firecracker starts and checked the running kernel's report. The [third guest](kvm-51824214935/verification.txt) reported `Mitigation: Stuffing`. Latency increased on the same reported CPU model. The two runs used separate hosts and revisions, so they do not isolate the cost of mitigation. We kept protection enabled. The x86 diagnostic also logged a PCI configuration warning with PCI disabled. The root disk used VirtIO MMIO.

**Use these runners for trusted test fixtures only.** The Ubuntu layer on the [first](kvm-51822432233/runner.txt) and [third](kvm-51824214935/runner.txt) runners reported RETBleed and speculative store bypass as vulnerable. The [second runner](kvm-51823260869/runner.txt) reported RETBleed as unaffected. A mitigated inner guest cannot establish the security of the hosting layer. Bare-metal timing and host security verification remain open.

**All 900 cold boots reached a command, and zero met the deadline.** Each of the three workflows therefore ended with a failed latency check. All 180 restores returned the expected state. Clone isolation, source resume and reverse rewind passed on all three runs. In the final pressure series, median elapsed times were 12.09 ms at the end of staging, 28.59 ms at host start acknowledgement, 218.00 ms at the guest init marker and 239.74 ms at the shell. The restored prompt took 25.84 ms median and the verified command took 78.52 ms. Restore uses existing state and is excluded from cold results.

## Comparable guests and command latency

[Thirty rotating samples per root](latency.jsonl) used the same QEMU/HVF executable, ARM kernel, RAM, virtual devices and launch profile. The [comparison images](../../../tests/benchmarks/baselines.sh) signal after basic mounts and run `true` directly. Bonsai starts tracing, MCP and an operator shell, then runs the command in a new isolated session. These are specific configurations with different services and security costs.

| Guest | Root bytes | Ready median / p95, ms | First command median / p95, ms |
| --- | ---: | ---: | ---: |
| BusyBox static | 770,048 | 29.65 / 33.23 | 31.93 / 35.42 |
| Alpine 3.25.1 | 4,743,168 | 30.58 / 36.05 | 33.02 / 38.70 |
| Bonsai | 1,773,568 | 35.26 / 40.63 | 41.18 / 45.61 |

Bonsai is 62.6% smaller than this Alpine root and 2.30 times the size of BusyBox. Both baseline fixtures started faster. The separate strict QEMU series went from 41.12 ms median in v8 to 37.48 ms, still above 30 ms. In the rotating comparison Bonsai went from 44.09 to 35.26 ms.

On a 256 MiB developer VM, SDK connection took 82.71 ms median and 94.81 ms p95. Launch through the first Python command took 123.03 ms median. [100 warm calls per command](warm.jsonl) include the host SDK, a separate cgroup, namespace creation, execution, output and teardown.

| Isolated command | v8 median, ms | v9 median / p95 / max, ms |
| --- | ---: | ---: |
| true | 1.13 | 0.843 / 1.171 / 8.880 |
| Python | 10.09 | 10.46 / 19.08 / 22.47 |
| Node | 22.39 | 23.03 / 27.22 / 183.64 |

The 0.5 ms median goal remains open. Python and Node medians regressed slightly. The bus now owns the VirtIO port directly. The single-threaded supervisor creates namespaces with Linux syscalls and the bus drains both output streams with one reader per job.

## Size and compression

The ARM64 read-only base grew by 8,192 bytes to **1.69 MiB**. It is below the 2 MiB limit. The kernel adds 9,179,144 bytes for QEMU or 8,345,608 bytes for direct HVF. The direct executable is 53,056 bytes. Desktop, developer tools, models, workspace storage and agent CLIs are separate.

[150 rotating QEMU boots](compression.jsonl) compared [five ways to pack the same files](../../../tests/benchmarks/compression.sh). LZ4 HC remains the default. It saved 38.0% versus uncompressed SquashFS and 15.1% versus ordinary LZ4. Gzip saved another 249,856 bytes at a cost of 9.90 ms median.

| SquashFS | Root bytes | Ready median / p95, ms |
| --- | ---: | ---: |
| Uncompressed | 2,859,008 | 34.50 / 43.20 |
| Gzip level 9 | 1,523,712 | 46.08 / 58.80 |
| LZ4 | 2,088,960 | 35.97 / 42.42 |
| LZ4 HC | 1,773,568 | 36.18 / 50.28 |
| LZ4 HC, 64 KiB blocks | 1,826,816 | 36.34 / 51.11 |

## Workspace transfers and search

The [ordinary](live.jsonl) and [reusable](reuse.jsonl) series each measure 256 batches of 32 one-KiB files through the external SDK. The worker keeps branch isolation and reuses its session. The public protocol remains JSON. The private bus-to-worker channel can now carry bounded UTF-8 payloads without parsing them as JSON a second time.

| Median throughput | Write MiB/s | Read MiB/s |
| --- | ---: | ---: |
| Ordinary session | 19.28 | 24.52 |
| Reusable session, v8 | 41.61 | 52.09 |
| Reusable session, v9 | 40.88 | 54.94 |
| [Four 30 KiB files, v9](transfer.jsonl) | 128.93 | 176.34 |

The smaller writes regressed by 1.8%. The 100 MiB/s goal passed only for the larger payloads in both directions. Each of 100 large rounds used two writes to stay within the frame limit and one read with content verification.

The [pipeline helper](../../../tools/transfer.mjs) overlaps up to eight independent requests. [One guest](pipeline1.jsonl) and [four guests](pipeline4.jsonl) split 8,192 files totaling 8 MiB per pass. Each guest had one vCPU. Including [four repeats](window-repeats.jsonl), the median of five whole-transfer rates was 38.45 MiB/s write and 73.21 read for one workspace, 95.90 write and 164.57 read for four independent workspaces. Aggregate writes ranged from 54.21 to 109.63 MiB/s. This does not accelerate a single ordered stream across four machines.

[Indexed search](indexed.jsonl) built the 8 MiB fixture in 121.38 ms. Thirty repetitions per query measured median path lookup at 0.281 ms, literal search at 0.257 ms and refresh after a change at 0.295 ms. The worst of these 90 calls was 0.505 ms. The live medians were 5.45 and 48.66 ms for path and literal search. The fixture has one literal match. Broad queries or writes outside directory watches can require [live scans](../../context.md).

## Scheduling, capacity and inference

[All 100 pool changes](scheduler.jsonl) updated all 128 cgroups. The test alternated between 1,280 and 2,560 millicores. Each row uses 50 requests and the scheduler's nearest-rank statistics. Both medians passed 5 ms. One spaced request took 10.41 ms.

| 128-job rebalance | Guest median / p95, ms | SDK median / p95, ms | SDK below 5 ms |
| --- | ---: | ---: | ---: |
| Burst | 0.324 / 0.406 | 1.99 / 3.05 | 50/50 |
| Spaced 100 ms apart | 0.481 / 0.941 | 1.14 / 2.85 | 49/50 |

[72 application batches](stress.jsonl) and [three 512-worker batches](capacity.jsonl) passed on four vCPUs and 2 GiB. The sweep used three repetitions at 8, 16, 32, 64, 96 and 128 jobs. Each job had a separate branch, PID and cgroup. At each configured ceiling, the next job was refused. No recorder drops were reported.

| Concurrent jobs | Ready median, ms | List median, ms | Set individual quotas and locks, ms |
| --- | ---: | ---: | ---: |
| 128 shell | 133.10 | 0.46 | 18.38 |
| 128 Python | 751.04 | 0.49 | 20.28 |
| 128 Node | 1,635.53 | 0.63 | 24.70 |
| 128 offline Codex RPC | 1,304.86 | 0.46 | 20.73 |
| 512 shell | 889.95 | 1.60 | 117.59 |

Individual quota updates require one PID-checked request per job. A pool change redistributes the available CPU using existing policies. The former is more expensive. 512 is the tested shell ceiling, and eight remains the default. The Codex tests used local app-server requests.

[128 local model requests](inference.jsonl) ran against a separate preloaded Ollama Metal server using Qwen2.5-Coder 0.5B, two inference slots and four groups of 32 requests. The model produced 1,536 tokens at 91.54 output tokens/s across the timed groups. Four over-budget requests were refused. A separate helper test verified a guest dropped to its 20-millicore reservation during generation and left the wait state afterwards. No external model services or credentials were used.

## Reproduce and check deadlines

Use the [ARM setup](../../../README.md) and build the [direct launcher](../../direct-hvf.md) on an Apple Silicon Mac. Use separate checkouts on each architecture. For Linux hardware follow the [KVM procedure](../../kvm.md). Start with an empty output directory. A missed deadline sets a nonzero exit code. Run each command even when a preceding timing gate fails. Keep stderr for diagnostics.

```sh
export ACCEL=hvf QEMU="$PWD/build/qemu-small/qemu-system-aarch64"
make kernel build/ram-kernel build/direct-hvf check developer-image baselines build/bench
make verify verify-http verify-attachments verify-compact verify-codex
out=build/measure
mkdir -p "$out"
node tests/external_mcp/latency.mjs >"$out/latency.jsonl"
GROUPS_TO_RUN=warm SAMPLES=100 node tests/external_mcp/latency.mjs >"$out/warm.jsonl"
node tests/external_mcp/scheduler.mjs >"$out/scheduler.jsonl"
CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs >"$out/live.jsonl"
REUSE_TRANSFER=1 CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs >"$out/reuse.jsonl"
GUESTS=1 node tests/external_mcp/pipeline.mjs >"$out/pipeline1.jsonl"
GUESTS=4 node tests/external_mcp/pipeline.mjs >"$out/pipeline4.jsonl"
node tests/external_mcp/transfer.mjs >"$out/transfer.jsonl"
INDEX_STRESS=1 node tests/external_mcp/indexed.mjs >"$out/indexed.jsonl"
WORKLOADS=shell,python,node,codex node tests/external_mcp/stress.mjs >"$out/stress.jsonl"
WORKLOADS=shell LEVELS=512 node tests/external_mcp/stress.mjs >"$out/capacity.jsonl"
export BOOT_RUNS=100 WORKER_CPUS=4
node tests/benchmarks/boot.mjs >"$out/qemu.jsonl"
export BONSAI_BOOT_TRACE=1 BONSAI_HVF="$PWD/build/direct-hvf"
node tests/benchmarks/boot.mjs >"$out/installed.jsonl"
FRESH_INSTALL=1 node tests/benchmarks/boot.mjs >"$out/fresh.jsonl"
FRESH_INSTALL=1 node tests/benchmarks/sustained.mjs >"$out/loaded.jsonl"
FRESH_INSTALL=1 BULK_QOS=utility node tests/benchmarks/sustained.mjs >"$out/utility.jsonl"
FRESH_INSTALL=guest node tests/benchmarks/sustained.mjs >"$out/root.jsonl"
node tests/boot_bench/hvf.mjs
FRESH_INSTALL=1 node tests/benchmarks/sustained.mjs >"$out/repeat.jsonl"
unset BONSAI_HVF
FRESH_INSTALL=1 node tests/benchmarks/sustained.mjs >"$out/qloaded.jsonl"
unset BONSAI_BOOT_TRACE BOOT_RUNS
node tests/benchmarks/targets.mjs "$out"
```

Run `make benchmark-compression` separately. [Local inference](../../inference.md) needs the dedicated offline model. For a recorded series, use `node tests/benchmarks/report.mjs docs/benchmarks/v9/loaded.jsonl`. The [target checker](../../../tests/benchmarks/targets.mjs) validates complete series and includes misses when computing medians. This command returns nonzero on the recorded data.

```sh
node tests/benchmarks/targets.mjs docs/benchmarks/v9 docs/benchmarks/v9/kvm-51824214935
```
