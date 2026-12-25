# Bonsai

Bonsai is a headless Linux prototype for running agent commands in disposable, branchable workspaces. A static Rust init boots directly from a read-only SquashFS image. Each command runs as UID 1000 with a dedicated cgroup and private mount, PID, IPC and network namespaces.

**Use a disposable VM with trusted inputs.** The serial console is guest root. The virtual NIC has no network peer, and the guest has no host directory mounts. All changes, including checkpoints, disappear at power-off. The prototype has no credential proxy or audit recorder yet.

## Boot

Use Make and a running Podman installation on ARM64. The first build downloads the toolchain and a checksum-pinned Linux 6.12.123 archive. Allow several GB of free space in the Podman machine. The build uses a named volume called `agent-os-cache` and writes the kernel and root image under `build/`.

```sh
make check
make smoke
make shell
```

The default QEMU path uses software emulation in the builder. Press **Ctrl+A**, then **X** to exit QEMU. Exiting the shell alone makes PID 1 start another shell.

## Try a branch

Run these commands in the guest console. The diff reports the bytes inserted into `greeting`. The last two commands verify that rollback removed the file.

```sh
cd /
agentctl checkpoint create clean
branch=$(agentctl branch spawn clean --count 1)
agentd run --branch "$branch" sh -c 'echo hello > greeting'
agentctl branch diff "$branch"
agentctl branch commit "$branch"
cat /workspace/greeting
agentctl branch rollback clean
test ! -e /workspace/greeting && echo restored
```

- A checkpoint label is its snapshot ID. Use letters, digits, underscores and hyphens. Each checkpoint seals the old overlay read-only and makes a fresh writable view active.
- `branch spawn` prints one ID per line. Run commands with `agentd run --branch ID PROGRAM [ARGS...]`. Omit `--branch ID` to use the active workspace. Use `agentctl branch discard ID` to drop an unused branch.
- Commit replaces the active workspace with the selected branch. Rollback replaces it with a new view of a checkpoint. Both discard the previous active view, including unsaved changes. Checkpoint valuable work first.
- Publication uses atomic symlink replacement. Existing working directories and open descriptors keep their old view. Run control commands from `/` and reopen `/workspace` after switching. Finish agent sessions before changing branch metadata.
- Diffs cover regular file contents and symlink targets with UTF-8 names. They omit metadata-only edits and empty directories. Large files and long checkpoint chains are limited by guest memory and OverlayFS mount options.

## Resource limits

The default session limits are 64 MiB RAM, 64 processes and 50 ms CPU time per 100 ms period. Set positive integers on the supervisor command to change them.

```sh
AGENT_MEMORY_BYTES=33554432 AGENT_PIDS=12 AGENT_CPU_US=30000 agentd run id
```

The supervisor clears the inherited environment, closes standard input for the command, and returns its exit status. The command runs as PID 1 in its own namespace. It must handle signals and reap any children it creates.

## Verify

For Apple Silicon install a host Rust compiler with edition 2024 support and QEMU with Hypervisor.framework support. Set `QEMU` to the emulator path if it is outside `PATH`. Use `ACCEL=kvm` on a matching Linux host with KVM access.

```sh
make ACCEL=hvf verify-boot-ram
make ACCEL=hvf verify-branch-rollback
```

| Check | What it measures |
| --- | --- |
| `make check` | Rust formatting, image and init size, ELF interpreter and shared-library checks on all guest executables |
| `make smoke` | Boot, shell commands, base immutability, mounts, network isolation, resource limits and command exit status |
| `make verify-boot-ram` | Host launch to shell prompt within 100 ms, guest init under 15 ms and guest memory use within 30 MB. Host QEMU RSS is reported separately. |
| `make verify-branch-rollback` | 500-file destructive rollback with SHA-256 comparison under 20 ms, ten concurrent writers, byte diff, nine discards, one commit and a second rollback |

Hardware acceleration is important for the timing checks. Boot time varies with host load and QEMU startup. The [current status](AGENTS.md) records measured results and outstanding work. Only ARM64 has been exercised. The x86 kernel settings are experimental.
