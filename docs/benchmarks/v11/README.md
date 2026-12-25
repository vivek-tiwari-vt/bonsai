# Bonsai v11 benchmarks

**Fresh installations still miss 100 ms under load.** The corrected guest met 168 of 200 end-to-end deadlines with a new launcher, kernel and root. With the launcher already installed, replacing both images met 100 of 100 deadlines in the final series, at 49.33 ms median and 88.73 ms worst. The [first pass](initial/README.md) had one miss in that update profile. The two profiles answer different deployment questions.

The complete stress matrix passed after fixing a shutdown race. In total the corrected guest ran 7,008 workload instances across 87 batches. Command latency, small-file throughput and scheduling tails still have open targets.

[Source tested](https://github.com/vivek-tiwari-vt/bonsai/commit/cc149efb740c1b7361318e41d2525d09bab6d9e00e8bdc0ef91e691714b01e8c) · [Release gates](targets.txt) · [Functional checks](verification.txt) · [Image hashes](SHA256SUMS) · [First pass and failure](initial/README.md) · [Previous release](../v10/README.md)

## What changed

* The launcher creates new files directly with Darwin [copyfile](https://github.com/apple-oss-distributions/copyfile/blob/main/copyfile.c). APFS [clones](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/man/man2/clonefile.2) preserve independent files while sharing underlying storage until modified. The serial-only ARM profile now configures a single UART and omits the unused IPv6-over-IPv4 tunnel.
* The [workspace worker](../../../crates/mcp-sysbus/src/workspace/worker.rs) sends bounded length-prefixed strings over its private socket. It validates the request frame and borrows UTF-8 slices from the receive buffer. The file loop reuses basename storage. File type checks, audit-visible opens, per-file synchronization and atomic publication remain in place. A batch has no cross-file rollback.
* [Command handling](../../../crates/mcp-sysbus/src/jobs.rs) can reuse an idle output reader thread. Jobs still get independent pipes, buffers, circuit breakers, cgroups and isolated processes. A shutdown race surfaced in the [first stress test](initial/stress.jsonl). The fix waits for the supervisor even when the cgroup disappears during termination. Access and I/O errors still propagate.
* [Firecracker](../../kvm.md) now sends each API request in a buffered write, requests copy-on-write staging where supported, enables x2APIC support and builds two more x86 tracing and symbol lookup objects with speed optimization. The controller can collect per-driver initialization times in a separate VM. The timed path keeps the existing CPU checks and mitigations.

## Cold launches on Apple Silicon

Apple M2 with 8 GiB, macOS 27.2.1, Linux 6.12.123, one ARM64 vCPU and 128 MiB per test VM. Each row below contains 100 independent launches. Pressure means 128 busy isolated workers with verified CPU progress in a separate four-vCPU VM. Utility lowers only their host scheduling priority. Every launch starts from fresh guest RAM.

The **shell** clock runs from immediately before VMM creation to the private operator console after guest MCP readiness. The **total** clock includes test process creation, staging and notification of readiness. Both exclude the subsequent RAM probe. The [strict test](../../../tests/boot_bench/run.rs) enforces guest memory, init time and functional checks. Direct HVF has a private console and an in-guest MCP service. External SDK and desktop tests use QEMU.

A fresh full installation gets new paths and inodes for the locally signed launcher, kernel and root. Host file caches can survive between attempts. Signing, downloading, OS reboot and installation of a newly notarized application are outside this experiment. The [first execution of the rebuilt tools](initial/first.jsonl) is reported separately. The two clocks measured 110.15 and 406.70 ms. The first separate QEMU verification took 150.69 ms to shell. The installed recheck took 95.71 ms.

| Profile | Shell passes | Shell median / p95 / max, ms | Total passes | Total median / p95 / max, ms |
| --- | ---: | ---: | ---: | ---: |
| [Installed QEMU](qemu.jsonl) | 100 | 37.46 / 41.30 / 45.22 | 100 | 40.33 / 44.93 / 48.71 |
| [Fresh QEMU, loaded](qloaded.jsonl) | 0 | 172.25 / 231.44 / 355.38 | 0 | 177.87 / 237.66 / 361.89 |
| [Installed direct](installed.jsonl) | 99 | 30.68 / 37.58 / 120.63 | 98 | 34.92 / 40.72 / 128.57 |
| [Fresh direct](fresh.jsonl) | 93 | 84.13 / 106.55 / 147.22 | 91 | 89.43 / 111.95 / 151.68 |
| [Fresh direct, loaded A1](loaded.jsonl) | 94 | 75.49 / 106.91 / 402.15 | 94 | 80.50 / 110.74 / 405.41 |
| [Fresh direct, loaded A2](repeat.jsonl) | 82 | 85.66 / 137.88 / 301.41 | 74 | 91.48 / 144.63 / 307.00 |
| [Ordinary executable copy, loaded B1](ordinary.jsonl) | 88 | 78.13 / 118.48 / 251.92 | 86 | 84.46 / 124.80 / 258.60 |
| [Ordinary executable copy, loaded B2](ordinary2.jsonl) | 93 | 84.65 / 108.69 / 175.09 | 82 | 91.16 / 115.15 / 181.43 |
| [Fresh direct, utility load](utility.jsonl) | 98 | 65.29 / 81.75 / 106.51 | 98 | 67.93 / 84.30 / 110.48 |
| [Installed direct, new root under load](root.jsonl) | 100 | 37.98 / 47.46 / 61.28 | 100 | 42.90 / 52.39 / 67.58 |
| [Installed direct, both images new under load](images.jsonl) | 100 | 44.57 / 53.29 / 82.91 | 100 | 49.33 / 58.44 / 88.73 |

The main loaded comparison alternated **clone, ordinary copy, ordinary copy, clone**. Native clone staging took 0.874 ms median, 77% below v10's 3.784 ms. The [v10](../v10/README.md) shell and total success counts were 174 and 160 out of 200. The final v11 pair reached 176 and 168, with 81.22 ms median shell time and 86.56 ms median total time. Both medians regressed from 76.69 and 84.75 ms. Ordinary copying used 1.752 ms median staging and produced 181 and 168 passes. Neither strategy cleared the deadline. The [initial v11 pair](initial/README.md) reached 188 and 184. Keep these separate when comparing builds.

### Where the delay occurred

The [launcher timestamps](../../direct-hvf.md) separate host entry from console delivery. For the loaded clone pair, entry into `main` took 43.00 ms median. Nine attempts crossed 100 ms before that point. The first marker reached the reader a median 0.079 ms after entry. [Attempt 64](loaded.jsonl) spent 365.57 ms reaching `main`, with 3.49 ms of process CPU recorded, then reached VM setup at 373.41 ms and the shell at 402.15 ms. Host wait time dominates this example. These clocks cannot identify the responsible service. The [installed direct outlier](installed.jsonl) reached VM setup in 7.25 ms but needed another 113.38 ms to reach the shell.

The launcher links Hypervisor and libSystem, keeps the hardened runtime, requires input validation and uses a local ad hoc signature. Instruments and a distribution signing identity were unavailable. The next useful host measurement is an [Apple launch trace](https://developer.apple.com/documentation/xcode/reducing-your-app-s-launch-time) on a distribution-signed build. An installed launcher with fresh images is an update path. It cannot substitute for the full first-launch test.

## Firecracker on Linux KVM

Two [hosted](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51830261206) [runs](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51831842966) on Xeon 6975P-C used Firecracker 1.18.0 with nested hardware-backed x86 KVM. Five other allocations were [rejected at preflight](preflight.txt) before building or running guests. Host, container and guest CPU checks passed on the measured machines. The [final run](kvm-51831842966/verification.txt) tested the shutdown fix and new profiler. Both workflows correctly exited with deadline failures.

| Shell, ms | Installed median | New files median | New files under 128 workers, median / p95 / max |
| --- | ---: | ---: | ---: |
| [v10](../v10/kvm-51828217971/verification.txt) | 121.16 | 129.33 | 157.43 / 162.83 / 191.02 |
| [v11 first](kvm-51830261206/verification.txt) | 124.39 | 132.53 | 163.55 / 168.17 / 192.70 |
| [v11 final](kvm-51831842966/pressure.jsonl) | 117.28 | 123.90 | 147.33 / 154.76 / 178.13 |

Each row contains 100 samples per condition. All 600 v11 cold VMs reached an isolated command, **zero** met the shell deadline, and all 120 restores, isolation and rewind checks passed. The loaded final median was 6.4% lower than v10. The first allocation was slower than v10. Runner variability prevents attributing the difference to a specific change.

Under pressure the final median elapsed times were 8.28 ms to stage, 19.85 ms to acknowledge startup, 129.93 ms to the first guest init marker and 155.55 ms through command completion. The median restored command took 54.20 ms. Restores are excluded from cold starts. The stripped x86 kernel remained 17,723,872 bytes.

The separate [diagnostic VM](kvm-51831842966/verification.txt) recorded 356 initialization calls. The largest reported durations were socket initialization (7 ms) and character devices (3.24 ms). These are single observations with logging overhead and early clock granularity. The ordinary source logged missing PCI configuration space with PCI disabled. VirtIO devices use ACPI-discovered MMIO. The clock changes during early startup so a 27 ms timestamp next to that log cannot be assigned to PCI.

Dedicated single-tenant KVM remains untested. There was no self-hosted runner or local KVM device. The earlier [external VM check](../v10/verification.txt) found no KVM and the VM was left suspended. On a verified host, run `make benchmark-firecracker-dedicated` as described in [the KVM guide](../../kvm.md).

## SDK operations and agent capacity

These numbers include the SDK, transport, guest execution and response. The [direct SDK](../../../crates/mcp-sysbus/README.md#direct-node-sdk-transport) works with disposable, headless guests. Persistent disks, audit files and other privileged host features continue to use the ordinary bridge.

| Median | v10 standard | v11 standard | v10 direct | v11 direct |
| --- | ---: | ---: | ---: | ---: |
| Isolated `/bin/true`, ms | 0.752 | [0.696](warm.jsonl) | 0.670 | [0.691](direct-warm.jsonl) |
| 32 × 1 KiB write, MiB/s | 42.61 | [48.40](reuse.jsonl) | 50.87 | [43.03](direct-reuse.jsonl) |
| 32 × 1 KiB read, MiB/s | 54.01 | 56.96 | 64.93 | 64.72 |
| 120 KiB write, MiB/s | 148.68 | [158.15](transfer.jsonl) | 167.13 | [177.76](direct-transfer.jsonl) |
| 120 KiB read, MiB/s | 169.25 | 170.66 | 249.65 | 263.27 |

Each warm command has 100 attempts in the developer image. Direct Python and Node took 10.02 and 21.71 ms at the median. The isolated command target is 0.5 ms. Small transfers have 256 write/read pairs per transport with a guarded, reusable worker. The [one-shot path](live.jsonl) managed 22.35/27.91 MiB/s write/read. The large test uses four 30 KiB files with two bounded writes and one combined read, 100 times per transport.

At a window of eight requests per VM, the [direct four-guest run](direct-pipeline.jsonl) transferred 8 MiB in each direction at 121.07/194.41 MiB/s aggregate. The [ordinary four-guest run](pipeline4.jsonl) reached 104.63/193.36 and the [one-guest run](pipeline1.jsonl) reached 49.87/72.50. Only independent operations can be safely pipelined. Single-client small transfers still miss 100 MiB/s.

[Indexing 8,192 files](indexed.jsonl) totaling 8 MiB took 137.48 ms. Filename, literal and incremental update medians were 0.270, 0.241 and 0.298 ms over 30 calls each. Use live scans when a writer could bypass inotify.

### Quotas and concurrency

* In [100 bridge calls](scheduler.jsonl), [100 direct calls](direct-scheduler.jsonl) and [100 repeated direct calls](direct-repeat.jsonl), each request changed all 128 quotas. Every burst request finished within 5 ms. Each group had one miss with 100 ms pauses, for 297/300 overall. The worst round trip took 84.47 ms, of which 2.261 ms was recorded applying changes in the guest. The largest guest time was 5.044 ms. Reservation checks passed on all three runs.
* [All 72 workload batches](stress.jsonl) passed. Each job used its own branch and cgroup. [Three additional batches](capacity.jsonl) each held 512 shell jobs and rejected the 513th. [Twelve targeted shutdown batches](stop.jsonl) covered six runs each of 96 and 128 offline Codex servers. No recorder drops were reported in these 87 batches. Tests used four vCPUs and 2 GiB. Eight jobs remain the default.
* Codex completed local initialize and thread-list RPCs. These are process and sandbox capacity measurements. Model generation is measured separately.

| Concurrent jobs | Median all ready, ms | Median guest use at ready, MiB | Median through completion or stop, ms |
| --- | ---: | ---: | ---: |
| 128 shell | 179.69 | 124.20 | 452.42 |
| 128 Python | 806.36 | 720.96 | 1,309.97 |
| 128 Node | 1,485.06 | 1,485.25 | 2,012.95 |
| 128 Codex | 1,278.95 | 932.29 | 1,433.36 |
| 512 shell | 961.24 | 529.14 | 2,301.71 |

The [local inference test](inference.jsonl) ran Qwen2.5-Coder 0.5B in four groups of 32 requests with two slots. The median aggregate rate was 91.16 tokens/s. Each group rejected an over-budget allocation. A guest waiting at a 20 millicore floor recovered its allocation. The budget is process-local.

### Same-host image comparison

The [comparison harness](../../../tests/external_mcp/paired.mjs) boots the old and new base images against the same kernel, QEMU and direct SDK. Four blocks alternate the order of execution, with [old first](paired.jsonl), [new first](reverse.jsonl), [old first](paired2.jsonl) and [new first](reverse2.jsonl). Each image ran in eight VMs. Each VM ran 256 isolated commands and 256 pairs of 32-file writes and verified reads. The test checks UID 1000 and records the SHA-256 of the image each time.

| Median across 2,048 observations per image | v10 | v11 | Change |
| --- | ---: | ---: | ---: |
| Isolated `true` | 0.663 ms | 0.618 ms | 6.8% less time |
| Small write | 51.54 MiB/s | 50.83 MiB/s | 1.4% slower |
| Small read | 66.90 MiB/s | 69.41 MiB/s | 3.8% faster |

The first block alone showed a 6.6% write regression. Including the other three blocks reduced it to 1.4%. The p95 write time fell from 0.871 to 0.862 ms. The data do not establish a general write speedup. The command comparison uses the base image. The main 0.5 ms deadline still uses the developer image, and both measurements miss it.

## Small systems on the same machine

[Thirty trials per root](latency.jsonl) used the same QEMU, kernel, vCPU and memory. The [control script](../../../tests/benchmarks/baselines.sh) mounts proc, sysfs and tmpfs and launches `true`. Bonsai starts the recorder and MCP service and executes the command as an isolated job. Times are medians. Root sizes exclude kernel, launcher and optional attachments.

| Root | Bytes | Ready, ms | Through command, ms | Guest use, MiB |
| --- | ---: | ---: | ---: | ---: |
| BusyBox | 770,048 | 30.67 | 33.00 | 10.18 |
| Alpine | 4,743,168 | 31.21 | 33.69 | 10.51 |
| Bonsai | 1,789,952 | 35.19 | 40.90 | 12.54 |

Bonsai is 62.3% smaller than this Alpine fixture and 2.32 times the BusyBox size. Both controls reach their simpler readiness markers sooner. The base grew 16 KiB since v10. There is no general fastest-OS conclusion from this benchmark.

The [compression run](compression.jsonl) rotated five variants for 30 boots each. LZ4 HC saved 38.8% versus raw and 15.1% versus ordinary LZ4. Gzip saved a further 253,952 bytes at a cost of 10.42 ms in median readiness compared with LZ4 HC.

| SquashFS | Bytes | Median ready, ms |
| --- | ---: | ---: |
| Uncompressed | 2,924,544 | 34.42 |
| LZ4 | 2,109,440 | 36.23 |
| LZ4 HC, default | 1,789,952 | 35.45 |
| LZ4 HC, 64 KiB | 1,843,200 | 35.60 |
| gzip | 1,536,000 | 45.87 |

## Reproduction

Follow the [build instructions](../../../README.md) and [dedicated KVM requirements](../../kvm.md). Save the v10 base from a separate checkout before testing the new image. Its hash must match the [old manifest](../v10/SHA256SUMS). Build both ARM kernels, the signed launcher, small QEMU, headless and developer images and the separate Codex guest. Create the comparison fixtures with `make baselines`. Run serially on the measured host, with no other benchmark running.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
dest=$(mktemp -d build/results.XXXXXXXX)
old=build/v11/v10.squashfs
new=build/rootfs.squashfs
run_series() {
    output=$1; shift
    "$@" >"$dest/$output.jsonl" 2>"$dest/$output.err"; rc=$?
    echo "$output status=$rc rows=$(wc -l < "$dest/$output.jsonl")"
}
run_series stop env WORKLOADS=codex LEVELS=96,128 ROUNDS=6 node tests/external_mcp/stress.mjs
run_series paired env DIRECT_SDK=1 node tests/external_mcp/paired.mjs "$old" "$new"
run_series latency node tests/external_mcp/latency.mjs
run_series warm env GROUPS_TO_RUN=warm SAMPLES=100 node tests/external_mcp/latency.mjs
run_series scheduler node tests/external_mcp/scheduler.mjs
run_series live env CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs
run_series reuse env REUSE_TRANSFER=1 CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs
run_series pipeline1 env GUESTS=1 node tests/external_mcp/pipeline.mjs
run_series pipeline4 env GUESTS=4 node tests/external_mcp/pipeline.mjs
run_series transfer node tests/external_mcp/transfer.mjs
run_series indexed env INDEX_STRESS=1 node tests/external_mcp/indexed.mjs
run_series stress env WORKLOADS=shell,python,node,codex node tests/external_mcp/stress.mjs
run_series capacity env WORKLOADS=shell LEVELS=512 node tests/external_mcp/stress.mjs
export DIRECT_SDK=1
run_series direct-reuse env REUSE_TRANSFER=1 CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs
run_series direct-transfer node tests/external_mcp/transfer.mjs
run_series direct-warm env GROUPS_TO_RUN=warm SAMPLES=100 node tests/external_mcp/latency.mjs
run_series direct-scheduler node tests/external_mcp/scheduler.mjs
run_series direct-repeat node tests/external_mcp/scheduler.mjs
run_series direct-pipeline env GUESTS=4 node tests/external_mcp/pipeline.mjs
unset DIRECT_SDK
run_series qemu env BOOT_RUNS=100 node tests/benchmarks/boot.mjs
run_series qloaded env FRESH_INSTALL=1 BONSAI_BOOT_TRACE=1 BOOT_RUNS=100 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
export BONSAI_HVF="$PWD/build/direct-hvf" BOOT_RUNS=100 BONSAI_BOOT_TRACE=1
run_series installed node tests/benchmarks/boot.mjs
run_series fresh env FRESH_INSTALL=1 node tests/benchmarks/boot.mjs
run_series loaded env FRESH_INSTALL=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series ordinary env FRESH_INSTALL=1 VMM_COPY=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series ordinary2 env FRESH_INSTALL=1 VMM_COPY=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series repeat env FRESH_INSTALL=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series utility env FRESH_INSTALL=1 WORKER_CPUS=4 BULK_QOS=utility node tests/benchmarks/sustained.mjs
run_series root env FRESH_INSTALL=guest WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series images env FRESH_INSTALL=images WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
node tests/boot_bench/hvf.mjs >$dest/hvf.log 2>&1; echo hvf=$?
unset BONSAI_HVF BONSAI_BOOT_TRACE BOOT_RUNS
run_series reverse env DIRECT_SDK=1 node tests/external_mcp/paired.mjs "$new" "$old"
run_series paired2 env DIRECT_SDK=1 node tests/external_mcp/paired.mjs "$old" "$new"
run_series reverse2 env DIRECT_SDK=1 node tests/external_mcp/paired.mjs "$new" "$old"
node tests/benchmarks/targets.mjs "$dest"
```

Run `make benchmark-compression` separately. Use [report.mjs](../../../tests/benchmarks/report.mjs) on each workload independently for interpolated percentiles. Scheduler summaries use nearest ranks. To reproduce this release's deadline failures, run the following commands from the repository root.

```sh
d=docs/benchmarks/v11
node tests/benchmarks/report.mjs "$d/paired.jsonl" "$d/reverse.jsonl" "$d/paired2.jsonl" "$d/reverse2.jsonl"
node tests/benchmarks/targets.mjs "$d" "$d/kvm-51831842966"
```
