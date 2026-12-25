# Persistent workspaces

The default workspace uses guest RAM. To preserve work across QEMU launches,
create a private ext4 disk on the host. Use a trusted directory with room for
the entire image, even if it starts sparse. For example, on Apple Silicon:

```sh
make all
tools/workspace-create.sh "$PWD/build/project.img" 512
WORKSPACE_IMAGE="$PWD/build/project.img" make ACCEL=hvf shell
```

The creator accepts a fresh absolute path and a size in MiB (32 to 1048576,
default 512). It uses the local Podman builder without network access. It
never formats an existing disk. Keep this image out of source control.
The example uses an ignored build directory. Move valuable volumes to a
private durable location before cleaning the build.

From the guest console, finish all jobs, save edits, then close the VM:

```sh
cd /
agentd run sh -ec 'echo ready > status'
agentctl checkpoint create working
branch=$(agentctl branch spawn working --count 1)
agentd run --branch "$branch" sh -ec 'echo candidate > status'
agentctl branch list
agentctl sync
```

Launch again with the same volume. Use `agentctl branch list` to recover
the active ID, uncommitted branch IDs and a map of checkpoint labels to
sealed IDs. Commit a chosen branch with `agentctl branch commit ID`, or
restore with `agentctl branch rollback working`. A commit replaces the
active workspace and rollback discards its current edits. Commands run
under a previously opened working directory can still point to old data.
Change directory to `/` before switching.

For MCP, pass `WORKSPACE_IMAGE` as an environment setting to the trusted
`tools/mcp-vm.mjs` process. Call `sys.state.list` with `{}` and confirm
`persistent: true`. After finishing active and frozen jobs, call
`sys.state.sync` with `{}` and wait for `synced: true` before disconnecting.
File writes alone can still be buffered. Both sync commands reject volatile
workspaces. Checkpoint, branch creation, discard, commit and rollback include
a flush. If a sync fails, stop using the disk and investigate storage errors.
A metadata change may already be visible.

## Safety and recovery

- Only attach a trusted, private, local regular file. The volume is unencrypted.
  QEMU requests exclusive file locking. Never share a writable disk across VMs
  or copy it while in use. Close QEMU before taking a backup. Firecracker
  snapshot fan-out with this writable disk is unsupported.
- PID 1 checks the VirtIO serial and disk label, mounts the disk under
  `/run/agentos/layers`, and restores view mounts from the active layer's
  catalog. Guest processes and supervisor sockets are recreated at launch.
  Unprivileged jobs see just the leased workspace. A malformed catalog or
  rejected disk stops boot. There is no automatic reset.
- The immutable `/base` directory remains the bottom layer. Preserve the
  matching base image with each backup. OverlayFS mount options bound
  checkpoint chain depth, and the volume bounds total stored work. A crash
  during retirement may leave unreachable layer directories on disk. Do not
  edit these while running. Back up before offline maintenance.
- The serial probe and SDK test use a new disposable disk, exercise abrupt
  VM termination and validate transport reconnection, exclusive locking,
  whiteouts, checkpoints, pending branches, publication, rollback and refusal
  of a damaged catalog. They do not simulate power loss of the physical host.

```sh
make ACCEL=hvf verify-persistence
```
