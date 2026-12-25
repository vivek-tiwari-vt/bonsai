# Bonsai benchmark report at 8887acd

These are historical measurements. See the [current benchmark report](v8/README.md) for boot, scheduling, concurrency and file transfer. The [compression comparison](v5/README.md) used the v5 image.

**128 concurrent Codex app servers initialized in one VM.** Each answered local JSON-RPC requests in its own workspace and cgroup. This is the supported job ceiling tested on an Apple M2 with 8 GiB of physical RAM. The default is eight active jobs per guest. No model was loaded, no provider credentials were supplied, and no tokens were billed by the workload.

## Cold boot reliability

Each strict attempt launches a new QEMU process with one vCPU, 128 MiB RAM and a read-only root disk. The timer starts before the launcher script. It stops separately at the MCP ready message and the recovery shell prompt. The MCP marker is emitted by the guest service. It excludes connecting an external SDK. A guest probe checks cgroup limits and isolation and samples memory after a 200 ms settling interval outside the boot timer. There are no VM snapshots or discarded warmup rounds. Host filesystem caches can remain warm.

| Series | Passed | MCP p50 / p95 / max, ms | Shell p50 / p95 / max, ms |
| --- | ---: | ---: | ---: |
| [First strict series](boots-initial.jsonl) | 98/100 | 50.61 / 57.85 / 163.29 | 55.08 / 63.06 / 168.53 |
| [After software smoke test](boots-post-build.jsonl) | 99/100 | 51.16 / 58.11 / 126.07 | 55.50 / 62.07 / 130.55 |
| [Final direct launch](boots.jsonl) | 99/100 | 50.47 / 57.34 / 101.17 | 54.88 / 62.01 / 106.52 |
| [Prepared host](boots-prepared.jsonl) | 100/100 | 50.58 / 52.28 / 57.19 | 54.94 / 57.02 / 61.20 |
| [Prepared host repeat](boots-prepared-repeat.jsonl) | 100/100 | 50.62 / 55.26 / 68.56 | 55.17 / 58.52 / 73.46 |

The [prepared host](host-profile.json) ran QEMU version and accelerator checks and hashed the kernel and root image before taking any guest requests. The operation took 27.87 ms and [52.97 ms on repeat](host-profile-repeat.json) inside the Node script, excluding Node startup, and can warm the host file cache. No guest ran during preparation. This cost is separate from fresh VM latency and matters when starting on an unprepared machine. No attempt was retried inside a series. Pooling both prepared series gives 55.04 ms median and 57.59 ms p95 through the prompt, with 50.59 ms median and 53.30 ms p95 through MCP. Both series used the same host. Host scheduling can still cause misses.

