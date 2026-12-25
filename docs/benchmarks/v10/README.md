# Bonsai v10 results

**A fresh host executable still breaks the 100 ms target.** Under 128 competing workers, 174 of 200 launches of a fresh direct HVF executable, kernel and root met the shell deadline. Including staging and the caller, 160 passed. The [v9 release](../v9/README.md) recorded 192/200 by the shell clock. This release improves isolated command latency and large writes, with worse cold-launch reliability in this sample.

[Code tested](https://github.com/vivek-tiwari-vt/bonsai/commit/53f47c2bf51151c9bd424bbe2283b1fb552758abc94fa1d517d8b29c797eb969) · [Direct SDK and final checker](https://github.com/vivek-tiwari-vt/bonsai/commit/f45707cf24504fe64d1e368c3d9e9440e1bdfa6d330e66e6a95881cf0334d5fa) · [Pass and miss report](targets.txt) · [Verification and security limitations](verification.txt) · [Build hashes](SHA256SUMS)

## Apple M2 cold starts

One ARM64 vCPU, 128 MiB, Linux 6.12.123, macOS 27.2.1, 8 GiB host. Each row contains 100 launches. [Strict checks](../../../tests/boot_bench/run.rs) cover the in-guest MCP service, private BusyBox shell, guest RAM, init time and isolation. The shell is an operator terminal. Connecting an external MCP client is timed separately.

| Profile | Shell <100 ms | MCP median, ms | Shell median / p95 / max, ms | Including staging <100 ms | Including staging median / p95 / max, ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Installed QEMU](qemu.jsonl) | 100 | 36.00 | 37.21 / 41.04 / 45.91 | 100 | 40.10 / 44.07 / 48.71 |
| [Fresh QEMU under load](qloaded.jsonl) | 0 | 160.00 | 163.06 / 198.07 / 310.02 | 0 | 170.23 / 206.22 / 318.08 |
| [Installed direct HVF](installed.jsonl) | 100 | 29.86 | 30.81 / 32.53 / 35.54 | 100 | 35.24 / 37.59 / 38.79 |
| [Fresh direct HVF](fresh.jsonl) | 81 | 85.38 | 86.46 / 128.11 / 350.97 | 71 | 93.37 / 134.58 / 358.04 |
| [Fresh direct under load](loaded.jsonl) | 86 | 76.28 | 77.88 / 167.12 / 231.61 | 80 | 85.86 / 174.34 / 237.76 |
| [Repeat under load](repeat.jsonl) | 88 | 74.93 | 76.57 / 119.67 / 210.61 | 80 | 84.11 / 126.22 / 217.00 |
| [Fresh direct with utility workers](utility.jsonl) | 94 | 64.23 | 65.18 / 102.55 / 154.91 | 94 | 69.08 / 106.28 / 165.53 |
| [Installed direct HVF, fresh root under load](root.jsonl) | 100 | 31.37 | 32.76 / 45.68 / 85.13 | 99 | 40.09 / 54.50 / 140.99 |
| [Installed direct HVF, fresh kernel and root under load](images.jsonl) | 100 | 36.97 | 38.73 / 49.60 / 64.23 | 99 | 46.49 / 61.54 / 104.29 |

The [boot harness](../../../tests/benchmarks/boot.mjs) stages the signed binary, kernel and root in one native APFS copy operation. New files can share cached data. No prior execution of each new file, snapshots, warm-up exclusions or dropped misses. A new path cannot reproduce a cold physical disk, a download or a newly notarized binary. [Direct HVF](../../direct-hvf.md) runs a console guest with a RAM disk. QEMU provides the external bridge, disk and desktop options. Neither an installed executable nor an OS update counts as a fully fresh install.

The shell clock starts before VMM launch. The end-to-end clock starts before directory creation and includes process creation for the measurement tool, copy time and receipt of the shell-ready notice. Both exclude the subsequent 200 ms memory settling delay. The [load generator](../../../tests/benchmarks/sustained.mjs) keeps 128 separate cgroups busy on four vCPUs in a second 2 GiB guest. Tests verify progress for all 128 jobs. Only the utility row lowers the worker VM's host priority.

### Where time went

The normal-load pair had a 76.69 ms median and 131.47 ms p95 to shell. The slowest of this pair spent 1.64 ms in process creation, 199.60 ms cumulatively to the first VMM marker, 205.99 ms to VMM setup and 231.61 ms to shell. Nine of the 26 misses were already over budget at the first marker. For fully fresh QEMU this happened 40 times. Its separate first run during verification took 221.91 ms. Installed QEMU still exceeds the 30 ms median objective.

