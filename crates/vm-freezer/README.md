# VM and cgroup freezer

The library uses cgroup v2 and waits for the kernel's `frozen` event after
each request. The separate Rust binary is a host client for an existing
Firecracker API socket. It accepts the following forms.

```sh
vm-freezer SOCKET pause
vm-freezer SOCKET resume
vm-freezer SOCKET full STATE MEMORY
vm-freezer SOCKET diff STATE MEMORY
vm-freezer SOCKET restore STATE MEMORY
vm-freezer SOURCE branch ROOT STATE MEMORY TARGET [TARGET ...]
```

Use unique destination paths visible inside the Firecracker process. Snapshot
creation pauses the VM and leaves it paused even on failure. Take the matching
disk checkpoint before resuming. Differential snapshots require dirty-page
tracking. Restore a complete state and memory pair with matching backing
storage into a new idle Firecracker process. Rebase differential layers into
a complete memory file first. This client does not allocate VMs, copy disks
or rebase files. Unit tests use a mock API socket. A real KVM host is needed
for snapshot acceptance.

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
