# Bonsai benchmark report

**128 concurrent Codex app servers initialized in one VM.** Each answered local JSON-RPC requests in its own workspace and cgroup. This is the supported job ceiling tested on an Apple M2 with 8 GiB of physical RAM. The default is eight active jobs per guest. No model was loaded, no provider credentials were supplied, and no tokens were billed by the workload.

## Capacity

Each cell below is a median over three independent boots at the 128-job limit. The VM had 4 vCPUs and 2 GiB of RAM. Measurements use a single trusted MCP client, QEMU 11.2.0 with HVF, an ARM64 Linux 6.12.123 kernel and disconnected networking. Units are decimal MB and seconds.

| Workload | All ready | Guest MB at readiness | All work complete |
| --- | ---: | ---: | ---: |
| Shell file operations | 0.193 | 150.5 | 0.478 |
| Python code and tests | 0.693 | 773.8 | 1.262 |
| Node.js code and tests | 1.343 | 1,574.8 | 1.839 |
| Codex CLI 0.130.0 app servers | 1.352 | 983.9 | Local requests complete at readiness |

The [workload samples](stress.jsonl) and [Codex samples](codex.jsonl) cover 8, 16, 32, 64, 96 and 128 concurrent jobs. All 72 batches passed. Each started a new guest, created a checkpoint, cloned one branch per worker and verified distinct live cgroup IDs. Every full batch checked that job 129 was rejected while all 128 jobs were running. The ceiling is a configured limit. Higher concurrency was not measured. Four vCPUs time-share the runnable threads.

The timer starts immediately before branch creation in the booted guest. Readiness includes sequential MCP submission and polling. The shell, Python and Node.js workers wait for a release file in their branch. The controller releases them through individual writes. Each interpreter generates and imports a program, checks 20,000 results and verifies a branch-specific output file. The shell runs a smaller write/read check. Completion includes the controller's release and observation time. Cleanup is separate. Codex readiness requires both initialization and a successful empty thread list. The controller then stops each server. No model inference, repository indexing, third-party plugins or concurrent API traffic were exercised.

Guest consumption is MemTotal minus MemAvailable at the readiness barrier, including guest services. Peak memory, the host VMM and model memory are separate costs. A real repository with compilers, language servers and browser processes can require much more. For interactive use, start with eight workers and raise the limit while measuring the actual workload. At 128 Node.js workers only about a quarter of the 2 GiB allocation remained available.

## Small Linux images on the same machine

One vCPU, 128 MiB, identical kernel and QEMU launch parameters, 30 fresh VMs per image. The order rotates between rounds. The filesystems use gzip SquashFS. Image size excludes the common 7,806,984-byte kernel. Readiness is a serial marker from the baseline init or the Bonsai recovery prompt after MCP startup. The final column includes execution of the first `/bin/true` over the console. BusyBox and Alpine use a small root shell adapter with proc, sysfs and tmpfs. Bonsai starts its full supervisor, recorder and MCP service and runs the command as an isolated user.

| Guest | Image bytes | Ready p50 / p95, ms | Used MB after command, p50 | First command p50, ms |
| --- | ---: | ---: | ---: | ---: |
| Linux + static BusyBox | 671,744 | 48.21 / 52.20 | 12.08 | 50.52 |
| Alpine 3.25.1 OCI root | 4,079,616 | 50.75 / 56.47 | 12.35 | 53.99 |
| Bonsai headless | 1,822,720 | 67.32 / 74.93 | 14.91 | 106.31 |

The full [raw measurements](latency.jsonl) include slow launches. The 30-run comparison reached the Bonsai prompt within 100 ms in every sample. A separate five-run strict suite saw a 104.115 ms prompt with MCP ready at 97.338 ms. Host contention can push both endpoints above budget. Do not treat the median as a latency guarantee.

