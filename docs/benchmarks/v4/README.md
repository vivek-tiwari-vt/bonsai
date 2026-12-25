# Bonsai ARM64 measurements

Apple M2 with 8 GiB, QEMU 11.2.0 HVF, Linux 6.12.123 headless and 6.18.71 workstation. [Previous measurements](../v3/README.md) · [Selected verification output](verification.txt) · [SHA-256 artifact hashes](SHA256SUMS)

The read-only headless root is **2,199,552 bytes** (2.10 MiB) with a static 528,704-byte init. The kernel is 9,179,144 bytes. The combined 11,378,696 bytes match v3 in size. Developer tools, desktop applications, model weights and the host workflow code are separate.

## Fresh boots

Every sample starts a fresh VMM with one vCPU, 128 MiB and a read-only disk. The clock starts before the launcher shell and stops at the MCP marker and operator prompt. No VM snapshots, host preparation script, hidden warmup rounds or per-sample retries. macOS can retain cached pages. These runs do not represent a physical host reboot or a forced cache eviction. The strict gate also checks guest isolation, PID 1 below 15 ms and guest usage at most 30 MB after 200 ms of settling. Times are milliseconds. Percentiles use linear interpolation over all measured outcomes.

The guest skips legacy pseudo-terminal allocation while keeping UNIX98 terminals. The optional [HVF build](../../../tools/build-hvf.sh) maps a raw ARM64 kernel image once before QEMU copies it into ROM. Compressed, EFI and unknown images follow QEMU's usual path. Multiple changes and the host scheduler affect the comparison.

| Series | Passes | MCP median / p95 / max | Shell median / p95 / max |
| --- | ---: | ---: | ---: |
| [Direct](direct.jsonl) | 100/100 | 43.78 / 49.24 / 56.15 | 44.92 / 50.32 / 57.18 |
| [After stress](repeat.jsonl) | 100/100 | 43.64 / 45.09 / 53.72 | 44.83 / 46.82 / 54.79 |
| [Three-second gaps](spaced.jsonl) | 10/10 | 73.47 / 77.86 / 78.04 | 74.50 / 79.02 / 79.03 |

Across the 200 back-to-back standalone launches, median shell readiness improved from 48.96 to 44.86 ms and p95 from 57.30 to 49.79 ms. Median guest usage fell from 14.85 to 13.49 MB and median QEMU RSS from 69.78 to 58.93 MB. RSS includes resident guest pages. The separate core verification boot took 56.72 ms.

### Booting while another guest works

One 2 GiB four-vCPU guest runs 128 jobs while separate strict VMs launch. For bursty work, each Python or Node.js batch starts a fresh worker VM. Both streams start together. For sustained work, 128 shell loops in separate branches and cgroups must be live and busy before launch. Each job must still be running, unfrozen and have gained CPU time after the last sample. The parent terminates the disposable guest on completion.

