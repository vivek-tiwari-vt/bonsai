# VM and cgroup freezer

The library uses cgroup v2 and waits for the kernel's `frozen` event after
each request. The separate Rust binary is a host client for an existing
Firecracker API socket. It accepts the following forms.

```sh
vm-freezer SOCKET start KERNEL ROOT
vm-freezer SOCKET start-ram KERNEL ROOT
vm-freezer SOCKET pause
vm-freezer SOCKET resume
vm-freezer SOCKET full STATE MEMORY
vm-freezer SOCKET diff STATE MEMORY
vm-freezer SOCKET restore STATE MEMORY
vm-freezer SOURCE branch ROOT STATE MEMORY TARGET [TARGET ...]
```

The optional [RAM boot](../../docs/kvm.md#ram-root-experiment) uses a kernel
with initial RAM disk support and a read-only SquashFS up to 4 MiB. Use
`start` for branching and timeline operations that depend on a root drive.

Use unique destination paths visible inside the Firecracker process. Snapshot
creation pauses the VM and leaves it paused even on failure. Take the matching
disk checkpoint before resuming. Differential snapshots require dirty-page
tracking. Restore a complete state and memory pair with matching backing
storage into a new idle Firecracker process. Rebase differential layers into
a complete memory file first. This client does not allocate VMs, copy disks
or rebase files. Unit tests use a mock API socket. A real KVM host is needed
for snapshot acceptance. The nested test below provides a software-emulated
KVM host for functional checks.

## Launch and test Firecracker

Start an empty Firecracker process with a private API socket on Linux.
For a disposable local test, run the following from another terminal.
Choose an empty directory owned by the operator with mode 0700.

```sh
install -m 444 build/rootfs.squashfs /srv/bonsai/root.squashfs
vm-freezer /run/bonsai/source.sock start "$(realpath build/kernel)" /srv/bonsai/root.squashfs
```

On x86_64 use `build/vmlinux` for the kernel in this example. The
controller sets one vCPU, 128 MiB RAM, a read-only root and the
`ttyS0` recovery console. The ARM64 image includes the Open Firmware
8250 driver for Firecracker's [serial device](https://github.com/firecracker-microvm/firecracker/blob/main/src/vmm/src/arch/aarch64/fdt.rs).
Use a fresh process with no attached NIC or other devices. The API
returns after instance start. Wait for the console prompt before sending
commands. On failure destroy the partially configured process. Protect the
console like a root shell. Only use these developer tests with trusted
credentials-free guests on an isolated machine.

`make verify-firecracker` requires a native Linux ARM64 or x86_64 host with
read/write access to `/dev/kvm` and Firecracker in PATH. Override
`FIRECRACKER` with a binary path as needed. On ARM64 hosts without KVM,
use `make verify-firecracker-nested`. This builds an isolated Alpine
initramfs in the builder, caching signed `linux-virt` and `firecracker`
packages in `build/firecracker/packages`. QEMU TCG emulates an ARM CPU
with EL2. The outer Linux host provides KVM to actual Firecracker
processes. It has no NIC, shared workspace or access to host KVM.
The run log is `build/firecracker/nested.log`.

Both paths use [the same test](../../tests/firecracker/run.sh). A source
VM creates a shell variable and workspace file, then two paused clones load
one snapshot and resume. Each checks its inherited shell and file, writes
a distinct value and runs an isolated UID 1000 command. The source resumes
with its original data. A fourth process restores the original snapshot
after all three have made changes. The test owns and cleans up these
processes, FIFOs, sockets, root copy and snapshot files. No network
configuration or tap devices are needed. Emulation timings cannot predict
native KVM latency.

## Branch a running Bonsai guest

Provision one running source and 1–128 fresh Firecracker processes on a
compatible Linux KVM host. Keep all API sockets private. The source must
have booted from the exact canonical absolute path passed as `ROOT`.
Use a read-only SquashFS file with no write permission bits, configured
as the only drive with `is_root_device` and `is_read_only` both true.
Keep the file unchanged from source boot through the last clone's exit.
Every process must see the same backing files at identical absolute paths.
Do not reuse a path for a different inode across jails.

Choose a fresh pair of output names in a protected directory. The following
example assumes the API sockets and immutable image already exist.

```sh
vm-freezer /run/bonsai/source.sock branch /srv/bonsai/root.squashfs \
  /srv/bonsai/run1.state /srv/bonsai/run1.ram \
  /run/bonsai/one.sock /run/bonsai/two.sock
```

The coordinator checks the source configuration, pauses it and creates
one full snapshot. The tmpfs workspace and its overlay changes travel
with RAM. Targets load that same file concurrently in the paused state.
Firecracker gives each guest private copy-on-write memory pages.
Keep the RAM file available and unchanged for the lifetime of every
clone. [Firecracker snapshot storage](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md)

Before resuming the targets, the coordinator checks the root path, drive
ID, CPU count, RAM size, and file metadata. It prints the paused source
and running target sockets as JSON on success. A failed load or check
prevents any resume request. If any resume fails, the client requests
pause on every target and reports failures. A guest may have run briefly.
Inspect all sockets after errors and dispose of partially restored VMs.
Once paused, the source stays paused until explicitly resumed.

Use exclusive control of trusted sockets and files. Metadata checks
cannot authenticate snapshots. Clones inherit guest identities and
in-memory data. Start with a quiescent, credential-free source and
provide a separate isolated network namespace with matching tap names
for each VM. This command leaves device provisioning to the operator.
It rejects extra drives, persistent memory, device passthrough, memory
hotplug and vsock. It requires the Firecracker [configuration and snapshot
APIs](https://github.com/firecracker-microvm/firecracker/blob/main/src/firecracker/swagger/firecracker.yaml).

Run `cargo test -p vm-freezer` for offline protocol tests. The mock
endpoints wait for both load requests before replying and exercise
partial failures, mismatched backing storage and snapshot changes.
