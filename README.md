# Bonsai

Bonsai runs agent commands in disposable Linux workspaces. A static Rust init boots a read-only SquashFS image. Commands run as UID 1000 in separate cgroups and private mount, PID, IPC and network namespaces. An operator can checkpoint a workspace, compare competing edits and promote one branch. A detachable Wayland desktop exposes a command bar and window controls through MCP.

**Experimental software. Use a disposable VM with trusted operators.** Both the serial console and the MCP bridge grant operator control. The guest NIC is disconnected. No host directory is mounted in the guest. Workspaces and checkpoints vanish at power-off. Use a separate VM for each trust domain. The developer tools, model data, desktop and test harness are optional.

[Benchmarks and methodology](docs/benchmarks/README.md) · [Verification status](AGENTS.md) · [MCP tools](crates/mcp-sysbus/README.md) · [Desktop](rootfs/desktop/README.md)

## Boot

Use Make and a running Podman installation on ARM64. The first build downloads the toolchain, a checksum-pinned Linux 6.12.123 archive and the Rust eBPF linker. Allow several GB of free space in the Podman machine. Run the large desktop and workstation builds sequentially on small machines. The build uses a named volume called `agent-os-cache` and writes the kernel and root image under `build/`.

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

## Run an MCP client

Use an edition 2024 Rust compiler, Node.js 22 or newer, npm, and host QEMU with matching guest architecture for accelerated checks. On Apple Silicon, set `ACCEL=hvf`. On Linux with hardware virtualization, set `ACCEL=kvm`. To use a custom QEMU executable, export its absolute path as `QEMU`. The optional [small HVF build](tools/build-hvf.sh) requires Apple command line tools, uv, pkg-config, GLib and dtc with static libfdt. Use regular QEMU for the interactive monitor.

```sh
export ACCEL=hvf
make verify-external-mcp
make verify-integrated
```

For a trusted MCP host, set the stdio command to `node` with the absolute path of [tools/mcp-vm.mjs](tools/mcp-vm.mjs) as its only argument. Pass `ACCEL` and, if needed, `QEMU` to the launcher. It starts a fresh VM and relays JSON-RPC over a dedicated VirtIO port. Closing the connection shuts down that VM. A client may also connect inside the trusted guest through `/run/agentos/mcp.sock`.

Start with `sys.state.checkpoint` and `sys.state.branch`. Use `sys.proc.spawn` with an absolute guest program path, a branch ID and an idle timeout. Idle jobs freeze after 500 ms by default. `sys.proc.inspect` reads resource usage and trailing logs. `sys.proc.wake` resumes the job and renews its lease. Complete or stop active sessions before publishing branch state. The default bus permits eight live jobs. Set `MAX_JOBS` between 1 and 128 at VM launch. Reserve enough guest RAM for the aggregate workload. A shared supervisor and per-session limits do not prevent global resource exhaustion.

The [integrated check](tests/external_mcp/workstation.mjs) submits a known coding task through the desktop, tests five branches, checks a simulated egress violation and destructive edits in branch three, then discards it. The winning receipt is rendered as a semantic UI node. A deterministic client handles this task. Connect your own trusted planner for general prompts.

## Choose a runtime

| Target | Contents and launch settings |
| --- | --- |
| `make all` | Headless Linux kernel and `build/rootfs.squashfs` with static Rust services and BusyBox |
| `make kernel high-capacity-image` | Same services with a 2 MiB event ring for busy guests. Set `ROOTFS_IMAGE=build/high-capacity.squashfs` and size guest RAM for the workers |
| `make developer-image` | Python, Node.js, Git and Bash. Set `ROOTFS_IMAGE=build/developer.squashfs GUEST_RAM=256M` on the host launcher |
| `make models-image MODELS_DIR=/absolute/path` | Read-only regular files only. Set `MODELS_IMAGE=build/models.squashfs`. Applications can share the guest page cache through read-only mappings in `/models` |
| `make desktop-image` | Detached Niri, Iced and Wayland apps. Set `DESKTOP_IMAGE=build/desktop.squashfs GUEST_RAM=768M` |
| `make workstation` | Adds a Linux 6.18.71 kernel with graphics, audio, input and NTSYNC. Select it with `KERNEL=build/workstation-kernel` |