**525 of 525** strict launches passed with utility priority for bulk work across five series. Combined shell median / p95 / max were **45.27 / 64.47 / 86.71 ms**, and MCP reached **44.06 / 63.08 / 85.14 ms**. The earlier [v3 tests](../v3/README.md#booting-while-another-guest-works) passed 515/525 under different worker settings. These are distinct workloads.

| Other guest | Worker outcome | Passes | Shell median / p95 / max, ms |
| --- | --- | ---: | ---: |
| [Normal](normal.jsonl) | [20/20 batches](normal-workers.jsonl) | 99/100 | 58.16 / 85.53 / 111.11 |
| [Utility](utility.jsonl) | [12/12 batches](utility-workers.jsonl) | 100/100 | 47.49 / 54.34 / 65.57 |
| [Utility, longer](utility-long.jsonl) | [24/24 batches](utility-long-workers.jsonl) | 125/125 | 48.63 / 74.29 / 86.71 |
| [Utility, matched](load.jsonl) | [20/20 batches](load-workers.jsonl) | 100/100 | 45.77 / 62.12 / 80.34 |
| [Utility, sustained](burn.jsonl) | 128/128 busy | 100/100 | 41.12 / 51.65 / 68.90 |
| [Sustained repeat](burn-repeat.jsonl) | 128/128 busy | 100/100 | 41.54 / 49.88 / 64.49 |

For the timestamped 20-batch runs, 87/100 launches in each began between branch creation and batch completion, based on the host wall clock. At normal priority 35 overlapped Python and 52 Node.js. The miss occurred during Node.js. At utility priority 63 overlapped Python and 24 Node.js. The remaining launches include guest setup and teardown. Use the sustained trials to remove those gaps.

The burst tests used `taskpolicy -c utility` on the worker controller and its VM. With equal batch counts, median Python completion grew from 1.26 to 1.91 seconds and Node.js from 1.83 to 3.59 seconds. The sustained test used `BULK_QOS=utility` on just the worker VM via the MCP bridge. During both series even the least active job gained over 916 ms of guest CPU time between inspections. Use normal priority for throughput and utility priority to protect foreground latency. Neither setting reserves physical cores.

The [first freshly linked VMM series](first.jsonl) ran during a desktop build and passed 97/100. Launch 1 took 214.94 ms and launches 53 and 54 took 120.34 and 133.80 ms. The [development smoke](verification.txt) with the previous VMM took 127.14 ms during compilation. The host scheduling profile does not guarantee a deadline for a new binary, a general host build or arbitrary contention.

One early normal-priority run was interrupted by editing its running shell script. Its boot file restarted, so it cannot serve as a paired series. At least five misses were observed in the displaced stream, reaching 240.13 ms. The [remaining boot samples](heavy.jsonl) include four more misses and the [worker log](heavy-workers.jsonl) has 20 successful batches. Both are excluded from paired comparisons. The independent timestamped runs above used the completed script.

## Same-host comparisons

[Thirty rotations](latency.jsonl) used the same kernel, 128 MiB and one vCPU. BusyBox and Alpine start basic shells and run `true` directly. Bonsai also brings up MCP, workspace isolation and recording, then launches `true` as an isolated job. The memory sample follows the first command. Public microVM timings use [different endpoints and hardware](../README.md).

| Image | Root bytes | Ready median / p95, ms | First command median / p95, ms | Median guest MB |
| --- | ---: | ---: | ---: | ---: |
| Static BusyBox | 770,048 | 37.81 / 41.18 | 40.21 / 43.67 | 10.82 |
| Alpine 3.25.1 | 4,743,168 | 38.25 / 41.12 | 41.01 / 43.89 | 11.16 |
| Bonsai | 2,199,552 | 43.62 / 46.84 | 49.75 / 52.67 | 13.84 |

BusyBox was smallest and fastest to shell. Bonsai's root was 53.6% smaller than Alpine's. Its median first isolated command improved from 51.95 ms in v3 to 49.75 ms here.

The 53,264,384-byte developer image with 256 MiB took 92.95 / 100.64 ms median / p95 through the external SDK connection and 137.69 / 152.39 ms through Python `pass`. Warm launches in an existing guest took 1.16 / 2.95 ms for `true`, 12.91 / 13.03 ms for Python and 23.02 / 30.88 ms for Node.js. The slowest warm Node.js launch took 184.69 ms. The headless boot objective ends at the guest prompt.

## Compression

[Thirty rotations per setting](compression.jsonl) used identical guest files. A default repack matched the root image byte for byte.

| SquashFS | Bytes | Ready median / p95, ms | First command median, ms |
| --- | ---: | ---: | ---: |
| Uncompressed | 3,522,560 | 44.40 / 52.14 | 49.90 |
| gzip 9 | 1,880,064 | 56.00 / 60.73 | 62.44 |
| LZ4 | 2,580,480 | 44.07 / 51.08 | 50.25 |
| LZ4 HC, default | 2,199,552 | 44.56 / 51.62 | 49.80 |
| LZ4 HC, 64 KiB blocks | 2,260,992 | 45.15 / 50.53 | 50.90 |

LZ4 HC saved 37.6% over uncompressed and 14.8% over LZ4. Gzip saved another 319,488 bytes but cost 11.44 ms at median boot. Keeping LZ4 HC preserves most of the size benefit with near-uncompressed boot times.

## Search and transfer

The [8,192-file fixture](context.jsonl) checked byte round trips through the external SDK. Every file held 1 KiB. Search throughput measures bytes scanned in the guest, while transfers measure returned or written payload. Values include MCP overhead after connection.

| Operation | Samples | Median / p95, ms | Median MiB/s |
| --- | ---: | ---: | ---: |
| Single write | 32 | 0.98 / 1.21 | 1.00 |
| Single read | 32 | 0.90 / 1.30 | 1.09 |
| Write 32 files | 256 | 3.91 / 5.67 | 7.99 |
| Read 32 files | 256 | 2.66 / 5.43 | 11.75 |
| Filename lookup | 10 | 6.01 / 7.12 | |
| Literal scan across 8 MiB | 10 | 53.20 / 65.85 | 150.39 |

Batching improved transfer rates over single operations. The v3 batch tests were faster at 12.35 MiB/s write and 13.94 MiB/s read. The current pipeline still warrants profiling for small-file overhead. Search can skip hidden entries, unsupported files and inaccessible paths. A structured-only response took 1,107 bytes versus 2,196 with duplicate text.

The same fixture ran twice more in [run 2](context-2.jsonl) and [run 3](context-3.jsonl). Across all three runs, 768 batches per direction reached 8.28 MiB/s median write and 12.36 MiB/s median read. The 30 literal scans reached 152.83 MiB/s median.

## Parallel agents

All 72 primary batches passed. Each used one four-vCPU 2 GiB VM. The [shell and interpreter workloads](stress.jsonl) and [Codex CLI 0.130.0](codex.jsonl) ran three trials each at 8, 16, 32, 64, 96 and 128 concurrent jobs. The controller starts timing before branch creation. It verifies distinct cgroups, branch-specific results or local RPC responses and cleanup. All 12 attempts to add job 129 were refused. The last sample in each batch reported zero guest ring drops.

| 128 jobs | Median all ready | Median guest MB | Median completion |
| --- | ---: | ---: | ---: |
| Shell | 144 ms | 146 | 429 ms |
| Python code and checks | 707 ms | 772 | 1,190 ms |
| Node.js code and checks | 1,430 ms | 1,574 | 2,032 ms |
| Codex app servers | 1,266 ms | 986 | RPCs verified by readiness |

The configured limit is 128. Codex used the optional high-capacity recorder. Its offline app servers initialized and listed threads. These tests do not measure 128 simultaneous model generations or establish a physical host maximum.

## Workflow and isolation checks

- The [breaker stress test](breaker-stress.jsonl) exercised 20 rounds of three conditions and eight parallel looping jobs per round. The 100 ms wall budget took 115.62 ms median to report a freeze. Combined output and repeated lines took 20.45 and 25.10 ms. Detection is sampled. Operator acknowledgment rearmed the breaker and the busy task tripped again.
- [Workflow tests](../../../tests/external_mcp/workflows.mjs) prioritized the affected test, ran both tests, checked four fallback conditions, rejected stale promotion, and resumed a task in a second guest without replacing newer work. Branches and active jobs returned to zero. The 500-file rollback with SHA-256 took 4.17 ms. Recovery passed three forced restarts, corrupt-disk refusal and exclusive access.
- Firecracker 1.18.0 on emulated ARM64 KVM restored two named checkpoints in reverse order. A blocked UID 1000 job, shell variable and workspace recovered together. The [timeline](../../timeline.md) requires a volatile workspace. [Native Linux KVM measurements](../../kvm.md) remain outstanding.
- The [local model test](../../../tests/inference/cache-m2.jsonl) combined two concurrent identical calls into one Qwen2.5-Coder 0.5B generation. The following 100 exact hits took 0.14 ms median and 3.25 ms p95 over MCP. Sharing is opt-in and scoped to one trusted controller. The offline fixture exercised 32 callers, overflow, cancellation, isolation, expiry and recovery.
- The broker denied 256 replays after a single approved TLS request. The developer guest verified denial of restricted syscalls and ordinary thread creation. The deliberate audit overflow dropped 1,579 events. SkillSpector rejected the unsafe fixture. These checks cover specific controls, with no claim of complete containment or lossless telemetry.
- Removing image helpers broke GTK icons. An initial filter also blocked nonblocking socket setup. The final packaged PNG and SVG helpers allow that ioctl while denying fresh file access, network sockets and exec. GTK still warns about Bubblewrap. Other applications and the operator-controlled bridge require trust. The desktop screenshot matched [the existing preview](../../bonsai-desktop.png) byte for byte.
- Offline Codex CLI, Claude Code, Alpine OCI, the attached disk combination and the ARM64 Wine console tests passed. Wine logged missing GUI, RPC and driver support. Its workstation VM took 154.73 ms to reach the prompt. The separate software-emulated headless smoke took 2,085.79 ms.

## Reproduce

Follow the [build instructions](../../../README.md) on an Apple Silicon host. Run stages sequentially. Use fresh output names. All strict gates fail the command on any miss, so collect each result even when an earlier command fails.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
make kernel check build/bench
make verify verify-workstation verify-calibration verify-compact desktop-preview verify-firecracker-nested
make verify-skills verify-attachments verify-codex verify-claude verify-http verify-oci
make baselines benchmark-compression
BREAKER_ROUNDS=20 node tests/external_mcp/breakers.mjs >build/breaker-stress.jsonl
BOOT_RUNS=100 node tests/benchmarks/boot.mjs >build/direct.jsonl
WORKER_CPUS=4 WORKER_ROUNDS=10 BOOT_RUNS=100 sh tests/benchmarks/pressure.sh build/normal
BULK_QOS=utility WORKER_CPUS=4 WORKER_ROUNDS=10 BOOT_RUNS=100 sh tests/benchmarks/pressure.sh build/load
BULK_QOS=utility BOOT_RUNS=100 node tests/benchmarks/sustained.mjs >build/burn.jsonl
CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs >build/context.jsonl
node tests/external_mcp/latency.mjs >build/latency.jsonl
node tests/external_mcp/stress.mjs >build/stress.jsonl
WORKLOADS=codex node tests/external_mcp/stress.mjs >build/codex.jsonl
BOOT_RUNS=100 node tests/benchmarks/boot.mjs >build/repeat.jsonl
BOOT_INTERVAL_MS=3000 BOOT_RUNS=10 node tests/benchmarks/boot.mjs >build/spaced.jsonl
node tests/benchmarks/report.mjs build/direct.jsonl build/repeat.jsonl
```