The first build used LZ4 SquashFS, a smaller ARM virtual machine address map and network interface ioctls in PID 1. Its two shell misses occurred on launches 1 and 11. Host launch through guest setup consumed 91.66 and 153.44 ms respectively. The final build also counts eBPF ring losses and disables terminal echo for automated serial clients. This avoids waiting for a cursor-position reply from a pipe on the first command. Interactive sessions keep terminal editing. [BusyBox line editing](https://github.com/mirror/busybox/blob/master/libbb/lineedit.c)

In both 99/100 series the first attempt missed the deadline. A separate single launch directly after the image checks took 100.628 ms through the prompt with MCP ready in 96.677 ms. The final launcher calls the POSIX shell explicitly. Its longest launch took 94.817 ms through guest setup, of which 0.297 ms was spent in the init routine. This breakdown includes host process creation and guest kernel startup. Median guest usage was 14.40 MB and the maximum was 14.72 MB. Median host QEMU RSS was 69.87 MB. Host RSS includes resident guest pages, so summing these measurements would double count memory.

Host contention matters. A diagnostic run during the workstation kernel build recorded shell times of 112.59, 98.93 and 106.81 ms before the serial change. The final performance suites run sequentially, separately from compilation. Budget for host scheduling and memory pressure before setting a service objective.

## Capacity

Each cell below is a median over three independent boots at the 128-job limit. The VM had 4 vCPUs and 2 GiB of RAM. Measurements use a single trusted MCP client, QEMU 11.2.0 with HVF, an ARM64 Linux 6.12.123 kernel and disconnected networking. Units are decimal MB and seconds.

| Workload | All ready | Guest MB at readiness | All work complete |
| --- | ---: | ---: | ---: |
| Shell file operations | 0.166 | 151.8 | 0.454 |
| Python code and tests | 0.729 | 773.9 | 1.198 |
| Node.js code and tests | 1.372 | 1,574.9 | 1.903 |
| Codex CLI 0.130.0 app servers | 1.144 | 984.2 | Local requests complete at readiness |
| Codex with 2 MiB ring | 1.196 | 989.4 | Local requests complete at readiness |

The [workload samples](stress.jsonl) and [Codex samples](codex.jsonl) cover 8, 16, 32, 64, 96 and 128 concurrent jobs. All 72 original batches completed their work. A further 18 batches tested the high-capacity recorder. Each started a new guest, created a checkpoint, cloned one branch per worker and verified distinct live cgroup IDs. Every full batch checked that job 129 was rejected while all 128 jobs were running. The ceiling is a configured limit. Higher concurrency was not measured. Four vCPUs time-share the runnable threads.

**Recorder tradeoff.** The default 256 KiB ring reported loss in one 96-server batch and all three 128-server batches. At 128 servers the median was 3,092 dropped events and the maximum was 3,834. No shell, Python or Node batch reported drops. The [high-capacity Codex runs](codex-high-capacity.jsonl) used a 2 MiB ring, with no drops reported across all 18 batches. The median guest memory delta at 128 was +5.15 MB, with a 52 ms increase in median readiness. These are observed differences across three runs per setting. The kernel counter covers failed ring submissions up to the last sample. Log rotation can still overwrite earlier events.

The timer starts immediately before branch creation in the booted guest. Readiness includes sequential MCP submission and polling. The shell, Python and Node.js workers wait for a release file in their branch. The controller releases them through individual writes. Each interpreter generates and imports a program, checks 20,000 results and verifies a branch-specific output file. The shell runs a smaller write/read check. Completion includes the controller's release and observation time. Cleanup is separate. Codex readiness requires both initialization and a successful empty thread list. The controller then stops each server. No model inference, repository indexing, third-party plugins or concurrent API traffic were exercised.

Guest consumption is MemTotal minus MemAvailable at the readiness barrier, including guest services. Peak memory, the host VMM and model memory are separate costs. A real repository with compilers, language servers and browser processes can require much more. For interactive use, start with eight workers and raise the limit while measuring the actual workload. At 128 Node.js workers only about a quarter of the 2 GiB allocation remained available.

## Small Linux images on the same machine

One vCPU, 128 MiB, identical kernel and QEMU launch parameters, 30 fresh VMs per image. The order rotates between rounds. The filesystems use LZ4 high-compression SquashFS. Image size excludes the common 7,815,176-byte kernel. Readiness is a serial marker from the baseline init or the Bonsai recovery prompt after MCP startup. The final column includes execution of the first `/bin/true` over the console. BusyBox and Alpine use a small root shell adapter with proc, sysfs and tmpfs. Bonsai starts its full supervisor, recorder and MCP service and runs the command as an isolated user.

| Guest | Image bytes | Ready p50 / p95, ms | Used MB after command, p50 | First command p50, ms |
| --- | ---: | ---: | ---: | ---: |
| Linux + static BusyBox | 770,048 | 39.56 / 42.04 | 12.32 | 41.90 |
| Alpine 3.25.1 OCI root | 4,743,168 | 40.85 / 48.35 | 12.48 | 43.49 |
| Bonsai headless | 2,134,016 | 51.16 / 57.16 | 15.14 | 67.02 |

The [raw measurements](latency.jsonl) include slow launches. In this interleaved series, all 30 Bonsai VMs reached the prompt within 62.54 ms. The first isolated command completed within 73.89 ms. The separate developer-image test took 92.67 ms median and 102.74 ms p95 through the external SDK handshake. For historical comparison the [earlier build](https://github.com/vivek-tiwari-vt/bonsai/blob/4adb14567d442164fc673e8d58497905fa395129ee10c64a414b61e2088c7936/docs/benchmarks/README.md) measured 67.32 ms median to the shell and 106.31 ms through the first isolated command. Its gzip image was 1,822,720 bytes. Multiple changes and host scheduling affect the comparison.

**Selection.** BusyBox is the smallest shell environment measured. It combines common Unix tools into one executable. [BusyBox project](https://busybox.net/about.html). Alpine is the most practical small general-purpose base here for building optional runtime packages. It uses musl, BusyBox and apk, and has a widely used container image ecosystem. [Alpine](https://www.alpinelinux.org/about/) and [Docker Official Images](https://docs.docker.com/docker-hub/image-library/trusted-content/). Keep the static Bonsai base for branching and supervision, and add an Alpine-derived toolchain image where needed. The measured developer image was 53,207,040 bytes. Test glibc-only applications separately.

## Application and isolation checks

The following observations come from the first verification run. The [repeat verification](verification.txt) also passed the core gates, with a 4.02 ms recovery, five jobs ready in 45.88 ms, a 262-token tree and Windows test VM shell readiness at 85.29 ms. The Wine warnings occurred in both runs.

- The headless kernel and SquashFS total 9,949,192 bytes. The workstation kernel is 11,907,080 bytes. The separate Wine disk is 469,557,248 bytes. These sizes exclude writable workspaces.
- In the integrated desktop task the guest used 133.63 MB before branching. Five branches took 2.08 ms to create. Five isolated jobs were observable in 53.91 ms total and increased guest usage by 2.99 MB. Discarding the third branch took 0.74 ms. Its synthetic egress request was denied and its deletion stayed inside that workspace. The winning change produced a receipt of 42 credits. The final semantic tree used 259 o200k_base tokens for 976 bytes. No screenshot or paired vision token measurement was taken.
- The independent 500-file recovery check took 4.18 ms including verification. The external MCP test measured a frozen cgroup CPU delta of zero over 500 ms and a 57 µs wake transition. A 4 MiB read-only fixture mapped in 50 sessions had combined proportional usage of 4,050 KiB after rounding.
- Twelve synthetic broker requests were denied and one allowed control succeeded. A separate deliberate overload stopped the recorder consumer and measured 1,579 lost records. The count was zero before overload. The credential scan covers the test outputs only.
- Wine 11.21 on the workstation kernel ran ARM64 Windows `cmd.exe` and a second PE utility which wrote a file using Win32. The 819.1 MiB prefix and file passed promotion and rollback. This headless run logged missing display, OLE, GnuTLS and driver functionality plus a loader retry. Its 2 GiB VM took 151.66 ms to reach the shell. The 100 ms target applies to the small headless configuration.
- Unmodified Claude Code 2.1.358 printed its version and help and added an MCP entry to the project. A pinned, single-layer Alpine OCI image ran its shell and transformed a file inside a branch without effective capabilities. These offline tests exclude hosted inference, a Docker daemon and general OCI conformance.

## Published sandbox latency

The table uses the methodology of the [Wasmer SDK sandbox study](https://github.com/wasmerio/wasmer-sdk/blob/main/benchmarks/sandboxes/RESULTS-2026-09-01.md). Each group uses 30 sequential samples with artifacts already available, with linear interpolation for p95. Only the Bonsai row ran here. The remaining rows are published observations from that study. All values are p50 / p95 milliseconds.

| Product | Fresh sandbox through Python pass | Minimal warm command | Warm Python process |
| --- | ---: | ---: | ---: |
| Bonsai on HVF | 144.63 / 158.54 | 4.07 / 8.61 | 23.94 / 29.03 |
| Wasmer SDK | 25.05 / 25.45 | 5.57 / 5.91 | 24.92 / 25.16 |
| Docker CLI | 281.12 / 316.97 | 49.01 / 55.14 | 55.45 / 65.47 |
| E2B | 807.41 / 900.64 | 82.83 / 104.16 | 84.85 / 95.66 |
| Modal V2 | 1,228.54 / 1,578.79 | 104.10 / 237.51 | 108.80 / 144.58 |
| Modal standard | 1,611.38 / 2,340.08 | 103.33 / 130.14 | 113.83 / 141.81 |

Bonsai uses a 256 MiB VM, one vCPU, Python 3.14.11 and MCP over VirtIO. The cold timer starts before launching the Node bridge and includes boot, MCP initialization, a new isolated process and return of its exit status. The warm tests reuse one guest. Node.js 26.15.1 started in 33.62 / 38.67 ms, with a 196.92 ms maximum. The suite also runs Bash and Git 2.56.1. The published host was an M5 Max with 128 GB, with an 18-vCPU Docker VM, local Wasmer and remote E2B and Modal services. Python was 3.13.5 except E2B at 3.11.2. Remote timings include network transport. These results support architecture choices, not a controlled ranking across providers. [Published environment and definitions](https://github.com/wasmerio/wasmer-sdk/blob/main/benchmarks/sandboxes/RESULTS-2026-09-01.md).

## Which architecture fits

- **Linux microVMs for tenant boundaries.** Firecracker is used by AWS Lambda and Fargate. Its published 125 ms target ends at guest init with the serial console disabled. Its VMM memory overhead excludes the guest. Neither metric directly measures Bonsai's shell or guest memory. [Firecracker FAQ](https://github.com/firecracker-microvm/firecracker/blob/main/FAQ.md) and [specification](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md).
- **Prebooted templates for repeated tasks.** E2B restores Firecracker snapshots to start sandboxes. Its customer 21st reports build environments starting in as little as 0.2 seconds. This is a useful model for a future developer-image pool. [E2B architecture](https://github.com/e2b-dev/runtime/blob/main/docs/ARCHITECTURE.md) and [21st deployment](https://e2b.dev/customers/21st).
- **Specialized runtimes for fixed jobs.** Unikraft packages applications as customized unikernels. Evaluate that approach for a fixed tool with known dependencies. Bonsai's general shell, cgroups and dynamic Wayland attachment favor Linux. [KraftKit](https://github.com/unikraft/kraftkit).
- **Other public endpoints.** Daytona advertises sub-90 ms execution startup. The independent sandbox-bench suite times whole CLI lifetimes on x86 KVM and reports medians of 310 ms for libkrun and 320 ms for microsandbox. Those endpoints are different from the Python and console timings above. [Daytona documentation](https://www.daytona.io/docs/en/) and [sandbox-bench results](https://github.com/superradcompany/sandbox-bench/blob/main/benches/boot-time/README.md).

## Reproduce

The default Codex fixture in this report is preserved locally as `build/harness/codex-default.squashfs` before the high-capacity build replaces `build/harness/codex.squashfs`.

Use the [host setup](../../README.md) and run from the repository root. The local measurements used the small HVF build. Allow space for the optional toolchain and Codex images. The raw files in this folder record one machine's observations. [Image checksums](SHA256SUMS) identify the tested builds. Package repositories can change.

```sh
make ACCEL=hvf kernel developer-image baselines tests/external_mcp/node_modules/.package-lock.json
export ACCEL=hvf
make verify-prepared-boots BOOT_RUNS=100
# For a separate direct-launch run, omit host preparation and run
# make verify-boot-series BOOT_RUNS=100
node tests/external_mcp/latency.mjs > build/latency.jsonl
node tests/external_mcp/stress.mjs > build/stress.jsonl
tests/harness/codex.sh
WORKLOADS=codex node tests/external_mcp/stress.mjs > build/codex.jsonl
node tests/benchmarks/report.mjs build/boots-prepared.jsonl build/latency.jsonl build/stress.jsonl build/codex.jsonl
cp build/harness/codex.squashfs build/harness/codex-default.squashfs
make verify-codex
WORKLOADS=codex node tests/external_mcp/stress.mjs > build/codex-high-capacity.jsonl
node tests/benchmarks/report.mjs build/codex-high-capacity.jsonl
```

The report prints median, p95 and maximum in that order. Three-run stress groups are too small for reliable tail estimates. Override `LEVELS`, `ROUNDS`, `WORKLOADS`, `GUEST_RAM` and `VCPUS` to explore other loads. Use `SAMPLES` for latency runs. The Codex fixture is ARM64 only.
