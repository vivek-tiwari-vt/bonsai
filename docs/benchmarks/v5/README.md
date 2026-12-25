# Bonsai v5 measurements

Apple M2, 8 GiB, macOS ARM64, QEMU 11.2.0 with HVF and a Linux 6.12.123 headless guest. [Verification extracts](verification.txt) · [Artifact hashes](SHA256SUMS) · [Previous release](../v4/README.md)

The read-only root is **2,203,648 bytes** (2.10 MiB), up one 4 KiB block from v4. The static init is still 528,704 bytes and the headless kernel 9,179,144 bytes. Together the kernel and root use 11,382,792 bytes (10.86 MiB). The optional host VMM fell from 7,332,640 to 4,739,376 bytes by stripping symbols and omitting the application icon. The Hypervisor entitlement remains in place. The desktop is a separate 232,443,904-byte disk, unchanged in size.

## First launch

**The unconditional 100 ms target remains open.** Each strict attempt starts a new VMM process with one vCPU, 128 MiB RAM and an immutable SquashFS root. The timer begins before the launcher shell. MCP readiness is the guest marker. Shell readiness is the operator prompt. Isolation probes, PID 1 under 15 ms and a 30 MB guest budget after 200 ms of settling are mandatory. No retries, snapshots or preparation script were used. Host caches can persist. There was no host power cycle or forced cache eviction.

The [small VMM](../../../tools/build-hvf.sh) now reports optional elapsed times to its first marker in main and to the end of QEMU initialization. These include launch and pipe delivery. They distinguish time spent before guest startup from work inside Linux. No particular macOS subsystem can be identified from these markers alone. Single-vCPU foreground guests request user-initiated scheduling. Bulk work can use utility priority independently.

| Experiment | Under 100 ms | First shell, ms | First VMM main marker, ms |
| --- | ---: | ---: | ---: |
| [Existing v4 before changes](before.jsonl) | 9/10 | 117.29 | unavailable |
| [First development scheduling build](qos.jsonl) | 23/25 | 287.48 | unavailable |
| [New link with timing markers](trace.jsonl) | 14/15 | 188.33 | 128.70 |
| [First stripped build](strip.jsonl) | 19/20 | 258.44 | 177.86 |
| [Final signed host build](host-install.jsonl) | 24/25 | 270.21 | 180.71 |
| [First root rebuild during other builds](image.jsonl) | 19/20 | 161.25 | 42.01 |
| [New VMM and root file per boot](installs.jsonl) | 0/30 | 319.46 | 262.53 |
| [New root with installed VMM](fresh-root.jsonl) | 30/30 | 71.06 | 23.85 |
| [Rebuild with unchanged bytes](rebuild.jsonl) | 10/10 | 73.41 | 14.22 |

Development samples include concurrent builds and tests. The first scheduling build also had a 649.75 ms outlier. In the 30 fresh installations, the median time just to the main marker was **124.34 ms**, and median shell readiness was **176.15 ms**. The launcher used `cp -c` for each new path, with identical signed executable contents and the installed kernel. Copy time is excluded. These measurements cannot be described as cold physical host boots. Reuse an installed VMM across guest deployments. The build now compares signed bytes before replacing an identical executable.

The [repeat build](rebuild.jsonl) retained the same inode and SHA-256. This avoids paying the new-file penalty for an identical build. Changed VMM releases still require a new file.

## Booting while another guest works

| Series | Passed | Shell p50 / p95 / max, ms | MCP p50 / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [Standalone](direct.jsonl) | 100/100 | 46.11 / 51.69 / 89.92 | 44.92 / 50.10 / 88.59 |
| [Standalone repeat](repeat.jsonl) | 100/100 | 41.35 / 45.38 / 51.34 | 40.30 / 44.11 / 49.90 |
| [Three-second pauses](spaced.jsonl) | 10/10 | 46.15 / 51.41 / 51.94 | 45.12 / 50.19 / 50.63 |
| [Four worker CPUs, normal](normal.jsonl) | 94/100 | 62.82 / 106.44 / 167.95 | 60.70 / 102.15 / 164.30 |
| [Four worker CPUs, utility](load.jsonl) | 100/100 | 45.74 / 59.88 / 95.52 | 44.63 / 57.75 / 90.60 |
| [Continuous CPU loops, utility](burn-repeat.jsonl) | 100/100 | 40.25 / 46.43 / 55.68 | 39.17 / 45.28 / 54.30 |
| [New root, two worker CPUs, normal](two.jsonl) | 98/100 | 52.55 / 75.18 / 116.16 | 49.72 / 69.90 / 102.21 |
| [New root, four worker CPUs, utility](fresh-load.jsonl) | 100/100 | 51.51 / 59.18 / 89.22 | 48.72 / 55.54 / 85.32 |
| [New root, continuous CPU loops, utility](fresh-burn.jsonl) | 100/100 | 44.70 / 50.36 / 77.60 | 42.27 / 47.66 / 64.89 |

