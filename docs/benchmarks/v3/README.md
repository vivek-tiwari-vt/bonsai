# Bonsai ARM64 measurements

Apple M2, 8 GiB RAM, QEMU 11.2.0 with HVF, Linux 6.12.123 headless and 6.18.71 workstation. See [raw verification output](verification.txt), [artifact hashes](SHA256SUMS), [prior version](../v2/README.md) and [feature decisions](../../developer-research.md).

The immutable root is **2,199,552 bytes** (2.10 MiB) including the 528,704-byte static init. The directly loaded kernel adds 9,179,144 bytes for **11,378,696 bytes** total. The previous pair was 10,758,152 bytes. The increase includes a 28 KiB larger root and a 578 KiB larger kernel with additional hardening. Developer runtimes, desktop, Wine, dependency bundles and models stay off the default disk.

## Fresh boot

The final build passed **210/210** strict launches across the three standalone series and one separate core verification boot at 61.390 ms. It missed the target when other VMs were busy. See the overlap tests below.

| Strict series | Passed | MCP median / p95 / max, ms | Shell median / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [Direct](direct.jsonl) | 100/100 | 47.87 / 55.69 / 86.45 | 49.06 / 57.86 / 88.74 |
| [After stress](repeat.jsonl) | 100/100 | 47.74 / 54.67 / 60.40 | 48.86 / 56.24 / 61.50 |
| [Three-second gaps](spaced.jsonl) | 10/10 | 76.63 / 88.15 / 91.69 | 77.67 / 89.54 / 93.09 |

Across the 200 back-to-back launches the median was 48.96 ms and p95 was 57.30 ms. The previous installed series measured 49.04 and 52.22 ms respectively. Median guest usage was 14.85 MB and median host process RSS was 69.78 MB including resident guest pages. Do not sum the two figures.

Every strict attempt starts a new QEMU process with one vCPU, 128 MiB and a read-only disk. The clock starts before the launcher script and records the guest MCP marker and shell prompt. The harness waits 200 ms after readiness before sampling memory and testing isolation. It rejects any failed probe, readiness at or above 100 ms, PID 1 setup at or above 15 ms, or guest usage over 30 MB. The launcher provisions only the required VirtIO MMIO transports, two for these boots and up to seven for a fully attached VM. No preflight, snapshot, unrecorded warmup or retry was used in the direct series. The VMM was already installed and host file caches could be warm. No host power cycles or explicit cache evictions were performed.

A [development run](first.jsonl) on an earlier kernel missed once in 100 attempts at 100.105 ms. An earlier smoke test during compilation reached 125.395 ms. A separate 2 GiB Wine workstation check on the new kernel reached a shell in 111.864 ms. The software-emulated headless smoke took 1,267 ms. These are different configurations from the strict headless series.

### Booting while another guest works

Each test launched a stream of Python and then Node.js batches in parallel with a separate stream of strict one-vCPU boots. The two streams start together. Worker creation, teardown and scheduling vary, so individual samples need not overlap the peak of a batch. These tests measure the effect of a busy host and do not establish a latency guarantee.

| Other guest | Worker batches | Strict passes | Shell median / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [128 jobs, 4 vCPU, 2 GiB](concurrent.jsonl) | 10/10 | [45/50](loaded.jsonl) | 67.86 / 122.85 / 138.57 |
| [128 jobs, 2 vCPU, 2 GiB](two-workers.jsonl) | 8/8 | [74/75](two.jsonl) | 52.25 / 72.19 / 105.06 |
| [128 jobs, 1 vCPU, 2 GiB](single-workers.jsonl) | 8/8 | [99/100](single.jsonl) | 50.85 / 62.34 / 107.08 |
| [64 jobs, 2 vCPU, 1 GiB](shared-workers.jsonl) | 20/20 | [99/100](shared.jsonl) | 50.70 / 75.31 / 147.52 |
| [128 jobs, 2 vCPU, background](background-workers.jsonl) | 5/10 | [99/100](background.jsonl) | 51.27 / 59.13 / 133.42 |
| [Same worker run, later Node.js phase](background-workers.jsonl) | same run | [99/100](background-node.jsonl) | 54.15 / 67.92 / 146.73 |

Across these six different load experiments, **515 of 525** foreground boots passed. The slowest 64-job overlap boot had already spent 137.62 ms by the end of guest setup. The measured PID 1 routine itself took 0.715 ms. This leaves the host, VMM and early kernel paths to investigate. Reducing the worker VM from four to two to one CPU slowed median 128-job Node.js completion from 2.46 to 3.14 to 5.50 seconds. On this host, start with two vCPUs for a bulk guest when interactive boots matter. Reserve separate host capacity for a hard latency target.

The macOS background policy slowed Python job completion to a 16.01 s median. The first 100 boots finished during the Python phase. A second direct series started during the Node.js phase. All five background Node.js batches reached readiness but missed the 45 s completion deadline. The first two failures preceded the additional desktop tests. Keep the default priority. The 72 normal stress batches below are independent of these pressure experiments.