Launch a desktop session with the exported image settings and `make ACCEL=hvf shell`. At the guest console run `DESKTOP_BACKEND=virtual agentctl mode set headful`. Use `agentctl mode set headless` to detach. The default VM has a virtual display accessible by MCP. See [desktop operation](rootfs/desktop/README.md) and [branch-local app installation](rootfs/desktop/compat/README.md). The headless and desktop images stay separate. The virtual desktop test reported that GTK image decoding ran without Bubblewrap isolation. Limit it to trusted local content. Local model files are shared within a VM. Cross-VM DAX sharing and a bundled inference engine are outside this implementation.

## Trust and audit

- The guest loads Aya programs before starting MCP. IPv4 and IPv6 connect and UDP send hooks deny direct egress for session UID 1000. The supervisor also creates a private network namespace for each turn.
- The [host broker](crates/secret-proxy/README.md) accepts an opaque handle for one exact HTTPS GET destination. Access requires an explicit grant. Secrets enter the host broker through stdin. There is no transparent proxy for arbitrary clients. The approved upstream must be trusted with the credential and its entire response.
- The recorder captures selected exec, fork, open, unlink and connect events by cgroup in a root-only JSONL log. Two rotating files are limited to roughly 2 MiB each. Records describe attempted operations. Check `guest_dropped_events` in `sys.flight.logs` for ring buffer loss. Paths can be truncated. This is diagnostic evidence with no guarantee of complete DNS or file coverage, remote durability or protection against a compromised guest kernel.
- `agentd run --desktop` starts a private app session. Only opt into `--wayland` for trusted GUI programs. Sharing a display grants additional access. Never expose the operator's MCP channel to those programs.

## Verify

Run the commands below with the selected host accelerator exported. `make verify` groups the core gates, through the desktop and integrated tests. Run the workstation kernel, optional harness and load tests separately. `make smoke` with the default software backend uses Podman and has no hardware speed requirement.

| Command | Coverage |
| --- | --- |
| `make check` | Formatting, image and init size, static ELF inspection |
| `make verify-boot-ram BOOT_RUNS=5` | Host launch through MCP and prompt, 100 ms shell gate, <15 ms init, ≤30 MB headless guest usage, host RSS |
| `make verify-boot-series BOOT_RUNS=100` | One fresh VM per attempt, strict time and memory checks, all samples in `build/boots.jsonl`. Any miss fails the series |
| `make verify-prepared-boots BOOT_RUNS=100` | Same checks after a one-time `make prepare-host` that records QEMU, acceleration and image hashes. Saves separate `build/host-profile.json` and `build/boots-prepared.jsonl` |
| `make verify-branch-rollback` | 500-file destructive recovery and SHA-256 comparison under 20 ms, ten writers, byte diff and promotion |
| `make verify-zero-trust` | Host unit tests, local TLS fixture, 12 denials, allowed request, kernel events, output canary check |
| `make verify-mcp verify-external-mcp` | Guest control socket, SDK bridge, file tools, branch jobs, cgroup freeze and wake |
| `make verify-models` | Linux smaps accounting for 50 sessions mapping a read-only fixture |
| `make verify-desktop verify-compat verify-workstation` | Semantic UI, Wayland apps, app rollback and workstation boot |
| `make verify-wine` | ARM64 workstation, separate Wine disk, Windows command interpreter and prefix rollback. Allow several GB for building and 2 GiB for the VM |
| `make verify-oci` | Run a pinned Alpine ARM64 OCI layer in a branch, verify UID, capabilities and rollback. Uses the cached Podman image |
| `make verify-claude` | Offline ARM64 Claude Code CLI check with the developer image |
| `make verify-integrated` | Desktop request through branch promotion, including one simulated credential attack |
| `make verify-codex stress-codex` | ARM64 standalone Codex CLI and offline app-server concurrency using the high-capacity image |
| `make benchmark stress` | Same-kernel image comparisons, cold and warm command latency and multi-worker load |

Destructive probes are for disposable guests only. The verification tasks use synthetic credentials and local programs. See [current results and open work](AGENTS.md) before using any benchmark as a release gate. The [Firecracker client](crates/vm-freezer/README.md) is a separate host tool for a compatible Linux KVM environment.

For a dedicated ARM64 runner with the optional dependencies installed, use
`make ACCEL=hvf acceptance` or set `ACCEL=kvm` on Linux. This runs the
available guest, toolchain, compatibility and load checks sequentially and
finishes with the strict boot series. Use a clean build directory for the
first run. This target requires Podman, Rust with rust-lld, clang, OpenSSL,
Node.js, npm and accelerated QEMU. It downloads large public packages and
writes raw samples under `build/`. It does not use provider credentials.
See the [Windows test](rootfs/desktop/compat/README.md#verify-windows-command-line-compatibility)
for the scope of the Wine check.
