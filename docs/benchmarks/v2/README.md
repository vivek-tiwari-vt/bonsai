# Bonsai ARM64 benchmark results

Historical measurements. See [the latest results](../v3/README.md).

**The optimized launcher passed 310 of 312 strict fresh boots.** Two 100-boot runs after installation and a ten-boot run with idle gaps all stayed below 100 ms. The first execution of the new QEMU binary and an independent verification launch missed the deadline. One other slow boot occurred in the separate, interleaved comparison. A universal sub-100 ms claim would be inaccurate.

The static root disk is 2,170,880 bytes. Adding the 8,587,272-byte kernel brings the boot artifacts to 10,758,152 bytes. The static init is 528,704 bytes and is already part of the root disk. Median guest usage in the two installed runs was 14.40 MB. Median QEMU RSS was 68.14 MB and includes resident guest pages. Do not add the two measurements.

## Direct cold boots

| Strict series | Passed | MCP p50 / p95 / max, ms | Prompt p50 / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [Previous release, direct](../boots.jsonl) | 99/100 | 50.47 / 57.34 / 101.17 | 54.88 / 62.01 / 106.52 |
| [Updated kernel, earlier launcher](direct.jsonl) | 99/100 | 49.62 / 57.21 / 107.54 | 50.69 / 58.24 / 110.47 |
| [Optimized, starting at first-ever execution](small.jsonl) | 99/100 | 47.47 / 52.42 / 346.85 | 48.76 / 53.70 / 348.95 |
| [Optimized, installed](installed.jsonl) | 100/100 | 47.99 / 51.47 / 56.57 | 49.14 / 53.43 / 58.57 |
| [Optimized, three-second gaps](spaced.jsonl) | 10/10 | 78.14 / 86.36 / 87.98 | 79.22 / 87.48 / 89.08 |
| [Optimized, after stress](repeat.jsonl) | 100/100 | 47.86 / 49.79 / 52.01 | 48.97 / 51.23 / 53.88 |

The 312 attempts count the last four rows and two standalone strict checks from [the verification log](verification.txt). The first `make -k` run missed at 160.108 ms. The full `make ACCEL=hvf verify` repeat passed with a 58.695 ms boot. The 348.945 ms and 160.108 ms observations had already accumulated 340.733 ms and 153.640 ms respectively by the end of guest setup. The corresponding PID 1 routines took 0.421 and 0.445 ms. This locates the delay before MCP readiness without establishing the cause. An earlier diagnostic during concurrent compilation also hit 158.555 ms.

Across the two 100-boot installed series, median prompt time fell to 49.04 ms from the previous release's 54.88 ms. P95 was 52.22 ms and maximum was 58.57 ms. The compact HVF build now removes unused code and local symbols at link time. It provisions six VirtIO MMIO transports in place of 32. A separate test exercised all six slots together with a persistent workspace, read-only model fixture, desktop, OS disk, disconnected NIC and MCP serial controller. Other QEMU builds keep their default slot count.

The first optimized run used the freshly relinked executable under the local name `small`. The same executable was linked into place as `qemu-system-aarch64` for the remaining runs. The build script records the link flags for fresh builds. These results use an incremental local build.

## Concurrent agent capacity

All 72 batches passed across 8, 16, 32, 64, 96 and 128 concurrent jobs, with three runs per workload at each level. Each batch used a new four-vCPU, 2 GiB VM with `MAX_JOBS=128`. No dropped events were reported in the 72 final counter reads. All twelve attempts at a 129th live job failed as required. The maximum is a software ceiling. The default is eight jobs, subject to memory admission.

| Workload at 128 jobs | Median time to all ready | Guest MB at readiness | Median time to completion |
| --- | ---: | ---: | ---: |
| Shell file operations | 152 ms | 147 | 437 ms |
| Python code and tests | 673 ms | 773 | 1,201 ms |
| Node.js code and tests | 1,296 ms | 1,571 | 1,900 ms |
| Codex CLI 0.130.0 app servers | 1,185 ms | 987 | Local RPCs complete at readiness |

The timer begins before branching an existing checkpoint. All jobs must be live together in distinct cgroups and workspace views. Shell and language jobs wait at a barrier. Their completion includes release of the barrier and per-job verification. Codex uses the 2 MiB event ring and answers initialization and thread listing locally. No API keys, model calls, concurrent inference or token throughput are involved. [Shell and language runs](stress.jsonl) · [Codex runs](codex.jsonl)

## Small Linux images, same host and kernel

Thirty rounds per image rotate boot order on the same M2 and one-vCPU, 128 MiB VM. The sizes are the root disks alone. [All samples](latency.jsonl)

| Image | Disk bytes | Ready p50 / p95 / max, ms | First command p50, ms | Used MB after command, p50 |
| --- | ---: | ---: | ---: | ---: |
| Static BusyBox | 770,048 | 39.97 / 43.77 / 49.57 | 42.31 | 12.26 |
| Alpine 3.25.1 OCI base | 4,743,168 | 40.89 / 44.73 / 50.51 | 43.71 | 12.50 |
| Bonsai | 2,170,880 | 45.42 / 53.31 / 143.37 | 51.45 | 15.15 |

BusyBox was the smallest and fastest basic shell. Bonsai used 54% less root disk than Alpine, with 4.53 ms more median startup time. The two baselines launch a minimal init script and run `true` directly. Bonsai starts MCP, the eBPF recorder and workspace management, then runs `true` in a new isolated session. Round 13 of the Bonsai comparison exceeded 100 ms. The comparison measures readiness without enforcing the strict shell gate.