## Same-host comparison

[Thirty rotations](latency.jsonl) used the same kernel and VM size, alternating boot order. Time is in ms from launching the VM. Memory is decimal MB after the first command. The simple shells run `true` directly. Bonsai starts the workspace, recorder and MCP, then runs `true` through an isolated job.

| Image | Root bytes | Ready median / p95 / max | First command median | Guest MB median |
| --- | ---: | ---: | ---: | ---: |
| Static BusyBox | 770,048 | 40.39 / 43.46 / 46.44 | 42.78 | 12.16 |
| Alpine 3.25.1 | 4,743,168 | 41.20 / 44.10 / 93.82 | 43.92 | 12.51 |
| Bonsai | 2,199,552 | 46.02 / 48.49 / 56.35 | 51.95 | 15.17 |

BusyBox won on size and basic shell latency. Bonsai used 53.6% less disk than Alpine and took 4.82 ms longer to reach the prompt at the median. Public numbers use different boundaries. [Firecracker](https://firecracker-microvm.github.io/) gives a sub-125 ms KVM microVM startup figure. The [Unikraft evaluation](https://arxiv.org/abs/2104.12721) reports 3–40 ms total for specialized application images. Neither is a head-to-head test of this workload.

The 53,264,384-byte developer image with 256 MiB guest RAM took 96.33 / 107.06 ms median / p95 through external MCP connection and 140.69 / 158.49 ms through Python `pass`. In an existing guest, isolated `true` took 1.25 / 4.90 ms, Python 12.99 / 16.17 ms and Node.js 27.82 / 31.26 ms. Node.js reached 194.16 ms once. The prior warm Node.js median was 23.39 ms. Versions were Python 3.14.11, Node.js 26.15.1 and Git 2.56.1. Results include host load variation.

## Compression

[Thirty rotations per setting](compression.jsonl) packed the same file tree. The default repack matched the release root byte for byte. Latency includes VM startup. It does not measure offline packing speed.

| SquashFS | Bytes | Ready median / p95, ms | First command median, ms |
| --- | ---: | ---: | ---: |
| Uncompressed | 3,522,560 | 45.45 / 55.81 | 51.30 |
| gzip 9 | 1,875,968 | 58.28 / 66.35 | 64.89 |
| LZ4 | 2,576,384 | 46.67 / 48.61 | 52.43 |
| LZ4 HC, default | 2,199,552 | 46.64 / 50.32 | 52.62 |
| LZ4 HC, 64 KiB blocks | 2,256,896 | 47.10 / 49.57 | 53.20 |

LZ4 HC saved 37.6% versus uncompressed and 14.6% versus LZ4 with nearly identical median readiness to LZ4. Gzip saved another 14.7% relative to HC but took 11.64 ms longer at the median. These results support retaining LZ4 HC for the boot disk.

## Search and transfer

The [large fixture](context.jsonl) used 8,192 one-KiB text files in one branch. Results include the external SDK, transport and guest after connecting. All transferred bytes and query hits were checked. This is a small-file text workload. It does not measure model weight transfer, binary copy or semantic search.

| Operation | Samples | Median / p95, ms | Median MiB/s |
| --- | ---: | ---: | ---: |
| Single write | 32 | 0.92 / 3.69 | 1.06 |
| Single read | 32 | 0.86 / 1.08 | 1.13 |
| Write 32 files | 256 | 2.53 / 5.25 | 12.35 |
| Read 32 files | 256 | 2.24 / 5.32 | 13.94 |
| Filename lookup | 10 | 5.81 / 6.51 | |
| Literal search through 8 MiB | 10 | 48.90 / 53.64 | 163.60 scanned inside guest |

Batching improved median throughput by about 12×. Returning structured results alone reduced one SDK response from 2,196 to 1,107 bytes. A four-entry truncated change summary took 6.77 ms once. A separate 393,216-byte UTF-8 fixture round-tripped in pages. [Search limits and exclusions](../../context.md) apply.

## Parallel work

All 72 batches passed. A fresh four-vCPU, 2 GiB guest ran 8, 16, 32, 64, 96 and 128 simultaneous jobs in three trials per level for each workload. The timer starts before branching from an existing checkpoint. Each job occupied its own cgroup and writable workspace. All 12 attempts to admit job 129 failed as required. The final event counters reported zero losses in these runs. The default limit is eight and the tested software ceiling is 128. Memory admission can reduce both.

| 128 simultaneous jobs | Median to all ready | Median guest MB at readiness | Median to completion |
| --- | ---: | ---: | ---: |
| Shell file tasks | 158 ms | 147 | 455 ms |
| Python code and tests | 741 ms | 773 | 1,348 ms |
| Node.js code and tests | 1,302 ms | 1,573 | 1,783 ms |
| Codex CLI 0.130.0 app servers | 1,254 ms | 984 | Local RPCs completed by readiness |

The [language jobs](stress.jsonl) wait at a barrier and verify output after release. The [Codex app servers](codex.jsonl) use the high-capacity image and complete offline initialization and thread listing. They do not run model inference. Compared with the previous build, median readiness at 128 jobs increased by 6–69 ms across these workloads. Node.js completion improved from 1,900 to 1,783 ms. This experiment cannot isolate the impact of individual changes.

## Functional checks

- The Linux workspace and desktop tests passed 24 cases including the separate 128-process test. Three broker tests and a Firecracker controller fixture passed. The guest probe checked five sysctl settings, seccomp mode, no new privileges and zero effective capabilities. The denial suite rejected 12 host requests. A deliberate overflow counted 1,579 dropped events. The log can lose data.
- A 500-file rollback and SHA-256 check took 3.977 ms. Three forced restarts, exclusive disk access, sync, recovery and corrupt metadata rejection passed. The combined VM used all seven transports, including the persistent workspace, shared dependency disk, models, desktop and MCP. The scheduling test included varying allocations, eight simultaneous profiled jobs, failure fallback and frozen reservations.
- The host selector checked competing proposals in 44.00 ms once. Regression mode separately verified a repeated baseline failure and skipped an unnecessary edit. Branch checks use operator-owned test expectations.
- A compact handoff omitted both output streams and file bodies, reported a 2 MiB generated artifact by size, replayed the same check and refused changed inputs or commands.
- [Five extra desktop runs](desktop.jsonl) during the background worker experiment each started five branches, rejected branch three, discarded it and displayed the promoted result. All five branches were ready in 37.82–43.62 ms with 2.06–4.11 MB combined additional usage. The synthetic workload used a deterministic client and a local fixture credential. It demonstrates this flow only.
- Firecracker 1.18.0 passed full snapshot, two live isolated clones, source resume and original restoration through KVM inside an emulated ARM64 host. [Native performance](../../kvm.md) remains unmeasured. This Mac does not expose native Linux KVM.
- [Local inference](../../inference.md) used an isolated Ollama service with cloud disabled. The [two-VM repeat](guests.jsonl) on the final image saved both replies to the right guest. The earlier warm model benchmark measured 79.51 tokens/s single and 130.56 aggregate with two concurrent generations. The first model load took 24.91 seconds. A burst of 128 admitted two and rejected 126 with recovery. No model quality evaluation was performed.
- [Headful display](../../bonsai-desktop.png) with Niri, focused GTK field edits, window control, desktop detach, workstation and offline CLI checks passed. The synthetic screen used 64 compact tokens, 285 full-tree tokens or 765 estimated high-detail image tokens. The optional desktop image is 232,443,904 bytes. GTK warned that its image decoder ran without Bubblewrap isolation. Use trusted content only.
- Wine 11.21 ran the Windows ARM64 console fixtures and prefix rollback. Display, OLE and GnuTLS warnings remain. No Windows GUI or Windows x86 result is claimed.

## Reproduction

Follow the [build instructions](../../../README.md) on an ARM64 host. These checks ran in stages. Build the optional fixtures before measuring, run the performance suites serially and keep all raw attempts. The first direct series here followed the kernel build. For a complete installation, `make ACCEL=hvf acceptance` also exercises the large optional images. The scanner and real model checks have their own [skill](../../dependency-cache.md) and [inference](../../inference.md) instructions.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
make kernel check build/bench
BOOT_RUNS=100 node tests/benchmarks/boot.mjs >build/direct.jsonl
make verify verify-compact verify-calibration desktop-preview verify-workstation verify-firecracker-nested
make verify-attachments verify-skills benchmark-compression
CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs >build/context.jsonl
make baselines verify-codex
node tests/external_mcp/latency.mjs >build/latency.jsonl
node tests/external_mcp/stress.mjs >build/stress.jsonl
WORKLOADS=codex node tests/external_mcp/stress.mjs >build/codex.jsonl
BOOT_RUNS=100 node tests/benchmarks/boot.mjs >build/repeat.jsonl
BOOT_RUNS=10 BOOT_INTERVAL_MS=3000 node tests/benchmarks/boot.mjs >build/spaced.jsonl
node tests/benchmarks/report.mjs docs/benchmarks/v3/{direct,repeat,spaced,compression,latency,context,stress,codex}.jsonl
```

To evaluate host contention, use separate output prefixes. Each command runs two independent streams and returns a failure if any boot or batch misses its gate. The optional background setting uses macOS taskpolicy or nice on other systems. Only macOS was tested.

```sh
WORKER_CPUS=4 BOOT_RUNS=50 sh tests/benchmarks/pressure.sh build/loaded
WORKER_ROUNDS=4 BOOT_RUNS=75 sh tests/benchmarks/pressure.sh build/two
WORKER_CPUS=1 WORKER_ROUNDS=4 BOOT_RUNS=100 sh tests/benchmarks/pressure.sh build/single
WORKERS=64 WORKER_RAM=1024M WORKER_ROUNDS=10 sh tests/benchmarks/pressure.sh build/shared
BULK_BACKGROUND=1 sh tests/benchmarks/pressure.sh build/background
```
