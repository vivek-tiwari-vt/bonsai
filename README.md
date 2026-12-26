# Bonsai

Development and integration happen on [`dev`](https://github.com/vivek-tiwari-vt/bonsai/tree/dev). Use `main` for releases. See the [latest cold boot results](docs/benchmarks/v14/README.md).

Bonsai runs agent commands in disposable Linux workspaces. A static Rust init boots a read-only SquashFS image. Commands run as UID 1000 in separate cgroups and private mount, PID, IPC and network namespaces. An operator can checkpoint a workspace, compare competing edits and promote one branch. A detachable Wayland desktop exposes a command bar and window controls through MCP.

**Experimental software. Use a disposable VM with trusted operators.** Both the serial console and the MCP bridge grant operator control. The ARM launchers omit the network adapter. The x86 QEMU adapter is disconnected. No host directory is mounted in the guest. Workspaces and checkpoints vanish at power-off unless you attach a private workspace disk. Use a separate VM for each trust domain. The developer tools, model data, desktop and test harness are optional.

[ARM64 and load tests](docs/benchmarks/v13/README.md) · [Earlier benchmarks](docs/benchmarks/v12/README.md) · [Security checks and limits](docs/security-best-practices-report.md) · [Verification status](AGENTS.md) · [MCP tools](crates/mcp-sysbus/README.md) · [Desktop](rootfs/desktop/README.md) · [Developer research and open-source choices](docs/developer-research.md)

## Work with multiple agents

- [Reserve CPU and redistribute spare capacity](docs/scheduler.md) across processes, including during model calls. [Budget local inference](docs/inference.md#budget-inference-by-agent) by agent, priority, slots, tokens, spend and reported GPU allocation.
- [Grant access to sealed context and preload likely tools](docs/sharing.md). Readers share immutable guest pages. Only the operator can grant new access.
- [Rewind a task](docs/timeline.md) on Firecracker, including live process memory and a volatile workspace.
- [Run related tests first, save a task across reboots or try alternatives in parallel](docs/workflows.md). Promotion requires a trusted choice. All tests still run.
- [Freeze runaway jobs](crates/mcp-sysbus/README.md#stop-runaway-jobs) on elapsed time, output volume or repeated lines.
- [Preview outbound requests](docs/permissions.md) before granting one use of an exact HTTPS destination.
- [Find context](docs/context.md) by filename or literal text, read large files in pages, move 64 small files per request and hand off a summary of changed paths.
- [Select a fix](docs/scheduling.md) against host-owned tests. Use `requireRegression:true` to confirm an original failure twice before evaluating proposals. A workload's recent memory peaks can guide admission.
- [Share dependencies](docs/dependency-cache.md) from a digest-checked read-only disk. Scan imported skills offline before packaging.
- [Share a local model](docs/inference.md) and optionally reuse exact replies. A dedicated llama.cpp engine can reuse a common prompt prefix across different questions within one trusted project.
- [See the desktop](docs/bonsai-desktop.png). Run `make ACCEL=hvf desktop-preview` to reproduce the screenshot of a disposable virtual display. Headless is the default.

Every isolated job inherits a syscall filter and closes extra descriptors on exec except for an explicitly granted sealed context file. PID 1 restricts kernel log and address access, unprivileged BPF and unsafe link operations before starting services. The trusted operator console, broker, editor and model controller have different privileges from jobs. Keep secrets off shared disks and review any output before using it.

## Boot

ARM64 PID 1 checks CPU mitigations before opening the workspace, shell or MCP. Run `make verify-arm-emulated` to check the emulated CPU and store-bypass protection in PID 1 and a worker. Run `make ACCEL=hvf verify-guest-cpu` to check the local guest. The tested Apple Silicon profiles are denied by default. For disposable tests with synthetic inputs only, scope the exception to one command, for example `BONSAI_TRUSTED_FIXTURE=1 make ACCEL=hvf smoke`. Keep it unset for qualification. See [ARM verification and loaded boot measurements](docs/benchmarks/v13/README.md).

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

## Keep a workspace across boots

After building, run `tools/workspace-create.sh "$PWD/build/project.img" 512` once and pass `WORKSPACE_IMAGE="$PWD/build/project.img"` to `make ACCEL=hvf shell` or the MCP bridge on each launch. Use a private location outside the build tree for long-lived work. Finish jobs and run `agentctl sync` or `sys.state.sync` before disconnecting. Reopen with `agentctl branch list` or `sys.state.list`. The [recovery guide](tests/persistence/README.md) explains storage limits and failure handling.

For RAM snapshots and parallel clones, use [Firecracker on ARM64 or x86_64 Linux with KVM](crates/vm-freezer/README.md). Use a read-only root disk and a volatile workspace. Cloning a writable disk into multiple live guests risks corruption.

## Resource limits

[Give each agent a separate CPU budget](docs/scheduling.md#set-a-budget-per-subagent) with `sys.proc.spawn`. Use `sys.proc.list` to find its job ID and guest PID. Change the CPU ceiling or weight live with `sys.proc.resources`. Setting `resources_locked:true` fixes both until exit. Every descendant shares the job's limits.

The default session limits are 64 MiB RAM, 64 tasks and 50 ms CPU time per 100 ms period. The private operator console also supports launch-time limits.

```sh
AGENT_MEMORY_BYTES=33554432 AGENT_PIDS=12 AGENT_CPU_US=30000 AGENT_CPU_WEIGHT=200 agentd run id
```

The supervisor clears the inherited environment, closes standard input for the command, and returns its exit status. The command runs as PID 1 in its own namespace. It must handle signals and reap any children it creates.

## Run an MCP client

With the external MCP port attached, the current guest signals `BONSAI_BRIDGE_READY` and skips the privileged serial shell. Use a separate private console VM for interactive recovery. Rebuild older custom images to get this behavior.

Use an edition 2024 Rust compiler, Node.js 22 or newer, npm, and host QEMU with matching guest architecture for accelerated checks. On Apple Silicon, set `ACCEL=hvf`. On Linux with hardware virtualization, set `ACCEL=kvm`. To use a custom QEMU executable, export its absolute path as `QEMU`. For a disposable shell on Apple Silicon with macOS 15+ and hardware GIC, see the [direct HVF launcher](docs/direct-hvf.md). It boots the same root with a RAM-disk kernel, no NIC and no host MCP bridge. The guest's privileged recovery shell prints `agentos#` on the serial console. The MCP service has its own earlier readiness marker. For desktop use, persistent workspaces and external agent clients, use QEMU.

The optional [small HVF build](tools/build-hvf.sh) requires Apple command line tools, uv, pkg-config, GLib and dtc with static libfdt. Use regular QEMU for the interactive monitor. Keep the signed host VMM installed across image changes. Identical rebuilds preserve it. A new executable can take over 100 ms to start before Linux gets control.

```sh
export ACCEL=hvf
make verify-external-mcp
make verify-integrated
```

For a trusted MCP host, set the stdio command to `node` with the absolute path of [tools/mcp-vm.mjs](tools/mcp-vm.mjs) as its only argument. Pass `ACCEL` and, if needed, `QEMU` to the launcher. It starts a fresh VM and relays JSON-RPC over a dedicated VirtIO port. Closing the connection shuts down that VM. A client may also connect inside the trusted guest through `/run/agentos/mcp.sock`.

Start with `sys.state.checkpoint` and `sys.state.branch`. Use `sys.proc.spawn` with an absolute guest program path, a branch ID and an idle timeout. Idle jobs freeze after 500 ms by default. `sys.proc.inspect` reads resource usage and trailing logs. `sys.proc.wake` resumes the job and renews its lease. Complete or stop active sessions before publishing branch state. The default bus permits eight live jobs. Set `MAX_JOBS` between 1 and 512 at VM launch. Reserve enough guest RAM for the aggregate workload. A shared supervisor and per-session limits do not prevent global resource exhaustion.

For managed jobs, inspect `sys.proc.memory` before scheduling. By default each job reserves 8 MiB with a 64 MiB cap. An explicit `memory_limit_bytes` reserves the full cap unless you set a smaller `memory_request_bytes`. Frozen jobs retain reservations. Admission accounts for available RAM, remaining reservations and system headroom. A smaller request allows overcommit.

On a shared Mac, set `BULK_QOS=utility` in a bulk MCP client's environment to run its VM at utility priority. Use `BULK_QOS=background` for low-priority work that can tolerate delays. To include its controller as well, use `taskpolicy -c utility node tools/mcp-vm.mjs`. Leave the interactive client at normal priority. To measure both together, run `BULK_QOS=utility WORKER_CPUS=4 WORKER_ROUNDS=12 sh tests/benchmarks/pressure.sh` with the developer image and benchmark built. See the [pressure results](docs/benchmarks/v6/README.md#booting-while-another-guest-works) before setting latency targets.

The [integrated check](tests/external_mcp/workstation.mjs) submits a known coding task through the desktop, tests five branches, checks a simulated egress violation and destructive edits in branch three, then discards it. The winning receipt is rendered as a semantic UI node. A deterministic client handles this task. Connect your own trusted planner for general prompts. Try `sys.ui.get_tree` with `{"compact":true}` for a smaller result or `{"widgets":true}` to inspect a supported focused field. See the [paired token measurement](tests/desktop/calibration.md).

## Check a proposed change locally

From the repository root, after `make verify-external-mcp`, run a command on copies of selected files. For example, the following verifies a README edit in a fresh branch and leaves your checkout unchanged.

```sh
node tools/check.mjs README.md -- /bin/sh -ec 'echo verified >> README.md && tail -1 README.md'
```

The command returns the guest exit status and a JSON receipt with input hashes, output tails, bounded change previews and a dropped-event count. The command timeout is 30 seconds (exit 124). Select up to 32 regular UTF-8 files of at most 32 KiB each from a trusted, stable checkout. Use simple relative paths without symlinks or dotfiles. Review the receipt locally as it may contain source text.

### Hand off a check to another agent

Use `--handoff` to omit stdout, stderr and file bodies. The JSON includes paths, input hashes, the runtime configuration, a summary of changed paths and sizes, and a digest of the requested check. For example, run the following from the project root with jq installed.

```sh
node tools/check.mjs --handoff README.md -- /bin/sh -ec 'test -s README.md' >build/handoff.json
digest=$(jq -er .digest build/handoff.json)
node tools/check.mjs --handoff --expect "$digest" README.md -- /bin/sh -ec 'test -s README.md'
```

The second invocation checks the ordered input paths and contents, root and kernel hashes, dependency digest, guest RAM, program and arguments before launching a fresh VM. Supply the approved command yourself. A stale digest stops the launch. `truncated:true` means the change list is partial. Paths and hashes can reveal information. Share only the JSON with a trusted recipient and keep source files and build artifacts stable while running. This check cannot authenticate a sender, preserve in-memory state or guarantee deterministic results.

## Choose a runtime

| Target | Contents and launch settings |
| --- | --- |
| `make all` | Headless Linux kernel and `build/rootfs.squashfs` with static Rust services and BusyBox |
| `make kernel high-capacity-image` | Same services with a 2 MiB event ring for busy guests. Set `ROOTFS_IMAGE=build/high-capacity.squashfs` and size guest RAM for the workers |
| `make developer-image` | Python, Node.js, Git and Bash. Set `ROOTFS_IMAGE=build/developer.squashfs GUEST_RAM=256M` on the host launcher |
| `make models-image MODELS_DIR=/absolute/path` | Read-only regular files only. Set `MODELS_IMAGE=build/models.squashfs`. Applications can share the guest page cache through read-only mappings in `/models` |
| `make desktop-image` | Detached Niri, Iced and Wayland apps. Set `DESKTOP_IMAGE=build/desktop.squashfs GUEST_RAM=768M` |
| `make workstation` | Adds a Linux 6.18.71 kernel with graphics, audio, input and NTSYNC. Select it with `KERNEL=build/workstation-kernel` |

Launch a desktop session with the exported image settings and `make ACCEL=hvf shell`. At the guest console run `DESKTOP_BACKEND=virtual agentctl mode set headful`. Use `agentctl mode set headless` to detach. The default VM has a virtual display accessible by MCP. See [desktop operation](rootfs/desktop/README.md) and [branch-local app installation](rootfs/desktop/compat/README.md). The headless and desktop images stay separate. The [catalog supervisor](rootfs/desktop/catalog.c) gives each packaged app a private home, temporary files, devices, PID, network, IPC and mount namespaces. Files in those homes disappear on exit. Apps share the Wayland display, so keep different trust domains in separate VMs. The compositor and desktop applications inherit a [session filter](rootfs/desktop/session-guard.c). The supervisor pins the semantic socket and the service checks the operator UID. The [packaged image decoders](rootfs/desktop/README.md#image-decoding) require both Landlock and seccomp. GTK can still warn about Bubblewrap. Rebuild the kernel and desktop image together. Keep the desktop on trusted local content. Local model files are shared within a VM. Cross-VM DAX sharing and a bundled inference engine are outside this implementation.

## Trust and audit

- **Use only trusted workloads on the tested Mac.** Both local guest profiles reported incomplete CPU protections. Review [the security results](docs/security-best-practices-report.md) before choosing a host. The guest CPU check is a separate qualification step.
- The guest loads Aya programs before starting MCP. IPv4 and IPv6 connect and UDP send hooks deny direct egress for session UID 1000. The supervisor also creates a private network namespace for each turn.
- The [host broker](crates/secret-proxy/README.md) accepts an opaque handle for one exact HTTPS GET destination. Access requires an explicit grant. Secrets enter the host broker through stdin. There is no transparent proxy for arbitrary clients. The approved upstream must be trusted with the credential and its entire response.
- The recorder captures selected exec, fork, open, unlink and connect events by cgroup in a root-only JSONL log. Two rotating files are limited to roughly 2 MiB each. Records describe attempted operations. Check `guest_dropped_events` in `sys.flight.logs` for ring buffer loss. Paths can be truncated. This is diagnostic evidence with no guarantee of complete DNS or file coverage, remote durability or protection against a compromised guest kernel.
- To retain events after shutdown, set `AUDIT_LOG` to a fresh absolute path in a private host directory. Use the matching guest and bridge. Finish jobs before closing the client. See [durability and verification](docs/audit.md) for the receipt, loss counters and shutdown timeout.
- `agentd run --desktop` starts a private app session. Only opt into `--wayland` for trusted GUI programs. Sharing a display grants additional access. Never expose the operator's MCP channel to those programs.

## Verify

Run the commands below with the selected host accelerator exported. `make verify` groups the core gates, through the desktop and integrated tests. Run the workstation kernel, optional harness and load tests separately. `make smoke` with the default software backend uses Podman and has no hardware speed requirement.

| Command | Coverage |
| --- | --- |
| `make check` | Formatting, image and init size, static ELF inspection |
| `make verify-resources` | Guest PID lookup, per-tree CPU caps, competing weights, live updates and policy locks |
| `make verify-direct-hvf BOOT_RUNS=100` | Build the fixed one-vCPU Apple Silicon profile, launch each VM from three new files and enforce the same shell, isolation and memory checks |
| `make verify-boot-ram BOOT_RUNS=5` | Host launch through MCP and prompt, 100 ms shell gate, <15 ms init, ≤30 MB headless guest usage, host RSS |
| `make verify-boot-series BOOT_RUNS=100` | One fresh VM per attempt, strict time and memory checks, all samples in `build/boots.jsonl`. Any miss fails the series |
| `BOOT_INTERVAL_MS=3000 BOOT_RUNS=10 node tests/benchmarks/boot.mjs` | Same checks with a three-second pause between guests. Run after building `build/bench` |
| `BONSAI_BOOT_TRACE=1 FRESH_INSTALL=1 BOOT_RUNS=30 node tests/benchmarks/boot.mjs` | First launch of each new copy of the signed VMM and root. Requires the updated small HVF build on an APFS Mac. Includes host launch delays |
| `BONSAI_BOOT_TRACE=1 FRESH_INSTALL=guest BOOT_RUNS=30 node tests/benchmarks/boot.mjs` | Reuse the installed VMM and start each guest from a new APFS copy of the root. The shell clock excludes staging. The end-to-end clock includes it |
| `FRESH_INSTALL=images BOOT_RUNS=100 node tests/benchmarks/boot.mjs` | Install fresh kernel and root files on every start while keeping the host executable installed |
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
| `make verify-persistence verify-scheduling verify-audit verify-review` | Abrupt restarts, memory admission, durable log and isolated file checks |
| `make verify-breakers verify-workflows` | Budget trips, explicit wake, test ordering, task handoff and speculative promotion |
| `make verify-context verify-select verify-inference` | File transfer, search, regression checks, selection and a local model server fixture |
| `make verify-cache verify-skills` | Shared dependency mounts and an offline static scanner with pinned dependencies. Initial installation requires downloads |
| `make verify-attachments` | Attach dependencies, model data, desktop, writable workspace and MCP together, then verify recovery |
| `make verify-scheduler verify-shared verify-predict` | Check adaptive CPU controls, sealed grants and file preloading |
| `make verify-indexed verify-transfer` | Measure incremental queries and full-payload file transfer |
| `make stress-capacity` | Run 512 shell workers on four vCPUs with 2 GiB of RAM |
| `make benchmark-compression` | Compare five SquashFS settings on the same files |
| `make verify-kvm-runner` | Firecracker controller fixture. See [native measurements](docs/kvm.md) for hardware requirements |
| `make verify-http` | Node HTTP client through a granted Unix socket and policy denials |
| `make verify-compact verify-calibration` | Compact MCP response and a paired desktop token estimate |
| `make verify-arm-emulated` | Check CPU admission on emulated ARM64 and confirm a worker inherits store-bypass protection after exec |
| `make ACCEL=hvf verify-guest-cpu` | Require guest CPU mitigations. The tested Mac profiles stop before workspace attachment and services. |
| `make verify-firecracker-nested` | Firecracker branch and restore in emulated ARM64 KVM. Use `make verify-firecracker` on [native ARM64 or x86_64 Linux KVM](docs/kvm.md) |
| `make benchmark-firecracker-dedicated` | Check the dedicated Linux host and run 300 boots, 60 restores, guest isolation and rewind. Review [KVM prerequisites](docs/kvm.md#dedicated-machine) |
| `make verify-codex stress-codex` | ARM64 standalone Codex CLI and offline app-server concurrency using the high-capacity image |
| `make benchmark stress` | Same-kernel image comparisons, cold and warm command latency and multi-worker load |
| `BULK_QOS=utility node tests/benchmarks/sustained.mjs` | Run strict boots with 128 continuously busy shell jobs in a second guest. Omit `BULK_QOS` outside macOS |
| `sh tests/benchmarks/pressure.sh` | Run the strict boot gate alongside a separate worker VM. Build the developer image and benchmark binary first. See the [overlap results](docs/benchmarks/v6/README.md#booting-while-another-guest-works) |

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