**Selection.** BusyBox is the smallest shell environment measured. It combines common Unix tools into one executable. [BusyBox project](https://busybox.net/about.html). Alpine is the most practical small general-purpose base here for building optional runtime packages. It uses musl, BusyBox and apk, and has a widely used container image ecosystem. [Alpine](https://www.alpinelinux.org/about/) and [Docker Official Images](https://docs.docker.com/docker-hub/image-library/trusted-content/). Keep the static Bonsai base for branching and supervision, and add an Alpine-derived toolchain image where needed. The measured developer image was 53,207,040 bytes. Test glibc-only applications separately.

## Published sandbox latency

The table uses the methodology of the [Wasmer SDK sandbox study](https://github.com/wasmerio/wasmer-sdk/blob/main/benchmarks/sandboxes/RESULTS-2026-09-01.md). Each group uses 30 sequential samples with artifacts already available, with linear interpolation for p95. Only the Bonsai row ran here. The remaining rows are published observations from that study. All values are p50 / p95 milliseconds.

| Product | Fresh sandbox through Python pass | Minimal warm command | Warm Python process |
| --- | ---: | ---: | ---: |
| Bonsai on HVF | 170.26 / 220.65 | 3.96 / 5.17 | 19.83 / 28.30 |
| Wasmer SDK | 25.05 / 25.45 | 5.57 / 5.91 | 24.92 / 25.16 |
| Docker CLI | 281.12 / 316.97 | 49.01 / 55.14 | 55.45 / 65.47 |
| E2B | 807.41 / 900.64 | 82.83 / 104.16 | 84.85 / 95.66 |
| Modal V2 | 1,228.54 / 1,578.79 | 104.10 / 237.51 | 108.80 / 144.58 |
| Modal standard | 1,611.38 / 2,340.08 | 103.33 / 130.14 | 113.83 / 141.81 |

Bonsai uses a 256 MiB VM, one vCPU, Python 3.14.11 and MCP over VirtIO. The cold timer starts before launching the Node bridge and includes boot, MCP initialization, a new isolated process and return of its exit status. The warm tests reuse one guest. Node.js 26.15.1 started in 31.97 / 40.82 ms. The suite also runs Bash and Git 2.56.1. The published host was an M5 Max with 128 GB, with an 18-vCPU Docker VM, local Wasmer and remote E2B and Modal services. Python was 3.13.5 except E2B at 3.11.2. Remote timings include network transport. These results support architecture choices, not a controlled ranking across providers. [Published environment and definitions](https://github.com/wasmerio/wasmer-sdk/blob/main/benchmarks/sandboxes/RESULTS-2026-09-01.md).

## Which architecture fits

- **Linux microVMs for tenant boundaries.** Firecracker is used by AWS Lambda and Fargate. Its published 125 ms target ends at guest init with the serial console disabled. Its VMM memory overhead excludes the guest. Neither metric directly measures Bonsai's shell or guest memory. [Firecracker FAQ](https://github.com/firecracker-microvm/firecracker/blob/main/FAQ.md) and [specification](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md).
- **Prebooted templates for repeated tasks.** E2B restores Firecracker snapshots to start sandboxes. Its customer 21st reports build environments starting in as little as 0.2 seconds. This is a useful model for a future developer-image pool. [E2B architecture](https://github.com/e2b-dev/runtime/blob/main/docs/ARCHITECTURE.md) and [21st deployment](https://e2b.dev/customers/21st).
- **Specialized runtimes for fixed jobs.** Unikraft packages applications as customized unikernels. Evaluate that approach for a fixed tool with known dependencies. Bonsai's general shell, cgroups and dynamic Wayland attachment favor Linux. [KraftKit](https://github.com/unikraft/kraftkit).
- **Other public endpoints.** Daytona advertises sub-90 ms execution startup. The independent sandbox-bench suite times whole CLI lifetimes on x86 KVM and reports medians of 310 ms for libkrun and 320 ms for microsandbox. Those endpoints are different from the Python and console timings above. [Daytona documentation](https://www.daytona.io/docs/en/) and [sandbox-bench results](https://github.com/superradcompany/sandbox-bench/blob/main/benches/boot-time/README.md).

## Reproduce

Use the [host setup](../../README.md) and run from the repository root. The local measurements used the small HVF build. Allow space for the optional toolchain and Codex images. The raw files in this folder record one machine's observations. [Image checksums](SHA256SUMS) identify the tested builds. Package repositories can change.

```sh
make ACCEL=hvf kernel developer-image baselines tests/external_mcp/node_modules/.package-lock.json
export ACCEL=hvf
node tests/external_mcp/latency.mjs > build/latency.jsonl
node tests/external_mcp/stress.mjs > build/stress.jsonl
tests/harness/codex.sh
WORKLOADS=codex node tests/external_mcp/stress.mjs > build/codex.jsonl
node tests/benchmarks/report.mjs build/latency.jsonl build/stress.jsonl build/codex.jsonl
```

The report prints median, p95 and maximum in that order. Three-run stress groups are too small for reliable tail estimates. Override `LEVELS`, `ROUNDS`, `WORKLOADS`, `GUEST_RAM` and `VCPUS` to explore other loads. Use `SAMPLES` for latency runs. The Codex fixture is ARM64 only.
