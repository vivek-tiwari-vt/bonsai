# Native ARM64 KVM benchmark

Run on a dedicated ARM64 Linux machine with hardware virtualization, read/write access to `/dev/kvm`, Node.js 22 or newer, a Rust 2024 toolchain and a compatible Firecracker executable in PATH. Use trusted test images and an isolated machine with space for a temporary 128 MiB snapshot plus the root disk under `/tmp`. The operator controls a privileged serial console. The guests have one vCPU, 128 MiB RAM, a read-only SquashFS root and a volatile workspace. No TAP device, credentials or persistent project volume are needed.

Build the images as in the [project instructions](../README.md). From the repository root, run the benchmark directly to avoid any extra image builds or VMM invocations.

```sh
CARGO_TARGET_DIR=build/host-target cargo build --locked --release -p vm-freezer
BOOT_RUNS=100 RESTORE_RUNS=20 node tests/firecracker/benchmark.mjs > build/firecracker.jsonl
node tests/benchmarks/report.mjs build/firecracker.jsonl
```

Set `FIRECRACKER`, `VM_FREEZER`, `KERNEL` or `ROOTFS_IMAGE` to override paths. Record host CPU, physical memory, kernel, Firecracker version, snapshot filesystem, guest image hashes and host load alongside the results. Perform version and hash checks after timing if the host is cold. The script checks Linux, architecture and KVM device access. The operator must verify the machine is hardware-backed. Nested emulation does not supply native performance data.

## Measurements

The benchmark starts a new Firecracker process for each sample, measures monotonic wall time, watches for creation of the API socket and consumes serial data as it arrives. It performs no preparatory Firecracker launch, retries or periodic polling for readiness. Filesystem caches may remain warm. The report prints median, p95 and maximum values in that order for each field.

- `firecracker-cold` starts before staging a private read-only root copy. `diskMs` ends after staging. `apiMs` includes process creation through socket discovery. `mcpMs` and `shellMs` include the host controller, machine configuration, kernel boot, MCP readiness and recovery prompt respectively. `commandMs` includes an isolated UID 1000 check, MCP socket verification and creation of a shell variable and workspace marker. A missing marker, failed check or prompt time at or above 100 ms fails the sample.
- The last cold VM is paused and snapshotted once after its checks. `snapshotMs` measures only pause and full snapshot creation. The harness validates both files and retains the same root backing file until all restores finish. A failed snapshot blocks the restore series.
- `firecracker-restore` begins before launching another fresh VMM. `apiMs` measures socket discovery, `loadedMs` measures through the controller's restore and resume response and `commandMs` ends on a verified guest response. The latter requires the original in-memory shell variable, workspace data and a new isolated UID 1000 command. Restore samples verify correctness without applying the cold-boot gate.

Every attempt emits JSON, including failed or slow attempts. Any failure makes the CLI exit nonzero. The [socket fixture](../tests/firecracker/benchmark.test.mjs) checks timing order, marker checks, errors and controller handling without KVM. Run it with `node --test tests/firecracker/benchmark.test.mjs`. Its timings have no predictive value for real guests. For functional clone isolation use [the full Firecracker test](../crates/vm-freezer/README.md).
