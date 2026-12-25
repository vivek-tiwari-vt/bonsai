# Bonsai v12 benchmarks

**The 100 ms target remains open.** With 128 workers in another VM, fresh installations on the M2 reached the shell in time on 182/200 attempts. Including setup and notification, 180/200 passed, up from [168/200 in v11](../v11/README.md). Total median, p95 and maximum were 80.00, 134.26 and 246.19 ms. Keeping the launcher installed and replacing both images passed 299/300. Neither result establishes a guaranteed deadline.

All 7,008 workload instances completed their checks, including isolated jobs, offline Codex RPC and capacity tests. The base image is still 1.71 MiB. A 512-job shell batch became ready in 517 ms at the median. Command latency, scheduling tails and small-file transfers still miss targets.

[Guest source](https://github.com/vivek-tiwari-vt/bonsai/commit/ffd4f8a1c7ae95e25bc3274039b0a6831c946b4fa943c37bf9f45f766e0d35a5) · [ARM launcher](https://github.com/vivek-tiwari-vt/bonsai/commit/2ba4d1b2b8849a2d507a9d4f568113d3337a66a13c6f901d8563c42d6731f11e) · [Release checks](targets.txt) · [Verification](verification.txt) · [Image hashes](SHA256SUMS)

## Cold launches on Apple Silicon

Apple M2 with 8 GiB, macOS 27.2.1, ARM64 Linux 6.12.123, one vCPU and 128 MiB per launch. Each table row represents 100 separate VMs. A second four-vCPU guest runs 128 busy workers during every loaded series. The controller checks distinct cgroups and measurable CPU progress from every worker. Utility and background lower only the competing VM's host scheduling priority.

* **Shell** runs from process launch through MCP readiness and the private operator console. **Total** includes starting the benchmark binary, staging files and receiving the readiness notification. Both exclude the subsequent RAM check. Direct HVF supports a private console and in-guest MCP. External clients and desktops use QEMU.
* The fresh profile creates new paths and inodes for the signed VMM, kernel and SquashFS before every launch. APFS clones can share blocks and cached pages. Ordinary copy writes out the executable separately and clones both images. No guest RAM is reused. Downloads, signing, host power cycles and cache eviction are outside this test.
* The [first execution after rebuilding](first.jsonl) took **138.21 ms** to shell and **534.71 ms** total with the new test binary. Four of five in that separate series met the shell deadline and three met the full deadline. Subsequent launches of the same signed bytes do not replicate that first exposure.
* The [direct loader](../../direct-hvf.md) now prepares the kernel, root and device tree while the main thread sets up the VM and interrupt controller. RAM is mapped only after validation. The serial ARM kernel fell from 8,345,608 to 8,128,520 bytes. The launcher is 53,216 bytes. The three files together take 9,971,688 bytes. The host test binary shrank from 952,904 to 545,888 bytes and uses a bounded console queue.

| Profile | Shell passes | Shell median / p95 / max, ms | Total passes | Total median / p95 / max, ms |
| --- | ---: | ---: | ---: | ---: |
| [Installed QEMU](qemu.jsonl) | 99 | 37.31 / 42.10 / 169.43 | 99 | 40.38 / 45.66 / 172.76 |
| [Fresh QEMU, loaded](qloaded.jsonl) | 0 | 170.03 / 296.55 / 610.00 | 0 | 175.28 / 300.11 / 615.33 |
| [Installed direct](installed.jsonl) | 99 | 30.84 / 34.21 / 108.90 | 99 | 35.42 / 41.16 / 111.71 |
| [Fresh direct](fresh.jsonl) | 90 | 82.19 / 117.01 / 255.42 | 88 | 87.11 / 121.17 / 259.14 |
| [Fresh direct, loaded A1](loaded.jsonl) | 95 | 72.95 / 94.31 / 240.88 | 95 | 78.17 / 100.25 / 246.19 |
| [Fresh direct, loaded A2](repeat.jsonl) | 87 | 77.15 / 130.57 / 233.50 | 85 | 81.74 / 139.72 / 238.84 |
| [Ordinary executable copy, loaded B1](ordinary.jsonl) | 100 | 72.51 / 90.20 / 97.74 | 99 | 78.93 / 95.70 / 101.67 |
| [Ordinary executable copy, loaded B2](ordinary2.jsonl) | 92 | 76.15 / 203.27 / 280.06 | 86 | 81.87 / 213.05 / 286.34 |
| [Fresh direct, utility load](utility.jsonl) | 91 | 64.14 / 155.95 / 271.25 | 91 | 66.94 / 158.53 / 273.80 |
| [Fresh direct, background load 1](background.jsonl) | 87 | 81.25 / 152.33 / 236.60 | 85 | 85.77 / 157.49 / 240.50 |
| [Fresh direct, background load 2](background2.jsonl) | 89 | 83.29 / 120.11 / 491.24 | 82 | 88.21 / 125.66 / 496.44 |
| [Ordinary copy, background load 1](ordinary-background.jsonl) | 90 | 82.74 / 109.73 / 270.03 | 86 | 88.66 / 115.93 / 275.76 |
| [Ordinary copy, background load 2](ordinary-background2.jsonl) | 92 | 82.19 / 108.26 / 670.58 | 90 | 88.14 / 112.20 / 674.97 |
| [Installed direct, new root under load](root.jsonl) | 100 | 35.01 / 44.27 / 63.78 | 100 | 39.85 / 49.41 / 76.74 |
| [Installed direct, both images new under load](images.jsonl) | 100 | 45.91 / 71.38 / 90.60 | 100 | 50.98 / 77.49 / 98.11 |
| [Both images new, repeat 2](images2.jsonl) | 100 | 37.89 / 42.97 / 51.77 | 100 | 42.53 / 48.06 / 58.18 |
| [Both images new, repeat 3](images3.jsonl) | 99 | 38.10 / 43.62 / 206.67 | 99 | 42.76 / 49.45 / 212.06 |

### What changed under load

The default comparison alternated clone, ordinary copy, ordinary copy and clone. The two loaded clone runs improved from [v11](../v11/README.md)'s 176 to 182 shell passes and from 168 to 180 full passes out of 200. Shell and total medians fell from 81.22/86.56 ms to 75.14/80.00 ms. Median staging took 0.835 ms. Seven attempts took at least 100 ms just to enter the VMM's `main`. The [slowest](loaded.jsonl) took 205.04 ms to enter, 6.26 ms of process CPU at entry and 246.19 ms total. Those timestamps cannot identify the specific host service responsible.

Ordinary copies needed 1.64 ms median staging. They passed 192/200 shell and 185/200 total with a median full time of 80.42 ms. In the first run all 100 shells were on time, with one total miss at 101.67 ms. The repeat passed only 86/100 total. The [standalone runner](../../../tests/benchmarks/boot.mjs) and [report](../../../tests/benchmarks/report.mjs) now exit nonzero on either deadline. Earlier [status codes](status.txt) up through the first image-update series reflect the original shell gate. The [release check](targets.txt) recomputes both clocks for every series.

The two background-priority clone runs passed 167/200 full deadlines. The worst took 496.44 ms, including 439.32 ms before VMM entry. Conventional copies at background priority reached 176/200 full deadlines and peaked at 674.97 ms. Lowering worker priority alone did not make installs reliable.

Keeping the launcher installed and replacing both images passed **299/300** total. The combined median was 44.51 ms, with p95 of 58.35 ms. [Attempt 23 in the third series](images3.jsonl) reached the VMM at 6.65 ms, VM initialization at 34.71 ms, guest setup at 196.99 ms and full readiness at 212.06 ms. This miss came after process entry. Further profiling needs to cover both host startup and guest scheduling.

## Firecracker on GitHub Actions

The first [standard public Ubuntu job](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51836352079) used Firecracker 1.18.0 on an [Intel Xeon 6975P-C](kvm-51836352079/runner.txt) with nested hardware-backed x86_64 KVM. Three earlier allocations [failed CPU checks](preflight.txt) before build or guest launch. The [host](kvm-51836352079/host.json), [container](kvm-51836352079/container.json) and [diagnostic guest](kvm-51836352079/verification.txt) passed their reported CPU checks. They cannot attest the physical host's configuration. Dedicated bare-metal KVM remains untested.

Each row includes 100 new VMs and 20 separate restores. The cold timer includes staging a private root and, for fresh runs, copying the VMM and kernel. The shell follows the MCP marker. A later command checks UID 1000 and guest state. The restore timer includes a new VMM, state recovery and an isolated command. Restores are excluded from cold results.

| [Run 1](kvm-51836352079/verification.txt) | Shell median / p95 / max, ms | Cold command median, ms | Restored command median, ms |
| --- | ---: | ---: | ---: |
| [Installed](kvm-51836352079/boots.jsonl) | 120.32 / 123.26 / 133.00 | 127.70 | 50.17 |
| [Fresh files](kvm-51836352079/fresh.jsonl) | 128.93 / 131.01 / 132.93 | 136.38 | 50.08 |
| [Fresh under pressure](kvm-51836352079/pressure.jsonl) | 158.03 / 163.06 / 194.38 | 166.52 | 59.35 |
| [Fresh RAM root under pressure](kvm-51836352079/ram-pressure.jsonl) | 173.43 / 179.46 / 205.77 | 180.60 | 57.25 |

All 400 cold commands, 80 restores, clone isolation and timeline checks succeeded. Zero cold launches met 100 ms. The pressure median was 7.3% above [v11's last run](../v11/kvm-51831842966/pressure.jsonl), which took 147.33 ms. Different runner allocations prevent isolating a code effect. Under disk pressure the startup acknowledgment arrived at 24.64 ms median and the guest init marker at 140.12 ms. The separate profile recorded 338 init calls. The stripped kernel fell by 45,056 bytes to 17,678,816 bytes.

The [RAM root experiment](../../kvm.md#ram-root-experiment) loads the same read-only SquashFS via the initial RAM disk. Each RAM guest verified its mount, PID namespace, UID and process limit after the timed command. It took 9.7% longer to reach the shell under pressure on this runner. VirtIO disk remains the default for boot, clone and rewind.

### Reserving a complete core

The [second allocation](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51837605632) ran the [CPU placement change](https://github.com/vivek-tiwari-vt/bonsai/commit/01a1b3d60d4a749b863ba73cb0c3a8cf8806febb7fca3a9224b227fb16417d18) on the [same CPU model](kvm-51837605632/runner.txt). Both jobs recorded identical kernel, guest filesystem, controller and Firecracker hashes. All 500 cold commands, 100 restores, reported CPU checks, isolation and rewind passed. All cold starts exceeded 100 ms. Both workflows exited with errors for missed deadlines. See [the second release check](targets-core.txt).

| [Run 2](kvm-51837605632/verification.txt) | Shell median / p95 / max, ms | Cold command median, ms | Restored command median, ms |
| --- | ---: | ---: | ---: |
| [Installed](kvm-51837605632/boots.jsonl) | 118.63 / 121.30 / 131.43 | 125.90 | 48.47 |
| [Fresh files](kvm-51837605632/fresh.jsonl) | 126.67 / 129.42 / 130.27 | 134.01 | 49.10 |
| [Fresh under pressure](kvm-51837605632/pressure.jsonl) | 155.22 / 160.83 / 189.92 | 163.51 | 55.66 |
| [Fresh RAM root under pressure](kvm-51837605632/ram-pressure.jsonl) | 171.00 / 174.24 / 218.47 | 178.06 | 55.77 |
| [Fresh, core reserved under pressure](kvm-51837605632/core-pressure.jsonl) | **123.78 / 126.49 / 132.31** | 130.54 | 45.81 |

[Reserving the foreground core](../../kvm.md#reserving-a-core-for-launches) lowered the loaded median by 20.3% on this runner. The VM stayed pinned to CPU 0. Excluding sibling CPU 2 left CPUs 1 and 3 for the same 128 busy loops. Each loop got at least 250 ms of CPU time. This trades aggregate worker capacity for lower launch latency. It was a separate series on one allocation. The underlying host may have different topology. Even with that reservation the first init marker arrived at 109.99 ms median, after the 100 ms deadline.

## Commands, transfers and job limits

The [direct SDK](../../../crates/mcp-sysbus/README.md#direct-node-sdk-transport) connects a disposable headless guest over a private descriptor. Keep the standard bridge for persistent disks, audit files and other privileged host features. The table gives elapsed time or effective payload throughput at the median, including the SDK.

| Operation | [v11 standard](../v11/README.md) | v12 standard | v11 direct | v12 direct |
| --- | ---: | ---: | ---: | ---: |
| Isolated `true`, ms | 0.696 | [0.716](warm.jsonl) | 0.691 | [0.702](direct-warm.jsonl) |
| 32 × 1 KiB write, MiB/s | 48.40 | [46.58](reuse.jsonl) | 43.03 | [46.49](direct-reuse.jsonl) |
| 32 × 1 KiB read, MiB/s | 56.96 | 59.63 | 64.72 | 72.18 |
| 120 KiB write, MiB/s | 158.15 | [170.93](transfer.jsonl) | 177.76 | [190.65](direct-transfer.jsonl) |
| 120 KiB read, MiB/s | 170.66 | 183.37 | 263.27 | 287.08 |

Each developer command ran 100 times. Direct Python and Node took 10.18 and 21.84 ms. Each small-file series has 256 write/read pairs using a guarded worker. The [ordinary one-shot worker](live.jsonl) managed 21.45/26.88 MiB/s. The 100 larger transfers per transport use four 30 KiB files, two writes and one read. The 0.5 ms command target and 100 MiB/s small-file target are still open.

With eight independent requests in flight per guest, [four direct guests](direct-pipeline.jsonl) wrote and read 8 MiB at 124.35/235.58 MiB/s aggregate. [Four ordinary guests](pipeline4.jsonl) reached 108.45/117.98 MiB/s and [one ordinary guest](pipeline1.jsonl) reached 47.25/70.21 MiB/s. Avoid parallel writes to dependent paths. [Indexing](indexed.jsonl) 8,192 files of 1 KiB took 127.95 ms. Median filename and literal searches took 0.271 ms and 0.250 ms. The index requires reliable change notification.

The [standard](scheduler.jsonl) and [two](direct-scheduler.jsonl) [direct](direct-repeat.jsonl) tests issued 300 pool updates of 128 jobs each. Every request changed all quotas. The guest applied them in at most 1.222 ms. Standard calls reached the 5 ms round-trip target 96/100 times and direct calls 198/200 times. The direct maximum fell from 84.47 ms to 6.07 ms. The standard maximum was 12.10 ms. Reservation and borrowing checks passed.

### Workload capacity

All [72 workload batches](stress.jsonl), [three large batches](capacity.jsonl) and [12 shutdown batches](stop.jsonl) passed with zero reported recorder drops. The total was 7,008 job instances over 87 batches. Each used a four-vCPU VM with 2 GiB RAM. The 128- and 512-job batches rejected one more job. The default limit stays at eight.

| Jobs | All ready, ms | Guest use at ready, MiB | Complete or stopped, ms |
| --- | ---: | ---: | ---: |
| 128 shell | 147.79 | 123.64 | 420.93 |
| 128 Python | 840.15 | 721.67 | 1,287.83 |
| 128 Node | 1,462.07 | 1,487.80 | 1,950.22 |
| 128 offline Codex | 1,311.29 | 929.45 | 1,461.54 |
| 512 shell | 516.51 | 530.09 | 1,896.56 |

Each row shows medians of three independent runs. Codex readiness covers local initialization and listing threads. The extra shutdown batches ran six times at 96 workers and six at 128. No cloud model calls are involved. The 512-job readiness median was 46% below the previous 961.24 ms. The comparison spans separate runs and does not isolate the effect of any individual code change.

The [offline model test](inference.jsonl) used a local Qwen2.5-Coder 0.5B model with two slots. Four groups of 32 requests completed at a median aggregate 87.96 tokens/s. Each group refused an allocation over the GPU budget. A guest reduced to 20 millicores during its wait regained its previous allocation. The budget is process-local.

### Same-host comparison with v11

The [paired test](../../../tests/external_mcp/paired.mjs) alternated image order over [four](paired.jsonl) [blocks](reverse.jsonl) [of four](paired2.jsonl) [VMs](reverse2.jsonl) using one QEMU build, kernel and direct SDK. Each version ran 2,048 isolated commands and 2,048 verified write/read pairs in eight VMs. This comparison uses the base images. The developer-image measurements above use separate runs.

| Median | v11 | v12 | Change |
| --- | ---: | ---: | ---: |
| Isolated `true` | 0.630 ms | 0.640 ms | 1.6% slower |
| Small write | 51.69 MiB/s | 50.72 MiB/s | 1.9% slower |
| Small read | 68.37 MiB/s | 71.54 MiB/s | 4.6% faster |

The new worker reuses a bounded frame buffer and reduces path parsing. Open checks, per-file synchronization and atomic rename remain in place. The comparison does not establish a write speedup. The scheduler now checks conservative reservations before reading all live memory counters and reuses the job's quota descriptor where possible.

## Small systems on this Mac

[Thirty trials per root](latency.jsonl) share one vCPU, 128 MiB, the same kernel and QEMU. The [controls](../../../tests/benchmarks/baselines.sh) mount proc, sysfs and tmpfs and run a command. Bonsai also starts MCP and the recorder and runs the command as an isolated job. Both simpler fixtures reached readiness sooner. The root excludes the kernel and optional tools.

| Root | Bytes | Median ready, ms | Median through command, ms | Median guest use, MiB |
| --- | ---: | ---: | ---: | ---: |
| BusyBox | 770,048 | 30.92 | 33.26 | 10.18 |
| Alpine | 4,743,168 | 31.45 | 34.19 | 10.54 |
| Bonsai | 1,789,952 | 35.82 | 41.52 | 12.54 |

The Bonsai root stayed the same size as v11. It is 62.3% smaller than this Alpine fixture and 2.32 times the BusyBox size.

The [compression test](compression.jsonl) rotated five copies of the same filesystem for 30 launches per format. LZ4 HC saved 38.8% versus raw and 15.1% versus ordinary LZ4. Gzip saved another 253,952 bytes but added 10.68 ms to median readiness.

| SquashFS | Bytes | Median ready, ms |
| --- | ---: | ---: |
| Uncompressed | 2,924,544 | 34.49 |
| LZ4 | 2,109,440 | 35.93 |
| LZ4 HC, default | 1,789,952 | 35.67 |
| LZ4 HC, 64 KiB | 1,839,104 | 36.44 |
| gzip | 1,536,000 | 46.35 |

## Reproduction

Follow the [build instructions](../../../README.md) and [dedicated KVM requirements](../../kvm.md). Save the v11 base from a separate checkout before testing the new image. Its hash must match the [old manifest](../v11/SHA256SUMS). Build both ARM kernels, the signed launcher, small QEMU, headless and developer images and the separate Codex guest. Create the comparison fixtures with `make baselines`. Run serially on the measured host, with no other benchmark running.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
dest=$(mktemp -d build/results.XXXXXXXX)
old=build/v12/v11.squashfs
new=build/rootfs.squashfs
run_series() {
    output=$1; shift
    "$@" >"$dest/$output.jsonl" 2>"$dest/$output.err"; rc=$?
    echo "$output status=$rc rows=$(wc -l < "$dest/$output.jsonl")"
}
run_series first env BONSAI_HVF="$PWD/build/direct-hvf" BOOT_RUNS=5 BONSAI_BOOT_TRACE=1 FRESH_INSTALL=1 node tests/benchmarks/boot.mjs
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
for name in background background2 ordinary-background ordinary-background2; do
    case "$name" in ordinary-*) export VMM_COPY=1 ;; esac
    run_series "$name" env BONSAI_HVF="$PWD/build/direct-hvf" BOOT_RUNS=100 BONSAI_BOOT_TRACE=1 FRESH_INSTALL=1 WORKER_CPUS=4 BULK_QOS=background node tests/benchmarks/sustained.mjs
done
unset VMM_COPY
for name in images2 images3; do
    run_series "$name" env BONSAI_HVF="$PWD/build/direct-hvf" BOOT_RUNS=100 BONSAI_BOOT_TRACE=1 FRESH_INSTALL=images WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
done
node tests/benchmarks/targets.mjs "$dest"
```

Run `make benchmark-compression` separately. Use [report.mjs](../../../tests/benchmarks/report.mjs) on each workload independently for interpolated percentiles. Scheduler summaries use nearest ranks. To reproduce this release's deadline failures, run the following commands from the repository root.

```sh
d=docs/benchmarks/v12
node tests/benchmarks/report.mjs "$d/paired.jsonl" "$d/reverse.jsonl" "$d/paired2.jsonl" "$d/reverse2.jsonl"
node tests/benchmarks/targets.mjs "$d" "$d/kvm-51836352079"
node tests/benchmarks/targets.mjs "$d" "$d/kvm-51837605632"
```
