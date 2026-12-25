# Rewind a running task

A Firecracker checkpoint saves the guest's CPU and device state, process memory,
and the volatile workspace with all its branches. Rewind starts that checkpoint
in a **fresh** Firecracker process. Keep the original VM until the restored
application passes its checks. This lets you compare two attempts and avoids
destroying a good state if the restore fails.

## Capture and restore

Use a trusted, disconnected ARM64 Linux KVM host with `sha256sum`, a compatible
Firecracker build and the [vm-freezer controller](../crates/vm-freezer/README.md).
Follow the controller's `start` instructions to boot a source with one immutable
SquashFS root, volatile workspace and no network interface. Keep the same
absolute paths visible inside the controller and VMM. Set up the source and
target sockets in private directories.

```sh
root=/srv/bonsai/root.squashfs
source_vm=/run/bonsai/source.sock
store=/srv/bonsai/task-42
mkdir -m 700 "$store"

vm-freezer "$source_vm" checkpoint "$root" "$store" before
vm-freezer "$source_vm" resume
# Run more work in the source VM, then capture a second point.
vm-freezer "$source_vm" checkpoint "$root" "$store" after
vm-freezer timeline "$store"

# Start a separate, unconfigured Firecracker with this private API socket first.
vm-freezer /run/bonsai/replay.sock rewind "$root" "$store" before
```

Each checkpoint leaves the source paused. Resume explicitly to continue it.
Choose a unique label of 1–64 ASCII letters, digits, underscores or hyphens.
Listing returns published labels in lexical order and skips private staging
directories. Restore any label independently. Each rewind needs a new socket
and VMM. A successful rewind resumes its target, which inherits the console
state. Do not wait for a second cold-boot prompt. Send a task-specific
readiness check and verify the response.

## Storage and trust

- A full checkpoint for the default machine needs 128 MiB of RAM image plus
  device state and a manifest. Leave room for the next complete checkpoint.
  The controller syncs files, then publishes the directory by atomic rename.
  A failed capture can leave a paused source and a private
  `.pending-LABEL` directory. Check the VMM state before resuming or cleaning
  up staging files. Never overwrite an earlier checkpoint.
- The store must be a canonical, owner-controlled directory with mode 0700.
  Keep its ancestors, immutable root, executable search path and sockets under
  exclusive operator control. The controller checks root, state and RAM hashes
  before loading the target paused. It checks the restored machine layout and
  file identities before requesting resume. Failures require inspecting and
  disposing of the target. A lost resume response can leave a running target.
- Hashes detect accidental changes. Anyone who can rewrite the store can
  replace the manifest too. Only restore operator-created local snapshots.
  Keep each backing file intact for the lifetime of all VMs using it.
  [Firecracker snapshot storage](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md)
- Snapshots can preserve credentials, randomness and process identities.
  Use credential-free tasks within one trust domain. Replaying a task can
  repeat external side effects. This interface excludes writable workspace
  drives, multiple disks, vsock and network interfaces. External services
  and prior host actions stay outside the snapshot.
  [Firecracker clone identity cautions](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/random-for-clones.md)

## Verify

Run `cargo test --locked -p vm-freezer` for local protocol and rejection tests.
Use `make verify-firecracker` on native KVM or `make verify-firecracker-nested`
for the emulated ARM64 test. The latter verifies behavior only. It snapshots
a UID 1000 job blocked on a FIFO twice, changes the source and stops it,
then restores the two labels in reverse order. Each copy must recover the
matching shell variable and workspace contents and complete the pending job
with its own input. Look for `BONSAI_TIMELINE_OK`.