The 53.24 MB developer disk with one vCPU and 256 MiB RAM reached the external MCP client handshake in 94.87 / 109.50 ms p50 / p95. Fresh VM through completion of Python `pass` took 138.69 / 167.86 ms. Reusing that guest, `true` took 1.12 / 4.61 ms, Python 12.95 / 13.73 ms and Node.js 23.39 / 33.39 ms. Node's slowest observation was 187.77 ms. Versions were Python 3.14.11, Node.js 26.15.1 and Git 2.56.1.

### Published reference points

The [Wasmer SDK study](https://github.com/wasmerio/wasmer-sdk/blob/main/benchmarks/sandboxes/RESULTS-2026-09-01.md) reports fresh sandbox through completed Python command medians of 25.05 ms for Wasmer, 281.12 ms for Docker CLI, 807.41 ms for E2B and 1,228.54 ms for Modal V2. That study used an M5 Max with 128 GB, different Python versions and network calls for cloud services. Only Bonsai ran here for the Python comparison. Use the results to choose what to evaluate. They cannot establish a controlled cross-provider ranking. Firecracker's [published performance criteria](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md) measure a different endpoint. Our Firecracker test checks functionality under emulation.

## Functional checks

- Firecracker 1.18.0 ran inside Linux 7.3.11 under emulated ARM64 EL2. The test observed a KVM device, paused a source, started two independent clones, resumed the source and restored the original state again. Both clones retained shell state, wrote independent data and ran UID 1000 jobs. Native Linux KVM speed remains unmeasured. The source used a read-only root and volatile workspace.
- The separate writable ext4 workspace passed three forced restarts, sync via the SDK, pending branch recovery, deletion markers, promotion, rollback, exclusive locking and refusal of damaged metadata. This covers abrupt VM termination. It does not simulate sudden physical disk failure.
- A 59 MiB reservation remained charged during freeze, blocked both foreground and background admission, then became available on job termination. A separate MCP probe measured zero CPU microseconds during its freeze window and 70 µs to wake. Fifty readers mapped 204,800 KiB of a single file in one VM, with 4,050 KiB aggregate proportional size.
- Rolling back 500 files with SHA-256 verification took 4.56 ms. In a separate deterministic desktop task, five branches took 0.95 ms to create, all five workers were ready in 40.15 ms and they added 3.08 MB. The simulated credential misuse was denied. Discard of the destructive branch took 0.78 ms. The winner produced the expected receipt through MCP.
- The desktop reported 130.66 MB guest memory on the headless kernel and 132.47 MB with Linux 6.18.71. The integrated task’s full and compact representations consumed 263 and 91 tokens. A [separate paired test](../../../tests/desktop/calibration.md) measured 285 full and 64 compact tokens for a single screen. Relative to an estimated 765 GPT-4.1 high-detail image tokens, the compact payload saved 91.63%. This excludes tool schema and prompt overhead. No model ran. Focused GTK editing and stale-focus rejection passed.
- Host-side recording retained seven events and counter records in the audit probe, with a matching file digest. The deliberate ring overflow test reported 1,579 drops. The broker denied twelve policy cases and three additional HTTP cases. The host-side grant supports specific HTTPS GET requests over an explicit local socket. General transparent HTTPS interception, exhaustive event capture and compromised-kernel protection remain outside this test.
- Software-emulated boot passed in 947 ms. The pinned Alpine OCI layer, offline Codex and Claude Code CLIs, and two Windows ARM64 console programs passed. Wine 11.21 reused a signed-package disk, with display, OLE, setup and GnuTLS warnings. Its prefix occupied 819.1 MiB in a separate branch. The Nix launch and Flatpak registration probes ran in a separate Alpine container. No physical display, sound device, Windows GUI, Proton or complete Flatpak runtime was tested.

## Method

Apple M2, 8 GiB host RAM, small ARM64 QEMU 11.2.0 build with HVF. The headless guest uses Linux 6.12.123, a directly loaded kernel, an LZ4 read-only root and no attached workspace. This release enables high-resolution timers, 1,000 Hz ticks with tickless idle, ext4 and an additional serial driver for Firecracker. The previous release used 250 Hz. Multiple changes and host scheduling affect differences between builds.

A cold attempt starts a new VM and QEMU process. The monotonic clock starts before launching the shell script with one vCPU and 128 MiB RAM. It includes host process creation, kernel boot and guest services through the MCP marker and the interactive prompt. External SDK initialization is timed separately. The guest then settles for 200 ms and the harness checks RAM, cgroups, the branch overlay, UID and network isolation. Any failed check, init time at or above 15 ms, memory above 30 MB or readiness at or above 100 ms fails that launch.

No snapshot, QEMU version check, preparatory file hashing, unreported warmup VM or automatic retry occurs in a direct series. Host file caches can remain warm. This is different from rebooting the host, deliberately evicting caches, attaching a persistent disk or loading a desktop.

## Reproduce

Use the [build instructions](../../../README.md). Run the heavy builds and measurements sequentially. Run from the repository root.

```sh
tools/build-hvf.sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf
make check kernel build/bench
BOOT_RUNS=100 node tests/benchmarks/boot.mjs > build/direct.jsonl
BOOT_RUNS=10 BOOT_INTERVAL_MS=3000 node tests/benchmarks/boot.mjs > build/spaced.jsonl
node tests/benchmarks/report.mjs build/direct.jsonl build/spaced.jsonl
make acceptance
```

See the [image digests](SHA256SUMS), [verification excerpts](verification.txt), [earlier measurements](../README.md) and [developer research](../../developer-research.md). Filesystem timestamps, compiler configuration and optional package repositories can change the artifact hashes between builds.