Across the [first](direct.jsonl) and [second](repeat.jsonl) standalone series, all 200 passed with a median of 44.02 ms and p95 of 49.05 ms to shell. The additional ten spaced runs passed as well. With utility priority the two installed-root workloads passed 200/200, median 43.08 ms, p95 53.57 ms and maximum 95.52 ms.

The 20-batch experiments run a second 2 GiB four-vCPU guest to run batches of 128 Python or Node.js jobs. Batches include setup and teardown gaps. Normal priority missed six launches. The matched utility run met the gate on all 100, at a throughput cost. Python median batch completion went from 1.30 to 2.07 seconds and Node.js from 1.91 to 3.47 seconds. All [normal](normal-workers.jsonl) and [utility](load-workers.jsonl) worker batches completed. The [sustained test](burn-repeat.jsonl) instead confirms 128 distinct unfrozen cgroups both before and after the boot stream, with positive CPU deltas for every job.

For fresh roots, [two worker CPUs at normal priority](two-workers.jsonl) completed all 12 batches but two foreground boots exceeded the deadline. [Four worker CPUs at utility priority](fresh-load-workers.jsonl) completed all 20 batches. Across the mixed and continuous tests with new roots, **200/200 passed at utility priority** with four worker CPUs. Median shell latency was 48.27 ms, p95 58.29 ms and maximum 89.22 ms. The samples do not establish an upper bound on scheduling delays.

## File transfer and search

The [new transfer path](../../context.md) reuses one checked directory descriptor for adjacent files in the same batch. It reopens every leaf with no symlink following, preserves per-file checks and atomic replacement, and avoids serializing intermediate JSON objects. A batch is still a sequence of individual operations. A later failure can leave earlier writes in place.

| Median payload throughput, MiB/s | Write | Read |
| --- | ---: | ---: |
| [v3](../v3/README.md) | 12.35 | 13.94 |
| [v4 across three guests](../v4/README.md) | 8.28 | 12.36 |
| v5 across three guests | **17.09** | **22.68** |

Each [run](context.jsonl) and both [second](context-2.jsonl) and [third](context-3.jsonl) trials transferred 8,192 one-KiB files through MCP. Across 768 batches per direction, median / p95 time for 32 files was 1.83 / 4.81 ms write and 1.38 / 4.13 ms read. Single-file medians were 0.91 / 0.87 ms. Filename search took 5.74 ms and an 8 MiB literal search 50.28 ms at the median, equivalent to 159.10 MiB/s scanned in the guest.

An independent paired check alternated [v4](paired-v4-1.jsonl) and [development v5](paired-v5-1.jsonl) disks on the same earlier VMM. Three trials per disk yielded **7.16 to 15.93 MiB/s write** and **9.59 to 20.51 MiB/s read**. The development disk included the transfer change before the final audit protocol. Across the two measurements, scheduling and concurrent builds varied. All reads were checked, along with repeated paths, permissions, traversal, symlinks and FIFOs.

## Same-host comparisons

[30 rotations](latency.jsonl) per image, one CPU and 128 MiB, same Linux kernel. The simple shells run `true` directly. Bonsai starts its agent services and launches the first command in an isolated session. All times are ms from VM launch.

| Guest | Root bytes | Shell median / p95 | Command median / p95 |
| --- | ---: | ---: | ---: |
| Static BusyBox | 770,048 | 35.13 / 37.19 | 37.61 / 39.64 |
| Alpine 3.25.1 | 4,743,168 | 35.70 / 42.39 | 38.37 / 45.11 |
| Bonsai | 2,203,648 | 40.20 / 44.96 | 45.66 / 51.29 |

The 256 MiB developer guest used 90.96 / 96.57 ms through the external SDK and 134.62 / 141.19 ms through Python `pass`. Warm median command times in a running VM were 1.04 ms for `true`, 12.04 ms for Python and 22.96 ms for Node.js. Warm Node.js peaked at 175.90 ms.

[Compression trials](compression.jsonl) rotated five settings 30 times with identical files. The default repack matched the release image byte for byte. LZ4 HC saved 37.4% versus raw and 14.6% versus LZ4. Gzip saved another 323,584 bytes and added 11.25 ms to median boot.

| SquashFS | Bytes | Shell median / p95, ms |
| --- | ---: | ---: |
| Raw | 3,522,560 | 39.82 / 45.46 |
| gzip 9 | 1,880,064 | 51.99 / 58.97 |
| LZ4 | 2,580,480 | 40.54 / 47.06 |
| LZ4 HC | 2,203,648 | 40.74 / 44.52 |
| LZ4 HC, 64 KiB | 2,260,992 | 41.39 / 43.12 |

## Parallel workers