The first marker includes host scheduling, executable checks, runtime loading and delivery to the reader. [Apple describes dynamic loading at launch](https://developer.apple.com/documentation/xcode/reducing-your-app-s-launch-time) and [Gatekeeper checks on downloaded software](https://support.apple.com/en-us/102445). The markers cannot establish which host service caused a delay. Direct HVF already links only Apple libraries dynamically. No Developer ID identity was available to compare a notarized release. System security policy was unchanged.

* Four alternating 20-launch trials on the previous build compared [APFS](clone1.jsonl) [clones](clone2.jsonl) and [ordinary](regular1.jsonl) [copies](regular2.jsonl). Clones met the shell target 35/40 with 7.20 ms median staging. Copies passed 39/40 with 23.56 ms staging. The new single copy invocation took 3.78 ms median in the 200 loaded trials.
* A hardened QEMU experiment using static GLib increased the stripped executable from 4,739,360 to 5,232,496 bytes. [Fully fresh](static.jsonl) passed 0/10 and [fixed path](staticI.jsonl) passed 9/10, including that file's first use. The release keeps dynamic GLib.
* An additional loaded comparison used [an ordinary VMM copy and cloned images](plain-pressure.jsonl) then [clones for all three files](sustained.jsonl). Ordinary VMM copies passed 94/100 to shell and 88/100 including staging. Clones passed 87/100 and 75/100. In the slowest clone trial the first VMM marker arrived at 519.32 ms and the shell at 555.24 ms. Use `VMM_COPY=1 FRESH_INSTALL=1` for the first variant. Its [five-launch wiring check](copycheck.jsonl) passed 4/5. Both strategies still missed. Across all three normal-load clone series 261/300 passed to shell, 235/300 including staging.
* One image-update series stopped during load setup, before any boot attempt. The harness now waits up to five seconds for worker readiness, rejects stopped workers and verifies matching cgroup identities after the run. The completed series includes the first boot. Its one end-to-end miss spent 50.20 ms in staging and 45.43 ms to shell.

## Firecracker on hardware-backed nested Linux KVM

[Five hosted allocations](rejected-hosts.txt) reported vulnerable states and stopped before building. The authorized external development VM lacked `/dev/kvm` and hardware virtualization flags and also reported vulnerable CPU states. It was returned to its original suspended state. The Mac and its Linux VM provided no native KVM device. There is **no dedicated bare-metal result**. Use [the dedicated procedure](../../kvm.md#dedicated-machine) with verified tenancy. Virtualization detection and sysfs cannot prove security of the physical host.

Each accepted runner used a real KVM device inside a network-disabled, capability-dropped test container. The separate guest verification checks x86 RETBleed status. The later suite also checks the other guest CPU reports. Each of the three series per build consists of 100 new VMs and 20 snapshot restores. The Firecracker cold timer includes staging. Under pressure, the launcher receives one logical CPU and 128 competing processes run on the others. Every worker must make CPU progress.

| Build | Installed median, ms | Fresh median, ms | Fresh under pressure median / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [v9, Xeon 6975P-C](../v9/kvm-51823260869/verification.txt) | 121.62 | 131.12 | 161.99 / 168.05 / 201.65 |
| [22874dc, Xeon 6975P-C](kvm-51826796926/verification.txt) | 115.13 | 121.69 | 145.16 / 151.58 / 172.04 |
| [53f47c2, Xeon 6975P-C](kvm-51828217971/verification.txt) | 121.16 | 129.33 | 157.43 / 162.83 / 191.02 |

The [first v10 run](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51826796926) used the kernel with speed flags on three startup objects and the earlier recorder. Stripping unused link symbols cut the [deployed ELF](kvm-51826796926/runner.txt) from 21,291,912 to 17,723,872 bytes (16.8%). The build checked the entry point and load and note headers. The first v10 pressure median was 10.4% lower than the v9 run on the same CPU model. Different allocations, kernel and userspace preclude isolating any single cause. The v9 result on a different CPU with explicit host vulnerabilities is excluded from the comparison. No mitigation was disabled.

The [final run](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51828217971) checked the [runner](kvm-51828217971/host.json), [container](kvm-51828217971/container.json) and [17 guest reports](kvm-51828217971/verification.txt). All passed. The same CPU model had a pressure median 2.8% lower than v9. Both v10 workflows failed their deadlines. All 600 new VMs reached a command, zero met 100 ms, all 120 restores returned the expected state and both clone and rewind checks passed.

The final loaded median elapsed times were 24.58 ms to start acknowledgement, 139.73 ms to the first guest init marker, 157.43 ms to shell and 165.97 ms through a command. The [raw pressure data](kvm-51828217971/pressure.jsonl) shows the bottleneck before guest userspace. A restored command took 59.80 ms median and is excluded from cold boots. The kernel logged missing PCI configuration space with PCI off. Firecracker uses ACPI-discovered MMIO devices. Diagnostic log timestamps can reset during initialization and do not measure individual driver costs.

## Files, commands and scheduling

The base remains 1,773,568 bytes (1.69 MiB). The QEMU kernel adds 9,179,144 bytes and the fixed HVF kernel adds 8,345,608 bytes. The optional developer toolchain, model, desktop and VMM are separate.

The [32 KiB workload](../../../tests/external_mcp/context.mjs) uses 32 files of 1 KiB per request, 256 write and read pairs, including worker startup. The [large workload](../../../tests/external_mcp/transfer.mjs) uses four 30 KiB files, two bounded writes and one read, for 100 rounds. Reads verify content. New files use unnamed temporary files where supported, file sync and atomic publication. Replacements still preserve modes and old readers. Each event is still audited. The recorder reuses its serialization buffer. The bundled QEMU checks up to 16 KiB of guest capacity per receive.

| Median MiB/s | Small write | Small read | Large write | Large read |
| --- | ---: | ---: | ---: | ---: |
| v9 reusable | 40.88 | 54.94 | 128.93 | 176.34 |
| v10 [ordinary](live.jsonl) | 21.32 | 26.99 | — | — |
| v10 [reusable](reuse.jsonl), [large](transfer.jsonl) | 42.61 | 54.01 | 148.68 | 169.25 |
| v10 [direct SDK](direct-reuse.jsonl), [large](direct-transfer.jsonl) | 50.87 | 64.93 | 167.13 | 249.65 |

The [direct SDK](../../../crates/mcp-sysbus/README.md#direct-node-sdk-transport) removes the host forwarding process for disposable guests. It saves 0.082 ms on the median [isolated command](direct-warm.jsonl), reaching 0.670 ms. A [four-guest run](direct-pipeline.jsonl) reached 124.45 MiB/s write and 242.33 read with eight requests in flight per guest. The single-session small-file objective remains open.

[One guest](pipeline1.jsonl) and [four guests](pipeline4.jsonl) also ran independent transfers in bounded windows. Four guests with eight requests in flight each reached 113.80 MiB/s write and 164.49 read over 8 MiB. This is aggregate throughput. One guest with the same window reached 48.58 write and 35.97 read. Keep sequential requests for dependent edits.

The [index](indexed.jsonl) built in 117.87 ms on 8 MiB. The 30-query medians were 0.272 ms for a filename, 0.239 ms for literal search and 0.301 ms for an update. The [live scan](live.jsonl) took 49.78 ms median for a literal. An index is useful for repeated queries where the watch covers every change.

The single-threaded supervisor now creates the PID namespace for its direct child and avoids a relay fork. [100 isolated calls per command](warm.jsonl) through the SDK took 0.752 ms median for `true` (v9 0.843), 10.10 ms for Python and 21.85 ms for Node. The 0.5 ms target is still open. A [fresh developer VM](latency.jsonl) needed 82.93 ms median to connect and 123.91 ms to finish the first Python command.

The scheduler collects CPU use outside the registry lock and rechecks job identity. [All 100 requests](scheduler.jsonl) changed 128 quotas. Guest execution peaked at 3.46 ms. End-to-end burst latency reached 13.70 ms on a call that spent 0.426 ms inside the guest rebalance. The remainder includes queueing, host and guest scheduling, the SDK and transport.

| 128 jobs | Guest median / p95, ms | SDK median / p95 / max, ms | Below 5 ms |
| --- | ---: | ---: | ---: |
| Burst | 0.385 / 1.204 | 2.29 / 4.83 / 13.70 | 48/50 |
| Paced at 100 ms | 0.521 / 2.286 | 1.20 / 3.71 / 4.17 | 50/50 |

Two direct SDK repeats changed all 128 quotas per call. [Run one](direct-scheduler.jsonl) and [run two](direct-repeat.jsonl) each finished 97/100 calls below 5 ms. The worst round trip took 8.90 ms. A faster median does not establish a tail guarantee.

## Capacity and local inference

All [72 application batches](stress.jsonl) passed across 8, 16, 32, 64, 96 and 128 workers, three repetitions per level. The [three 512-job tests](capacity.jsonl) used shell workloads with a larger recorder ring. The 129th or 513th job was refused at each configured limit. No event drops were reported. The default limit remains eight. Four vCPUs, 2 GiB guest.

| Jobs | Median ready, ms | Median ready bytes | Median completion or stop, ms |
| --- | ---: | ---: | ---: |
| 128 shell | 132.70 | 130,142,208 | 329.36 |
| 128 Python | 773.22 | 755,953,664 | 1,210.62 |
| 128 Node | 1,481.47 | 1,557,557,248 | 1,963.00 |
| 128 offline Codex RPC | 1,379.25 | 976,506,880 | 1,638.86 |
| 512 shell | 905.00 | 557,289,472 | 2,114.06 |

Codex app servers answered local RPC only. The separate [offline inference test](inference.jsonl) used an already loaded Qwen2.5-Coder 0.5B on Metal, four groups of 32 requests on two slots, 87.87–89.26 aggregate tokens/s. The guest released spare CPU while waiting and regained it on completion.

## Base image comparison

[30 rotating trials per guest](latency.jsonl) used the same QEMU, kernel and one-vCPU 128 MiB machine. The BusyBox and Alpine fixtures do basic mounts and execute `true` directly. Bonsai additionally starts MCP and tracing and isolates the command. Both simpler guests started faster. This comparison supports no general speed ranking.

| Root | Bytes | Ready median / p95, ms | First command median / p95, ms |
| --- | ---: | ---: | ---: |
| Static BusyBox | 770,048 | 30.03 / 34.19 | 32.26 / 36.89 |
| Alpine 3.25.1 | 4,743,168 | 31.00 / 37.53 | 33.48 / 39.83 |
| Bonsai | 1,773,568 | 35.06 / 39.26 | 40.97 / 44.87 |

[150 rotating codec trials](compression.jsonl) used the same files. LZ4 HC saves 38.0% versus the uncompressed root and starts 10.55 ms faster at the median than gzip. Gzip saves a further 249,856 bytes.

| SquashFS | Bytes | Ready median / p95, ms |
| --- | ---: | ---: |
| Uncompressed | 2,859,008 | 34.23 / 41.73 |
| Gzip | 1,523,712 | 45.55 / 54.32 |
| LZ4 | 2,088,960 | 35.19 / 37.44 |
| LZ4 HC | 1,773,568 | 35.00 / 38.67 |
| LZ4 HC, 64 KiB | 1,826,816 | 35.72 / 40.64 |

## Reproduction

See [the build instructions](../../../README.md), [full test matrix](verification.txt) and [native KVM requirements](../../kvm.md). For the primary Apple Silicon results, build the small QEMU, both kernels, the signed direct launcher, benchmark executable, headless and developer guests, high-capacity guest and offline Codex fixture. Run the ordinary suite and build the comparison fixtures first. Keep every error and sample. The following commands use a separate output directory. The checker returns nonzero on a missed deadline.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
dest=$(mktemp -d build/trials.XXXXXXXX)
run_series() {
    output=$1; shift
    "$@" >"$dest/$output.jsonl" 2>"$dest/$output.err"; rc=$?
    echo "$output status=$rc rows=$(wc -l < "$dest/$output.jsonl")"
}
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
run_series qemu env BOOT_RUNS=100 node tests/benchmarks/boot.mjs
run_series qloaded env FRESH_INSTALL=1 BONSAI_BOOT_TRACE=1 BOOT_RUNS=100 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
export BONSAI_HVF="$PWD/build/direct-hvf" BOOT_RUNS=100 BONSAI_BOOT_TRACE=1
run_series installed node tests/benchmarks/boot.mjs
run_series fresh env FRESH_INSTALL=1 node tests/benchmarks/boot.mjs
run_series loaded env FRESH_INSTALL=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series repeat env FRESH_INSTALL=1 WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series utility env FRESH_INSTALL=1 WORKER_CPUS=4 BULK_QOS=utility node tests/benchmarks/sustained.mjs
run_series root env FRESH_INSTALL=guest WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
run_series images env FRESH_INSTALL=images WORKER_CPUS=4 node tests/benchmarks/sustained.mjs
node tests/boot_bench/hvf.mjs >$dest/hvf.log 2>&1; echo hvf=$?
unset BONSAI_HVF BONSAI_BOOT_TRACE BOOT_RUNS
export DIRECT_SDK=1
run_series direct-reuse env REUSE_TRANSFER=1 CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs
run_series direct-transfer node tests/external_mcp/transfer.mjs
run_series direct-warm env GROUPS_TO_RUN=warm SAMPLES=100 node tests/external_mcp/latency.mjs
run_series direct-scheduler node tests/external_mcp/scheduler.mjs
run_series direct-repeat node tests/external_mcp/scheduler.mjs
run_series direct-pipeline env GUESTS=4 node tests/external_mcp/pipeline.mjs
unset DIRECT_SDK
node tests/benchmarks/targets.mjs "$dest"
```

Use `make benchmark-compression` separately. The [time distributions](../../../tests/benchmarks/report.mjs) include misses and use interpolated percentiles. Scheduler summaries use nearest rank. Verify the published inputs with
`node tests/benchmarks/targets.mjs docs/benchmarks/v10 docs/benchmarks/v10/kvm-51828217971`.
