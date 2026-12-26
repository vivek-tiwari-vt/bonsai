# Native Firecracker on Linux KVM

Run on a dedicated ARM64 or x86_64 Linux machine with hardware virtualization, read/write access to `/dev/kvm`, Node.js 22 or newer, a Rust 2024 toolchain and a compatible Firecracker executable in PATH (tested with 1.18.0) and mkfifo. Use trusted test images and an isolated machine with space for a temporary 128 MiB snapshot plus the root disk under `/tmp`. The operator controls a privileged serial console. The guests have one vCPU, 128 MiB RAM, a read-only SquashFS root and a volatile workspace. No TAP device, credentials or persistent project volume are needed.

Build the images as in the [project instructions](../README.md) on the same architecture. Start with a separate checkout for each architecture. The ARM64 guest uses `build/kernel`. For x86_64, the builder keeps the compressed QEMU kernel and also exports [the uncompressed ELF kernel](https://github.com/firecracker-microvm/firecracker/blob/main/docs/rootfs-and-kernel-setup.md) as `build/vmlinux`. Both Firecracker tests pick the matching file automatically.

On x86_64, use Firecracker with ACPI support. The guest discovers VirtIO MMIO devices through ACPI and drops legacy MP table discovery, following [Firecracker's kernel guidance](https://github.com/firecracker-microvm/firecracker/blob/v1.18.0/docs/kernel-policy.md#booting-with-acpi-x86_64-only). Legacy command-line device registration caused a duplicate probe of the same MMIO region in the [v6 diagnostic VM](benchmarks/v6/kvm-51815216710/verification.txt).

Both microVM kernels compile the trace event formatter for speed while retaining tracing. The x86_64 base kernel also uses `-O2` for the [call-depth tracking](https://github.com/torvalds/linux/blob/v6.12/arch/x86/kernel/callthunks.c), instruction decoding and patching objects used during startup. The rest of the kernel retains the size-optimized defaults. The builder [strips unneeded link symbols](https://sourceware.org/binutils/docs/binutils/objcopy.html) from the Firecracker copy, checks the entry point and load and note segment headers, and keeps the original ELF in the build cache for debugging. This reduces the file to distribute. Firecracker already skips non-loaded symbol tables when populating guest RAM.

The x86 kernel also optimizes syscall trace metadata and symbol lookup and
supports x2APIC when available. The controller assembles each HTTP request
before writing to the Unix socket. Fresh installations request filesystem
copy-on-write with a regular copy fallback.

The diagnostic run uses `vm-freezer SOCKET start-profile KERNEL ROOT` on
a separate guest, enables Linux `initcall_debug`, and reports initialization
calls of at least 500 µs. This logging adds overhead. The timed launches
and clone source use the ordinary `start` command. Boot log gaps may span
several drivers or clock changes, so use the per-call records for attribution.

## Checking a local guest

Run `make ACCEL=hvf verify-guest-cpu` on Apple Silicon. For the serial-only guest use `BONSAI_HVF="$PWD/build/direct-hvf" make ACCEL=hvf verify-guest-cpu`. Each invocation stores one guest report in a private file under `build/`. Both profiles failed on the [tested Mac](security-best-practices-report.md) and now stop before services start. Use `make verify-arm-emulated` on an ARM64 builder to test admission and worker inheritance with QEMU TCG. Neither guest test qualifies the physical host. The explicit `BONSAI_TRUSTED_FIXTURE=1` exception is only for disposable functional tests and disqualifies a KVM run.

## No-cost research access

[CloudLab](https://www.cloudlab.us/files/cloudlab-overview.pdf#page=7) offers physical machines at no charge for research and education. Join an [approved project](https://docs.cloudlab.us/users.html) or apply if eligible to lead one. Request an exclusive raw node through the [single-PC Ubuntu profile](https://www.cloudlab.us/show-profile.php?profile=single-pc-ubuntu&project=PortalProfiles). Check [current availability and architecture](https://docs.cloudlab.us/hardware.html) before scheduling. Clemson lists GH200 for ARM64 and r6615 for x86-64. Neither inventory nor a reservation guarantees KVM access or compatible mitigation reports.

On a fresh authorized node, check out the reviewed revision, install the prerequisites above and Podman, and follow the dedicated procedure below. Use an isolated machine without personal data, keep fixture mode unset and release the reservation after copying the report directory. If the preflight fails, retain the error and release the node. Do not relax the host checks. Standard [GitHub-hosted runners](https://docs.github.com/en/actions/how-tos/write-workflows/choose-where-workflows-run/choose-the-runner-for-a-job) provide virtualized testing only.

## Dedicated machine

Run `node tests/firecracker/host.mjs --dedicated` for a read-only preflight. Then run `make benchmark-firecracker-dedicated` on the physical host. This requires `systemd-detect-virt`, `lscpu`, `free`, `taskset`, `getconf`, `cmp` and at least two allowed logical CPUs.

The target checks the host before building and on both sides of the benchmark. It never changes host settings. A dedicated run requires all of the following.

- Both [systemd virtualization probes](https://www.freedesktop.org/software/systemd/man/latest/systemd-detect-virt.html) must return `none` with exit status 1 and no diagnostics. No hypervisor marker may appear in `/proc/cpuinfo`. Every processor needs a feature record, including `vmx` or `svm` on x86_64.
- Simultaneous multithreading must be inactive where exposed. The x86_64 check requires `smt/active`. Kernel same-page merging must be absent or stopped with zero merged pages. See the [Firecracker production host guide](https://github.com/firecracker-microvm/firecracker/blob/main/docs/prod-host-setup.md).
- Both host and diagnostic guest must provide the [required CPU reports](../tests/firecracker/host.mjs) for their architecture. The checker rejects missing baseline reports, duplicate guest rows, and vulnerable or unknown states, including in suffixes. A kernel missing a required report cannot qualify.

Each run prints its private output directory under `build/kvm-dedicated-*`. Keep `host.json`, `host-final.json`, `boots.jsonl`, `fresh.jsonl`, `pressure.jsonl` and `verification.txt` together. The suite runs 100 cold boots and 20 restores in each series, then checks guest mitigations on both architectures, clone isolation and rewind. A deadline miss fails the target after collecting all series. Guest errors or incomplete series stop it early.

Replay with `node tests/benchmarks/targets.mjs docs/benchmarks/v12 build/kvm-dedicated-XXXXXXXX` using the actual output directory. The dedicated checks require matching preflight and final host reports and reject hosted container evidence. The reports describe the sampled state only. Verify physical ownership, exclusive tenancy and the provenance of the logs independently. The hosted workflow uses a separate policy and cannot establish dedicated hardware status.

To run just the installed benchmark with previously built images, use the individual commands below.

```sh
CARGO_TARGET_DIR=build/host-target cargo build --locked --release -p vm-freezer
BOOT_RUNS=100 RESTORE_RUNS=20 node tests/firecracker/benchmark.mjs > build/firecracker.jsonl
node tests/benchmarks/report.mjs build/firecracker.jsonl
VM_FREEZER=build/host-target/release/vm-freezer tests/firecracker/run.sh
```

Set `FIRECRACKER`, `VM_FREEZER`, `KERNEL` or `ROOTFS_IMAGE` to override paths. Record host CPU, physical memory, kernel, Firecracker version, snapshot filesystem, guest image hashes and host load alongside the results. Perform version and hash checks after timing if the host is cold. The script checks Linux, architecture and KVM device access. The operator must verify the machine is hardware-backed. Nested emulation does not supply native performance data.

Use the matching Bonsai x86 kernel with this launcher. On Intel, the controller requests `retbleed=stuff` for guests using retpolines. The kernel build requires call-depth tracking. The [Linux mitigation selection code](https://github.com/torvalds/linux/blob/v6.12/arch/x86/kernel/cpu/bugs.c) can fall back when the requested option is unsupported. The x86 verification script checks the running guest's reported RETBleed status and fails on missing or vulnerable reports. Check this before accepting workloads on a new host. A guest report alone cannot establish host or sibling-thread safety.

## New installations and CPU pressure

To time a new executable, kernel and root file on every cold attempt, enable `FRESH_INSTALL=1` and provide the absolute Firecracker path. Use an executable local filesystem for `/tmp`. The timer includes staging all three files. The original, installed VMM performs subsequent restores. Host page caches and already loaded shared libraries may persist.

```sh
export FIRECRACKER="$(command -v firecracker)" FRESH_INSTALL=1
node tests/firecracker/benchmark.mjs > build/fresh.jsonl
sh tests/firecracker/pressure.sh > build/pressure.jsonl
node tests/benchmarks/report.mjs build/pressure.jsonl
```

The pressure script requires Linux `taskset`, `getconf` and at least two allowed logical CPUs. It pins the benchmark and child processes to the first allowed CPU and confines 128 busy shell loops to the remaining CPUs for the whole cold and restore series. This tests a host with one CPU set aside for interactive launches. The final `firecracker-pressure` record includes CPU IDs, aggregate worker CPU time and minimum CPU time per loop. The run fails if any worker stops or makes no measurable progress. These are synthetic CPU loads. A passing pressure record verifies the load only. Check every cold and restore row for VM results.

### Reserving a core for launches

The second disk-backed pressure profile sets `FC_RESERVE_CORE=1` to keep the
foreground CPU's SMT siblings out of the bulk pool. The benchmark still
uses one logical CPU. The worker loops share all other allowed cores.
The script compares Linux [core CPU lists](https://www.kernel.org/doc/Documentation/ABI/stable/sysfs-devices-system-cpu)
and fails if the topology is unavailable or no worker CPU remains. The
hosted result is in `core-pressure.jsonl`. Compare `reservedCore`,
`foreground` and `workers` in the last line with the default pressure record.
Nested KVM can only expose the topology supplied by the outer hypervisor.
This choice trades bulk CPU time for foreground latency.

```sh
FC_RESERVE_CORE=1 FRESH_INSTALL=1 sh tests/firecracker/pressure.sh > build/core-pressure.jsonl
```

## RAM root experiment

The hosted x86_64 suite also runs 100 fresh boots under pressure and 20
restores with the same SquashFS delivered through Firecracker's
[`initrd_path`](https://github.com/firecracker-microvm/firecracker/blob/v1.18.0/src/firecracker/swagger/firecracker.yaml).
Use the Bonsai x86_64 kernel with RAM disk support and an immutable image
up to 4 MiB. The controller uses `start-ram` and Linux mounts `/dev/ram0`
read-only. Keep the default VirtIO root for disk-based cloning and rewind.

```sh
FC_RAM_ROOT=1 FRESH_INSTALL=1 sh tests/firecracker/pressure.sh > build/ram-pressure.jsonl
node tests/benchmarks/report.mjs build/ram-pressure.jsonl
```

After each timed command the harness checks the mount type, read-only flag,
device number, isolated PID 1, UID 1000 and a 12-process cgroup limit.
Both cold boots and restores must record `ramRootVerified`. The separate
CPU diagnostic and timeline probes still use the disk-backed VM.

## GitHub-hosted x86_64 run

Use only synthetic, trusted fixtures here. The [v9 runner log](benchmarks/v9/kvm-51824214935/runner.txt) reported vulnerable CPU states in the hosting layer even with the inner guest's mitigation enabled. Check host and guest separately before deploying on dedicated hardware.

The hosted job saves the runner's CPU reports in `host.json` before the build.
The container checks them again before the benchmark. The x86 diagnostic VM
emits `GUEST_CPU` lines in `verification.txt`. The suite checks those separately
and requires `BONSAI_GUEST_CPU_OK`. A missing required report or a reported
vulnerability fails the check, including an exposed SMT sibling. An unknown
physical host state in a nested guest cannot establish the underlying host's
health. Dedicated runs reject unknown states at both layers. Review firmware,
microcode, kernel and isolation settings against the
[Firecracker production host guide](https://github.com/firecracker-microvm/firecracker/blob/main/docs/prod-host-setup.md).

The [manual workflow](../.github/workflows/firecracker.yml) builds the guest and runs Firecracker on a standard Ubuntu x86_64 runner. The test container has no network and runs as the runner user with all Linux capabilities dropped. It receives the KVM device and a read-only checkout. Only the results directory is writable on the host. No cloud credentials, tap devices, emulator fallback or persistent runner changes are required.

```sh
gh workflow run firecracker.yml --ref main
gh run list --workflow firecracker.yml --limit 3
gh run download RUN_ID -n firecracker-x86_64 -D build/hosted-kvm
node tests/benchmarks/report.mjs build/hosted-kvm/boots.jsonl
```

Confirm the commit ID and machine details in the job log. Inspect `verification.txt` for the version, hashes, clone isolation and timeline checks. Keep the raw data even when the deadline fails. A missing device or missing hardware flags block the test. [GitHub treats nested virtualization as experimental](https://docs.github.com/en/actions/concepts/runners/github-hosted-runners). Record hosted results as hardware-backed nested x86_64 KVM and keep them separate from bare-metal runs, ARM64 and software-emulated tests.

## Measurements

The benchmark starts a new Firecracker process for each sample and measures monotonic wall time. It waits for the default Firecracker log announcement `API server started`, confirms the socket exists and consumes serial data as it arrives. It performs no preparatory Firecracker launch, retries or periodic polling for readiness. Filesystem caches may remain warm. The report prints median, p95 and maximum values in that order for each field.

- `firecracker-cold` starts before staging a private read-only root copy. `diskMs` ends after staging. `apiMs` includes process creation through server readiness. `mcpMs` and `shellMs` include the host controller, machine configuration, kernel boot, MCP readiness and recovery prompt respectively. `commandMs` includes an isolated UID 1000 check, MCP socket verification and creation of a shell variable and workspace marker. A missing marker, failed check or prompt time at or above 100 ms fails the sample.
- To diagnose slow boots, `startAckMs` records when the host observes the controller finish the start request. `initMarkerMs` records when the guest's PID 1 setup marker reaches the host. These use the same cold timer. Under contention the host may observe console data before the controller exits. The guest's `AGENTOS_INIT_US` field itself measures only the guest setup routine.
- With `freshInstall: true`, `stagedMs` records the cumulative time after copying the VMM and kernel as well as the root. The same deadline applies.
- The last cold VM is paused and snapshotted once after its checks. `snapshotMs` measures only pause and full snapshot creation. The harness validates both files and retains the same root backing file until all restores finish. A failed snapshot blocks the restore series.
- `firecracker-restore` begins before launching another fresh VMM. `apiMs` includes private FIFO setup and server readiness and `loadedMs` measures through the controller's restore and resume response. The harness sends a command over the new serial FIFO. The returned marker and shell prompt establish `promptMs`. Then `commandMs` records the verified response, including the original in-memory shell variable, workspace data and a new isolated UID 1000 command. Restore samples verify correctness without applying the cold-boot gate.

Every attempt emits JSON, including failed or slow attempts. Any failure makes the CLI exit nonzero. The [socket fixture](../tests/firecracker/benchmark.test.mjs) checks timing order, marker checks, errors and controller handling without KVM. Run it with `node --test tests/firecracker/benchmark.test.mjs`. Its timings have no predictive value for real guests. For functional clone isolation use [the full Firecracker test](../crates/vm-freezer/README.md).