All [54 shell and interpreter](stress.jsonl) and [18 offline Codex](codex.jsonl) batches passed with no reported event losses. Each workload ran three times at 8, 16, 32, 64, 96 and 128 concurrent jobs, using four vCPUs and 2 GiB. All 12 attempts to add job 129 were refused. This is a configured cap. The offline Codex CLI 0.130.0 app servers completed local RPC checks and used the optional larger recorder. No model turn or remote API was involved.

| 128 simultaneous jobs | Median all ready, ms | Median guest MB | Median completion, ms |
| --- | ---: | ---: | ---: |
| Shell | 148 | 146 | 423 |
| Python | 761 | 772 | 1,245 |
| Node.js | 1,519 | 1,572 | 2,028 |
| Codex app server | 1,294 | 993 | Local RPC by readiness |

## Model KV reuse

The [raw Qwen2.5-Coder 0.5B data](../../../tests/inference/kv-m2.jsonl) include one initial 1,223.24 ms request followed by 12 rotated pairs through a private llama.cpp b13710 socket. Each item was measured with and without prefix reuse. The controller's exact-response cache was off and every request decoded new tokens. All 12 shared calls reused 874 prompt tokens, leaving 16 or 17 to evaluate. Median prefill fell from 413.18 to 24.61 ms and median total time from 436.18 to **49.01 ms**. These short replies measure prefix reuse and do not establish code quality or general throughput. Use a [dedicated engine per trust domain](../../inference.md). One engine slot serializes requests. Closing the controller alone does not clear that slot.

## Security and recovery

- The [audit protocol](../../audit.md) passed ten host cases, including bad UTF-8, premature EOF, timeout, missing events and decreasing counters. [20 immediate disconnects](audit-stress.jsonl) each preserved 264 records, including all 256 test opens and the last unlink. SHA-256, byte count, event count and permissions matched. The separate forced ring overflow dropped 1,579 events. The receipt detects reported loss and cannot prove full kernel coverage.
- [20 breaker rounds](breakers.jsonl) exercised elapsed time, output and repeated lines, then eight parallel loops. The 100 ms wall threshold took 115.95 ms median to report. The 500-file rollback with SHA-256 took 4.06 ms. Three forced restarts preserved synced workspace changes. Exact-destination broker, 256 replay denials, syscall checks and the offline skill scan passed.
- The desktop session inherited a syscall filter and no-new-privileges. The semantic socket rejected UID 1001 despite write access and kept routing operator requests after path replacement. The initial probe's short-reading grep triggered broken-pipe diagnostics. Reading the entire reply fixed the probe. Desktop and workstation reruns passed at 73.20 and 105.82 ms. A separate busy-host workstation launch took 160.42 ms. GTK continues to warn that Bubblewrap is unavailable. Desktop applications sharing a user and display still require trust. The virtual preview matched the existing [screenshot](../../bonsai-desktop.png).
- Firecracker 1.18.0 passed cloning, source isolation, restore and two reverse-order rewinds of a blocked worker on emulated ARM64 KVM. The Mac and its ARM64 Podman VM lack `/dev/kvm`. The repository had zero configured self-hosted runners. [Native performance](../../kvm.md) remains unmeasured. Software-emulated headless smoke took 1,316.43 ms. Offline Codex, Claude Code, Alpine OCI and ARM64 Wine console fixtures passed. The Wine workstation reached a prompt in 162.72 ms and logged GUI, RPC and driver warnings.

## Reproduce the strict gate

Build the [images and the optional macOS VMM](../../../README.md), `build/bench` and the developer disk first. Run from the checkout on APFS. The following experiments are independent. The strict harness exits nonzero on any miss. Keep the JSONL output even in that case.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf BONSAI_BOOT_TRACE=1
FRESH_INSTALL=1 BOOT_RUNS=30 node tests/benchmarks/boot.mjs >build/new-install.jsonl
FRESH_INSTALL=guest BOOT_RUNS=30 node tests/benchmarks/boot.mjs >build/new-root.jsonl
BOOT_RUNS=100 node tests/benchmarks/boot.mjs >build/standalone.jsonl
FRESH_INSTALL=guest WORKER_CPUS=2 WORKER_ROUNDS=6 sh tests/benchmarks/pressure.sh build/two
FRESH_INSTALL=guest BULK_QOS=utility WORKER_CPUS=4 WORKER_ROUNDS=10 sh tests/benchmarks/pressure.sh build/fresh-load
FRESH_INSTALL=guest BULK_QOS=utility node tests/benchmarks/sustained.mjs >build/fresh-burn.jsonl
node tests/benchmarks/report.mjs build/new-install.jsonl build/new-root.jsonl build/standalone.jsonl
```

The report calculates percentiles by linear interpolation, including failed attempts with available timings. See the [verification targets](../../../README.md) for the transfer, recovery, compatibility and concurrency workloads.
