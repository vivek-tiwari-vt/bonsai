# Bonsai Agent OS | Feature and benchmark catalog

For current ARM64 CPU admission, base size and loaded launch measurements, see the [v13 verification report](benchmarks/v13/README.md). The catalog below describes v12.

**v12 · 25 December 2026 · [Measured repository revision](https://github.com/vivek-tiwari-vt/bonsai/commit/a9e596047aad13c615a5779003e0596dadd605c9927d6ce4a5b3ed54485a9a0b)**

Bonsai runs coding agents in small Linux VMs. A trusted operator can allocate compute per job, compare edits in parallel workspaces, approve a result and retain an audit trail. It boots headless. A desktop, developer tools, models and persistent storage are optional.

[Feature inventory](#feature-inventory) · [Tool directory](#tool-directory) · [Boot](#boot-and-memory) · [Firecracker](#firecracker) · [Agent capacity](#agent-capacity) · [Scheduling](#scheduling) · [Commands and data](#commands-and-data) · [Inference](#inference) · [Desktop and recovery](#desktop-recovery-and-security) · [Size](#size-and-compression) · [Limits](#open-targets-and-evidence)

| Question | Measured answer |
| --- | --- |
| How small is it? | 1.71 MiB ARM root filesystem. The root, direct ARM kernel and launcher together take 9.51 MiB. |
| Does it boot within 100 ms every time? | No. Under 128 busy workers, default fresh installs passed 180/200 total. With the launcher installed and both images replaced, 299/300 passed. |
| How many jobs ran at once? | 512 shell jobs, or 128 Python, Node or offline Codex jobs in separate tests. The default limit is eight. |
| How many model generations ran at once? | Two on a host-local Qwen2.5-Coder 0.5B instance. The 128 inference requests ran in four batches. |
| Is it ready for mutually untrusted tenants? | Treat it as experimental. Keep privileged interfaces private and use separate VMs for separate trust domains. |

## Feature inventory

### Kernel, images and VM lifecycle

- **Minimal Linux guest.** The base uses Linux 6.12.123, a static Rust `agentd` at PID 1, BusyBox, a read-only SquashFS root, cgroup v2, OverlayFS and a writable workspace. Headless services share static code through hard links. The kernel starts the recorder before serving MCP.
- **Runtime choices.** QEMU supports software emulation, Apple Hypervisor acceleration and Linux KVM. The [direct Apple Silicon launcher](direct-hvf.md) provides a fixed one-vCPU, 128 MiB guest, fresh RAM, a serial console and an in-guest MCP socket. The small QEMU build supports the external agent bridge. The HVF loader prepares both images and the device tree while setting up the VM and interrupts.
- **Optional images.** A high-capacity recorder uses a 2 MiB ring. The developer image adds Python, Node.js, Git and Bash. Separate read-only disks supply models, dependencies and desktop applications. The workstation kernel adds graphics, input, audio and NTSYNC support. See [runtime combinations](../README.md#choose-a-runtime).
- **Boot controls.** A private serial shell is available for recovery. The external MCP boot path skips that privileged shell. Guest-init, MCP, bridge and shell markers distinguish readiness stages. The test suite also measures process entry, staging, guest RAM, host RSS and total time. Mac installations can use APFS clones or a conventional executable copy. Bulk VM priority can be default, utility or background.
- **Firecracker.** The [host controller](../crates/vm-freezer/README.md) starts, profiles, pauses and resumes VMs. It supports full and differential snapshots, restored copies, parallel clones and a [timeline](timeline.md) that rewinds process memory, devices and volatile workspaces into a fresh VMM. Use a read-only disk for cloning. The RAM-root experiment has a 4 MiB image ceiling. Whole-core reservation is an opt-in Linux pressure profile.

### Processes and resources

- **Job supervision.** Run foreground commands, start services, inspect status and resource use, retrieve trailing stdout and stderr, freeze, wake or terminate a process tree. Long synchronous calls can continue as services. Default idle freeze is 500 ms. Inspection leaves sleeping jobs frozen.
- **Per-agent budgets.** One independently launched job owns one cgroup, including descendants. [Live adjustments](scheduling.md) require both the managed job ID and current guest PID. Limits default to 500 millicores, CPU weight 100, 64 tasks and up to 64 MiB. RAM and task caps are set at launch. CPU ceilings and weights can change live or be locked for the job lifetime. Arbitrary host PIDs are outside this interface.
- **Adaptive CPU scheduling.** [Reservations](scheduler.md) protect capacity in the managed quota pool. Demand sampling, weighted borrowing, per-job ceilings, group rebalance and bounded model waits let jobs return idle capacity. Fixed locks and adaptive borrowing are mutually exclusive. Host scheduling can still delay a job.
- **Memory admission.** A default 8 MiB request is separate from the hard cap. Admission counts reservations, live memory use and system headroom. Frozen jobs retain reservations. Opt-in profiles estimate future requests from recent peaks. Explicit budgets take priority.
- **Runaway-job controls.** Wall time, total output and repeated identical lines can trip a freeze. The operator must acknowledge a trip to restart the budget. Monitoring is sampled, so small overruns are possible.

### Files, context and collaboration

- **Workspace branching.** Create sealed checkpoints, fork writable views, list active and pending versions, compare bytes or path-and-size summaries, discard losing branches, promote one or roll back. Publishing switches the active view atomically. Open handles can retain an old view. Diffs omit empty directories and metadata-only edits.
- **Persistence.** Attach a private [ext4 workspace volume](../tests/persistence/README.md), explicitly sync it, recover checkpoints and pending branches after restart, enforce exclusive use and refuse corrupt storage. Ordinary disposable guests lose their workspace at shutdown.
- **File operations.** Read, page through larger text files, write, patch a JSON Pointer node, transfer up to 64 small text files per request and compare branch changes. Per-file writes use atomic replacement. Use a branch to roll back a partially completed batch. The [pipeline helper](../tools/transfer.mjs) can overlap independent operations.
- **Search.** [Live context search](context.md) supports filename filters, case-sensitive literals, directories, excerpts, byte columns, pagination and optional hidden entries. Exact-word lookup can index 64 selected files. A separate incremental index uses three-byte sequence filters and inotify watches, then verifies candidate content. Live scans cover up to 16,384 entries and 64 MiB, with 1 MiB per searchable text file. Symlinks, binary files and inaccessible paths have limits. Use live scans if changes may bypass watches.
- **Shared context.** The operator can explicitly grant a [sealed memory object](sharing.md) to selected jobs, with independent read offsets. Each connection supports eight objects up to 32 KiB apiece. Release blocks future attachments. Existing readers retain their copies.
- **Prefetch.** An opt-in host helper learns transitions between approved tools and preloads pages for one likely executable and up to seven libraries. It records no arguments or model content and does not execute the prediction.
- **Dependencies and packages.** Reuse digest-checked, read-only dependency images. Attach or detach up to 16 existing branch-local tool directories for future jobs. The image packer excludes unsafe entries. Interpreters can still run readable scripts. See [cache and skill checks](dependency-cache.md).

### Agent workflows and models

- **Review and handoff.** [Local checks](../README.md#check-a-proposed-change-locally) run on copies of selected files. Receipts include exit status, hashes, bounded output, changes and recorder loss. A reduced handoff omits source bodies and output. A recipient can verify the expected runtime and input digest before launching.
- **Compare fixes.** [Selection](../tools/select.mjs) runs host-owned checks against isolated candidates, can require a reproducible baseline regression, rejects protected test edits and can return no winner. [Speculative operations](workflows.md) can be prepared on separate branches for an operator to approve or discard.
- **Test ordering and task memory.** Observed file opens can prioritize related tests. All tests still run, with fallback to original order when traces or inputs are unreliable. Save and resume a goal, decisions, test results and next step against a persistent checkpoint and runtime digest.
- **Model access.** The optional host [inference server](inference.md) supports local Ollama generation, token and latency reporting, bounded queues, per-agent priorities, concurrency, token and simulated spend budgets, and checks against reported GPU allocation. Waiting jobs can temporarily return borrowed CPU. Accounting is process-local. The controller does not partition GPU hardware.
- **Reuse.** A host controller can share non-sensitive context, join identical requests and cache complete replies. A separate llama.cpp mode can reuse prompt-prefix tokens across questions. The Ollama-specific GPU policy is unavailable in that mode. Guest processes can also share read-only mapped model files through the same guest page cache.
- **Compatibility checks.** The repository exercises the offline ARM64 Codex app server, Claude Code CLI, developer tools and a pinned Alpine OCI layer in a branch. The [optional app launcher](../rootfs/desktop/compat/README.md) has adapters for native programs, extract-and-run AppImage, local Flatpak, Nix store paths, Wine and Proton. Adapters need matching runtimes. Windows x86 was dropped from scope. v12 did not requalify Wine.

### Desktop, isolation and auditing

- **Attachable UI.** [Niri, Wayland and the Iced shell](../rootfs/desktop/README.md) can use a virtual display or a configured physical seat. The virtual path uses software rendering. The catalog provides Foot, Mousepad and NetSurf GTK. Users can launch and focus apps, control windows and layout, submit a task and display results. Detachment shuts down the desktop group and unmounts the extension.
- **Semantic interaction.** AccessKit-based controls expose node IDs, labels, values, selection and task requests through full or compact trees. Click, set text and submit actions work through MCP. Focused text editing is scoped to the supported GTK editor. The integrated demo uses a deterministic client. General tasks require a planner. [View the captured desktop](bonsai-desktop.png).
- **Job isolation.** Commands run as UID 1000 with private mount, PID, IPC and network namespaces, per-tree cgroups, a restricted environment, descriptor cleanup, syscall filtering and path checks. A private operator controls the console, MCP and grants. The guest kernel remains shared.
- **Network and secrets.** Direct egress is restricted by network namespaces and eBPF IPv4/IPv6 hooks. A [host broker](permissions.md) accepts opaque handles, previews a specific HTTPS GET and enforces explicit approval, expiry, one use and a response limit. The default preview uses 300 seconds and 65,536 bytes. Trust the approved upstream and review its response.
- **Flight recorder.** Aya eBPF probes record selected exec, fork, open, unlink and connect attempts with cgroup identity. Recent events support filtering. The guest rotates bounded logs and reports dropped events. Optional [host audit export](audit.md) drains events into a private file and verifies counts and a SHA-256 receipt. This is partial diagnostic coverage.
- **Desktop isolation.** The catalog supervisor isolates application homes, temporary files, devices and namespaces. Session and image-decoder guards add syscall restrictions. The display and kernel remain shared. GTK reported unavailable Bubblewrap sandboxing for Glycin. Keep desktop content trusted.
- **Supply chain.** Optional NVIDIA SkillSpector scans a frozen skill copy in an offline, restricted container before packing. A clean static report cannot guarantee safety. Anthropic sandbox-runtime and Cloudflare security-audit-skill were [evaluated separately](developer-research.md#security-integrations-tested-or-reviewed). They are outside the guest enforcement path.

## Tool directory

[Guest MCP registration](../crates/mcp-sysbus/src/tools.rs) exposes **33 headless tools**, plus two while the UI socket exists. The [host model server](../tools/inference.mjs) adds up to three more. Prefix each suffix below with its group and a dot.

| Group | Count | Suffixes |
| --- | ---: | --- |
| `sys.proc` | 11 | run, spawn, list, inspect, memory, resources, rebalance, wait_model, freeze, wake, stop |
| `sys.state` | 8 | list, sync, checkpoint, branch, diff, commit, discard, rollback |
| `sys.fs` | 7 | read, write, transfer, context, patch, index, search |
| `sys.mem` | 2 | publish, release |
| `sys.pkg` | 3 | list, attach, detach |
| `sys.mode` | 1 | set |
| `sys.flight` | 1 | logs |
| `sys.ui` | 2 | get_tree, act |
| `sys.ai` | Up to 3 | generate, budget when policy is enabled, context when caching is enabled |

The [guest bus](../crates/mcp-sysbus/README.md) accepts eight concurrent clients and 64 KiB requests. Calls on one connection are sequential. The root-only guest socket, stdio relay and VirtIO bridge grant operator access. The direct Node SDK uses an inherited socket for disposable headless guests. Use the regular bridge for persistent volumes, desktop and model disks, external audit or broker access.

| Operator interface | Available actions |
| --- | --- |
| `agentd` | Init, service supervision and isolated command execution, including branch and desktop sessions |
| `agentctl` | Checkpoint creation, branch list/spawn/diff/commit/discard/rollback, sync, mode switching and broker fetch |
| `vm-freezer` | start, start-profile, start-ram, pause, resume, full, diff, restore, branch, checkpoint, rewind, timeline |
| `secret-proxy` | Preview, approve and enforce broker grants |
| [Host tools](../tools/) | VM bridge, direct SDK, cache packing, transfer windows, inference, selection, check receipts, prefetch, workflows, image builders and workspace creation |

## Boot and memory

All figures below summarize existing results. The timing suites were not rerun for this catalog. Unless noted, **triples mean median / p95 / worst**. The grouped tables pool individual trials from the named series, including deadline misses. [The release report](benchmarks/v12/README.md) also shows each series separately.

The Mac tests used Apple M2, 8 GiB, macOS 27.2.1, ARM64 Linux 6.12.123, one vCPU and 128 MiB for each measured boot. Loaded trials ran alongside 128 active jobs in a separate four-vCPU VM. All 14 sustained series checked forward CPU progress. Ordinary copy changes how the launcher is copied. Utility and background change the competing VM’s priority.

**Shell** starts before VMM creation and ends at the private console after MCP readiness. **Total** includes starting the test process, staging and delivering the readiness signal. Both exclude a later memory check. Init measures PID 1 setup within Linux. New files may share cached pages. A new installation here does not simulate downloading, signing or rebooting the host.

| Profile | Shell <100 ms | Shell, ms | Total <100 ms | Total, ms | Init p50, ms | Used p50, MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Just rebuilt, five samples](benchmarks/v12/first.jsonl) | 4/5 | 83.80 / 130.37 / 138.21 | 3/5 | 88.71 / 448.33 / 534.71 | 0.254 | 12.80 |
| [QEMU installed](benchmarks/v12/qemu.jsonl) | 99/100 | 37.31 / 42.10 / 169.43 | 99/100 | 40.38 / 45.66 / 172.76 | 0.224 | 12.22 |
| [QEMU fresh, loaded](benchmarks/v12/qloaded.jsonl) | 0/100 | 170.03 / 296.55 / 610.00 | 0/100 | 175.28 / 300.11 / 615.33 | 0.455 | 12.03 |
| [Direct installed](benchmarks/v12/installed.jsonl) | 99/100 | 30.84 / 34.21 / 108.90 | 99/100 | 35.42 / 41.16 / 111.71 | 0.242 | 12.81 |
| [Direct fresh, idle](benchmarks/v12/fresh.jsonl) | 90/100 | 82.19 / 117.01 / 255.42 | 88/100 | 87.11 / 121.17 / 259.14 | 0.258 | 12.82 |
| [Direct fresh, loaded](benchmarks/v12/loaded.jsonl) · [2](benchmarks/v12/repeat.jsonl) | 182/200 | 75.14 / 128.80 / 240.88 | 180/200 | 80.00 / 134.26 / 246.19 | 0.271 | 12.81 |
| [New ordinary copy, loaded](benchmarks/v12/ordinary.jsonl) · [2](benchmarks/v12/ordinary2.jsonl) | 192/200 | 74.55 / 97.75 / 280.06 | 185/200 | 80.42 / 102.73 / 286.34 | 0.276 | 12.80 |
| [Direct fresh, utility load](benchmarks/v12/utility.jsonl) | 91/100 | 64.14 / 155.95 / 271.25 | 91/100 | 66.94 / 158.53 / 273.80 | 0.214 | 12.82 |
| [Direct fresh, background load](benchmarks/v12/background.jsonl) · [2](benchmarks/v12/background2.jsonl) | 176/200 | 82.69 / 134.63 / 491.24 | 167/200 | 87.37 / 139.88 / 496.44 | 0.265 | 12.82 |
| [Ordinary copy, background load](benchmarks/v12/ordinary-background.jsonl) · [2](benchmarks/v12/ordinary-background2.jsonl) | 182/200 | 82.48 / 109.73 / 670.58 | 176/200 | 88.36 / 115.93 / 674.97 | 0.274 | 12.81 |
| [New root only, loaded](benchmarks/v12/root.jsonl) | 100/100 | 35.01 / 44.27 / 63.78 | 100/100 | 39.85 / 49.41 / 76.74 | 0.244 | 12.81 |
| [New kernel and root, loaded](benchmarks/v12/images.jsonl) · [2](benchmarks/v12/images2.jsonl) · [3](benchmarks/v12/images3.jsonl) | 299/300 | 39.66 / 52.88 / 206.67 | 299/300 | 44.51 / 58.34 / 212.06 | 0.289 | 12.81 |
| [Extra mixed workload check](benchmarks/v12/mixed.jsonl) | 3/3 | 36.88 / 37.35 / 37.41 | 3/3 | 40.08 / 40.60 / 40.66 | 0.223 | 12.22 |

There were 1,700 primary launches, plus five rebuilt-tool trials and three ancillary checks with [mixed workers](benchmarks/v12/mixed-workers.jsonl). The very first rebuilt run took **138.21 ms to shell and 534.71 ms total**. Default fresh launches under load improved from 168/200 total in v11 to 180/200. Seven attempts exceeded 100 ms before entering the VMM's main function. With the launcher installed and both images replaced, one attempt still took 212.06 ms despite reaching main in 6.65 ms.

## Firecracker

[Run 1](benchmarks/v12/kvm-51836352079/verification.txt) and [run 2](benchmarks/v12/kvm-51837605632/verification.txt) used Firecracker 1.18.0 on Intel Xeon 6975P-C GitHub-hosted Ubuntu runners with nested x86_64 KVM. Each row contains 100 independent cold VMs and 20 restores. Cold time includes staging a private root. Fresh profiles also copy the VMM and kernel. Loaded profiles used 128 competing busy loops. A command checks the guest after shell readiness. Restores use saved state and a fresh VMM.

| Run · profile | Cold shell, ms | Init marker p50, ms | Cold command p50, ms | Restored command, ms |
| --- | ---: | ---: | ---: | ---: |
| [1 · boots](benchmarks/v12/kvm-51836352079/boots.jsonl) | 120.32 / 123.26 / 133.00 | 105.72 | 127.70 | 50.17 / 51.37 / 52.13 |
| [1 · fresh](benchmarks/v12/kvm-51836352079/fresh.jsonl) | 128.93 / 131.01 / 132.93 | 114.10 | 136.38 | 50.08 / 51.81 / 51.83 |
| [1 · pressure](benchmarks/v12/kvm-51836352079/pressure.jsonl) | 158.03 / 163.06 / 194.38 | 140.12 | 166.52 | 59.35 / 63.25 / 71.38 |
| [1 · ram-pressure](benchmarks/v12/kvm-51836352079/ram-pressure.jsonl) | 173.43 / 179.46 / 205.77 | 161.21 | 180.60 | 57.25 / 59.81 / 60.33 |
| [2 · boots](benchmarks/v12/kvm-51837605632/boots.jsonl) | 118.63 / 121.30 / 131.43 | 104.13 | 125.90 | 48.47 / 50.10 / 50.86 |
| [2 · fresh](benchmarks/v12/kvm-51837605632/fresh.jsonl) | 126.67 / 129.42 / 130.27 | 112.50 | 134.00 | 49.10 / 51.22 / 51.42 |
| [2 · pressure](benchmarks/v12/kvm-51837605632/pressure.jsonl) | 155.22 / 160.83 / 189.92 | 137.32 | 163.50 | 55.66 / 59.36 / 60.87 |
| [2 · ram-pressure](benchmarks/v12/kvm-51837605632/ram-pressure.jsonl) | 171.00 / 174.24 / 218.47 | 159.03 | 178.06 | 55.77 / 57.37 / 63.78 |
| [2 · core-pressure](benchmarks/v12/kvm-51837605632/core-pressure.jsonl) | 123.78 / 126.49 / 132.31 | 109.99 | 130.54 | 45.81 / 49.55 / 50.12 |

All **900 cold commands** and **180 restored commands** completed. **0/900** cold VMs met 100 ms. Both workflows failed their performance gate. Keeping the foreground CPU's SMT sibling out of the worker pool cut the second runner's loaded median by **20.3%**. Workers had two logical CPUs instead of three. The RAM root was slower on both runners. Both measured machines passed reported host, container and guest CPU checks. [Three other allocations](benchmarks/v12/preflight.txt) were rejected at preflight. Dedicated bare-metal KVM remains unmeasured.

## Agent capacity

Four vCPUs, 2 GiB RAM. Times and memory are medians across independent batches. Guest memory is measured across the whole guest when all jobs are ready. Offline Codex tests initialize the app server, list threads and stop it. No live cloud generation is included.

| Guest workload | Jobs | Passed | Branch, ms | All ready, ms | Guest MiB at ready | Done or stopped, ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [shell](benchmarks/v12/stress.jsonl) | 8 | 3/3 | 0.78 | 37.52 | 32.61 | 123.91 |
| [shell](benchmarks/v12/stress.jsonl) | 16 | 3/3 | 0.99 | 22.81 | 38.00 | 133.49 |
| [shell](benchmarks/v12/stress.jsonl) | 32 | 3/3 | 1.58 | 44.00 | 49.15 | 159.08 |
| [shell](benchmarks/v12/stress.jsonl) | 64 | 3/3 | 2.21 | 55.87 | 72.63 | 160.47 |
| [shell](benchmarks/v12/stress.jsonl) | 96 | 3/3 | 3.30 | 84.24 | 98.50 | 282.21 |
| [shell](benchmarks/v12/stress.jsonl) | 128 | 3/3 | 4.07 | 147.79 | 123.64 | 420.93 |
| [python](benchmarks/v12/stress.jsonl) | 8 | 3/3 | 0.57 | 130.47 | 73.16 | 194.49 |
| [python](benchmarks/v12/stress.jsonl) | 16 | 3/3 | 0.92 | 156.07 | 115.57 | 230.73 |
| [python](benchmarks/v12/stress.jsonl) | 32 | 3/3 | 1.27 | 241.05 | 201.54 | 444.16 |
| [python](benchmarks/v12/stress.jsonl) | 64 | 3/3 | 2.24 | 450.98 | 373.50 | 687.64 |
| [python](benchmarks/v12/stress.jsonl) | 96 | 3/3 | 3.14 | 644.55 | 546.79 | 977.12 |
| [python](benchmarks/v12/stress.jsonl) | 128 | 3/3 | 3.96 | 840.15 | 721.67 | 1287.83 |
| [node](benchmarks/v12/stress.jsonl) | 8 | 3/3 | 0.60 | 411.51 | 123.41 | 500.50 |
| [node](benchmarks/v12/stress.jsonl) | 16 | 3/3 | 0.82 | 445.81 | 213.83 | 525.07 |
| [node](benchmarks/v12/stress.jsonl) | 32 | 3/3 | 1.31 | 564.45 | 394.91 | 687.66 |
| [node](benchmarks/v12/stress.jsonl) | 64 | 3/3 | 2.31 | 856.16 | 758.46 | 1066.88 |
| [node](benchmarks/v12/stress.jsonl) | 96 | 3/3 | 3.07 | 1144.62 | 1120.75 | 1492.53 |
| [node](benchmarks/v12/stress.jsonl) | 128 | 3/3 | 3.96 | 1462.07 | 1487.80 | 1950.22 |
| [codex](benchmarks/v12/stress.jsonl) | 8 | 3/3 | 0.55 | 614.65 | 89.70 | 622.32 |
| [codex](benchmarks/v12/stress.jsonl) | 16 | 3/3 | 0.82 | 569.26 | 146.11 | 582.43 |
| [codex](benchmarks/v12/stress.jsonl) | 32 | 3/3 | 1.41 | 615.07 | 257.28 | 644.27 |
| [codex](benchmarks/v12/stress.jsonl) | 64 | 3/3 | 2.20 | 951.47 | 481.97 | 1012.40 |
| [codex](benchmarks/v12/stress.jsonl) | 96 | 3/3 | 3.12 | 1039.41 | 711.27 | 1205.46 |
| [codex](benchmarks/v12/stress.jsonl) | 128 | 3/3 | 3.91 | 1311.29 | 929.45 | 1461.54 |
| [shell](benchmarks/v12/capacity.jsonl) | 512 | 3/3 | 18.44 | 516.51 | 530.09 | 1896.55 |
| [Shutdown · codex](benchmarks/v12/stop.jsonl) | 96 | 6/6 | 3.12 | 1048.62 | 707.12 | 1135.39 |
| [Shutdown · codex](benchmarks/v12/stop.jsonl) | 128 | 6/6 | 3.99 | 1300.95 | 932.55 | 1475.62 |

**87/87 batches** passed with **7,008 total job instances** and zero reported recorder drops. The 128- and 512-job tests rejected the next job. The largest shell test used the configured ceiling. The 512-job readiness median fell from 961.24 ms in v11 to 516.51 ms in v12. Cross-run timing differences cannot identify the cause by themselves.

## Scheduling

Every request changed 128 live job quotas. Each set of 50 alternated 1,280 and 2,560 millicore pools. Guest time excludes transport and lock acquisition. The scheduler uses nearest-rank summaries.

| Transport | Pause, ms | <5 ms | SDK round trip, ms | Guest only, µs |
| --- | ---: | ---: | ---: | ---: |
| [scheduler](benchmarks/v12/scheduler.jsonl) | 0 | 48/50 | 2.660 / 3.725 / 12.102 | 279 / 631 / 911 |
| [scheduler](benchmarks/v12/scheduler.jsonl) | 100 | 48/50 | 0.851 / 3.075 / 11.686 | 254 / 691 / 797 |
| [direct-scheduler](benchmarks/v12/direct-scheduler.jsonl) | 0 | 49/50 | 2.162 / 3.062 / 6.067 | 133 / 184 / 428 |
| [direct-scheduler](benchmarks/v12/direct-scheduler.jsonl) | 100 | 50/50 | 0.892 / 3.131 / 3.692 | 255 / 526 / 663 |
| [direct-repeat](benchmarks/v12/direct-repeat.jsonl) | 0 | 49/50 | 2.067 / 3.160 / 5.543 | 131 / 251 / 314 |
| [direct-repeat](benchmarks/v12/direct-repeat.jsonl) | 100 | 50/50 | 0.736 / 2.631 / 3.598 | 238 / 525 / 1222 |

The standard transport passed 96/100 round trips under 5 ms. The two direct runs passed 198/200 combined. Guest application time peaked at 1,222 µs. In the reservation check, floors of 200 and 100 millicores rose to effective ceilings of 325 and 475. A separate live quota test measured 150/649 millicores against 150/650 limits and 152/649 after swapping the jobs. Weights of 100/400 delivered 200/799 millicores in contention.

## Commands and data

### Developer commands

[Cold developer guest](benchmarks/v12/latency.jsonl), 256 MiB, 30 trials. Connection took **84.05 / 100.71 / 109.94 ms**, and elapsed time through the first Python command was **125.48 / 152.28 / 170.96 ms**. The latter includes connecting. The guest reported Python 3.14.11, Node 26.15.1 and Git 2.56.1.

Warm times include dispatch, isolated execution and the reply. The separate 30-sample baseline uses the standard transport.

| Profile | Per program | Isolated true, ms | Python, ms | Node, ms |
| --- | ---: | ---: | ---: | ---: |
| [warm](benchmarks/v12/warm.jsonl) | 100 | 0.716 / 0.997 / 9.070 | 9.984 / 10.380 / 21.522 | 22.192 / 27.691 / 196.896 |
| [direct-warm](benchmarks/v12/direct-warm.jsonl) | 100 | 0.702 / 0.978 / 10.546 | 10.178 / 11.912 / 22.384 | 21.841 / 24.866 / 184.524 |
| [latency](benchmarks/v12/latency.jsonl) | 30 | 0.749 / 2.343 / 8.935 | 10.158 / 11.201 / 21.690 | 22.162 / 24.923 / 231.499 |

### Workspace search and small files

The context fixture uses 8,192 files of 1 KiB each. Small batches contain 32 files. Live uses a fresh helper. Reuse enables a guarded worker for transfers. Direct reuse also uses the direct SDK. Indexed search builds its own in-memory index. Single observations are shown once. For literal scans, throughput refers to bytes scanned.

| Operation | Profile | Samples | Elapsed, ms | MiB/s p50 |
| --- | ---: | ---: | ---: | ---: |
| [single-write](benchmarks/v12/live.jsonl) | live | 32 | 0.662 / 0.950 / 3.866 | 1.48 |
| [single-read](benchmarks/v12/live.jsonl) | live | 32 | 0.660 / 0.864 / 0.945 | 1.48 |
| [batch-write](benchmarks/v12/live.jsonl) | live | 256 | 1.457 / 4.710 / 6.081 | 21.45 |
| [batch-read](benchmarks/v12/live.jsonl) | live | 256 | 1.163 / 4.414 / 5.105 | 26.88 |
| [find-file](benchmarks/v12/live.jsonl) | live | 10 | 5.477 / 5.757 / 5.929 | — |
| [literal](benchmarks/v12/live.jsonl) | live | 10 | 49.879 / 56.144 / 56.194 | 160.41 |
| [diff-summary](benchmarks/v12/live.jsonl) | live | 1 | 6.918 | — |
| [single-write](benchmarks/v12/reuse.jsonl) | reuse | 32 | 0.667 / 0.874 / 0.920 | 1.46 |
| [single-read](benchmarks/v12/reuse.jsonl) | reuse | 32 | 0.644 / 0.927 / 1.124 | 1.52 |
| [batch-write](benchmarks/v12/reuse.jsonl) | reuse | 256 | 0.671 / 0.891 / 1.422 | 46.58 |
| [batch-read](benchmarks/v12/reuse.jsonl) | reuse | 256 | 0.524 / 0.618 / 0.812 | 59.63 |
| [find-file](benchmarks/v12/reuse.jsonl) | reuse | 10 | 5.413 / 5.996 / 6.102 | — |
| [literal](benchmarks/v12/reuse.jsonl) | reuse | 10 | 49.022 / 62.429 / 65.637 | 163.20 |
| [diff-summary](benchmarks/v12/reuse.jsonl) | reuse | 1 | 8.777 | — |
| [single-write](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 32 | 0.623 / 0.944 / 1.109 | 1.57 |
| [single-read](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 32 | 0.649 / 3.374 / 3.986 | 1.51 |
| [batch-write](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 256 | 0.672 / 0.842 / 1.485 | 46.49 |
| [batch-read](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 256 | 0.433 / 0.501 / 0.709 | 72.18 |
| [find-file](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 10 | 5.085 / 5.506 / 5.531 | — |
| [literal](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 10 | 47.612 / 52.517 / 54.022 | 168.03 |
| [diff-summary](benchmarks/v12/direct-reuse.jsonl) | direct-reuse | 1 | 7.180 | — |
| [indexed-build](benchmarks/v12/indexed.jsonl) | indexed | 1 | 127.947 | — |
| [indexed-filename](benchmarks/v12/indexed.jsonl) | indexed | 30 | 0.271 / 0.317 / 0.375 | — |
| [indexed-literal](benchmarks/v12/indexed.jsonl) | indexed | 30 | 0.250 / 0.307 / 0.347 | — |
| [indexed-update](benchmarks/v12/indexed.jsonl) | indexed | 30 | 0.293 / 0.361 / 0.406 | — |

### Larger transfers and pipelining

Each larger transfer uses four 30 KiB files, two writes and a combined read. Rates are median payload throughput.

| Transport | Pairs | Write, ms | Read, ms | Write MiB/s | Read MiB/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| [transfer](benchmarks/v12/transfer.jsonl) | 100 | 0.686 / 0.896 / 5.697 | 0.639 / 0.772 / 1.063 | 170.93 | 183.37 |
| [direct-transfer](benchmarks/v12/direct-transfer.jsonl) | 100 | 0.615 / 0.784 / 6.528 | 0.408 / 0.504 / 0.790 | 190.65 | 287.08 |

The separate pipeline test moves 8 MiB per direction across 256 verified 32-file batches. Window is the number of independent requests in flight per guest. Rates are aggregate across the named guests.

| Profile | VMs | Window per VM | Write MiB/s | Read MiB/s |
| --- | ---: | ---: | ---: | ---: |
| [pipeline1](benchmarks/v12/pipeline1.jsonl) | 1 | 1 | 38.52 | 55.88 |
| [pipeline1](benchmarks/v12/pipeline1.jsonl) | 1 | 8 | 47.25 | 70.21 |
| [pipeline4](benchmarks/v12/pipeline4.jsonl) | 4 | 1 | 51.31 | 101.60 |
| [pipeline4](benchmarks/v12/pipeline4.jsonl) | 4 | 8 | 108.45 | 117.98 |
| [direct-pipeline](benchmarks/v12/direct-pipeline.jsonl) | 4 | 1 | 78.35 | 160.62 |
| [direct-pipeline](benchmarks/v12/direct-pipeline.jsonl) | 4 | 8 | 124.35 | 235.58 |

### Paired v11 and v12 comparison

Four blocks alternated the order of the two base images against the same kernel, QEMU and direct SDK. Each image ran in eight VMs, with 2,048 isolated commands and 2,048 verified small-file write/read pairs. This uses a different guest from the developer-command test. [Block 1](benchmarks/v12/paired.jsonl) · [2](benchmarks/v12/reverse.jsonl) · [3](benchmarks/v12/paired2.jsonl) · [4](benchmarks/v12/reverse2.jsonl)

| Median | v11 | v12 | Change |
| --- | ---: | ---: | ---: |
| Isolated true | 0.630 ms | 0.640 ms | 1.6% slower |
| Small-file write | 51.69 MiB/s | 50.72 MiB/s | 1.9% slower |
| Small-file read | 68.37 MiB/s | 71.54 MiB/s | 4.6% faster |

## Inference

[The v12 local run](benchmarks/v12/inference.jsonl) completed 128 requests on Qwen2.5-Coder 0.5B. The four batches reached **87.96 aggregate output tokens/s** at the median. Each batch also refused one deliberately over-budget allocation. The controller reported 805,522,944 bytes of GPU allocation. A separate guest check restored borrowing eligibility from a 20-millicore floor after generation.

| Batch | Requests | Slots | GPU refusals | Wall, s | Tokens/s |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 32 | 2 | 1 | 4.356 | 88.14 |
| 2 | 32 | 2 | 1 | 4.194 | 91.56 |
| 3 | 32 | 2 | 1 | 4.375 | 87.78 |
| 4 | 32 | 2 | 1 | 4.908 | 78.23 |

These [earlier M2 tests](inference.md) used different workloads and remain useful for comparing caching strategies.

| Separate experiment | Result |
| --- | --- |
| [64 output tokens, first after installation](../tests/inference/m2.jsonl) | 24,911.82 ms and 2.57 tokens/s |
| Warm single request | 804.92 ms and 79.51 tokens/s |
| Warm pair | 980.41 ms and 130.56 aggregate tokens/s |
| [Exact response cache](../tests/inference/cache-m2.jsonl) | Two identical concurrent requests joined one generation. The next 100 hits took 0.14 ms median, 3.25 ms p95. |
| [llama.cpp prefix reuse](../tests/inference/kv-m2.jsonl) | Across 12 question pairs, 874 prompt tokens reused, median tokens evaluated 890 → 16, prefill 413.18 → 24.61 ms, generation 436.18 → 49.01 ms. Exact-response caching was off. |

## Desktop, recovery and security

Individual v12 verification observations below come from the local `build/v12/full.log`. The [tracked verification record](benchmarks/v12/verification.txt) summarizes coverage. Single-run values are illustrative.

| Check | Observation |
| --- | --- |
| [500-file destructive rollback](../tests/branch_rollback/probe.sh) | Checkpoint 0.278 ms, rollback 1.030 ms, rollback through hash verification 4.920 ms. Ten branches spawned in 0.511 ms, diff 4.654 ms, commit 0.167 ms. |
| [Persistent workspace](../tests/persistence/README.md) | Three abrupt restarts. Synced edits, pending branches, deletion markers, promotion and rollback survived. Exclusive access and corrupt-disk refusal passed. |
| Memory pressure | A frozen 60 MiB reservation blocked two admissions. Capacity was reclaimed after exit. |
| [Shared model mapping](../tests/models/probe.sh) | 50 readers, 204,800 KiB of summed mappings, 4,050 KiB of proportional memory for the shared fixture. |
| [Desktop integration](../tests/external_mcp/workstation.mjs) | Five branches created in 1.73 ms, all ready by 36.58 ms, 1.73 MiB added, discard 0.494 ms. Branch 3 denied. Tree 261 → 89 tokens. |
| [Semantic display calibration](../tests/desktop/calibration.md) | One synthetic 1,024 × 640 screen. PNG 35,096 bytes. Estimated high-detail image 765 tokens, full tree 285, compact 64. Compact used 91.63% fewer tokens than the image estimate. No model accuracy measurement. |
| [Editor control](../tests/external_mcp/compact.mjs) | 256 → 84 tokens with successful editor readback. Desktop guest use in the attach check was 128.25 MiB. |
| Candidate selection and prefetch | Selection fixture reported winner 3 in 37.97 ms. The approved-file prefetch took 4.36 ms. That measures preload cost only. |
| Audit | 264 records persisted and verified. A deliberate overflow test recorded 1,579 dropped events, separate from normal stress tests. |
| [Earlier breaker and audit tests](benchmarks/v5/README.md#security-and-recovery) | 20 immediate disconnects with 264 verified records each, 256 denied replays, and a 100 ms breaker detected at 115.95 ms median over 20 rounds. |
| [Earlier idle check](benchmarks/v7/README.md) | A locked, frozen job retained its PID and policy for 126 seconds with zero measured CPU delta. |
| Functional coverage | 41 Linux Rust tests and three controller/deadline fixtures passed. The suite also checked security policy, registries, persistence, skills, dependency disks, OCI, desktop controls, ARM emulated Firecracker, rewind and SDK failure handling. |

## Size and compression

The ARM root is **1,789,952 bytes**. The direct kernel is **8,128,520 bytes**, down 217,088 bytes, and the launcher is **53,216 bytes**. The combined 9,971,688 bytes exclude developer tools, desktop, models and writable volumes. The stripped x86 Firecracker kernel alone is 17,678,816 bytes.

### Same-host control guests

Thirty trials per root, same kernel, QEMU, one vCPU and 128 MiB. [Control guests](../tests/benchmarks/baselines.sh) mount core filesystems and run `true`. Bonsai also starts MCP and the recorder and isolates the command. The two simpler guests reached readiness faster. Bonsai's root was 62.3% smaller than the Alpine fixture and 2.32 times the BusyBox size.

| Image | Bytes | Ready, ms | Through command, ms | Guest p50, MiB |
| --- | ---: | ---: | ---: | ---: |
| [busybox](benchmarks/v12/latency.jsonl) | 770,048 | 30.92 / 33.96 / 36.20 | 33.26 / 36.53 / 38.65 | 10.18 |
| [alpine](benchmarks/v12/latency.jsonl) | 4,743,168 | 31.45 / 36.78 / 54.84 | 34.19 / 39.43 / 57.30 | 10.54 |
| [Bonsai root](benchmarks/v12/latency.jsonl) | 1,789,952 | 35.82 / 46.99 / 198.77 | 41.52 / 54.17 / 205.53 | 12.54 |

### SquashFS formats

Thirty launches per format, 150 total. LZ4 HC is the default. It saved 38.8% against uncompressed and 15.1% against standard LZ4. Gzip saved a further 253,952 bytes at a cost of 10.68 ms in median readiness.

| Image | Bytes | Ready, ms | Through command, ms | Guest p50, MiB |
| --- | ---: | ---: | ---: | ---: |
| [codec-raw](benchmarks/v12/compression.jsonl) | 2,924,544 | 34.49 / 44.67 / 123.47 | 40.25 / 49.79 / 129.05 | 12.21 |
| [codec-gzip](benchmarks/v12/compression.jsonl) | 1,536,000 | 46.35 / 51.21 / 55.60 | 52.99 / 58.60 / 61.56 | 12.17 |
| [codec-lz4](benchmarks/v12/compression.jsonl) | 2,109,440 | 35.93 / 42.47 / 44.38 | 41.45 / 48.03 / 50.37 | 12.38 |
| [codec-lz4hc](benchmarks/v12/compression.jsonl) | 1,789,952 | 35.67 / 41.92 / 43.66 | 41.30 / 47.78 / 48.73 | 12.54 |
| [codec-lz4hc64](benchmarks/v12/compression.jsonl) | 1,839,104 | 36.44 / 42.93 / 48.87 | 42.39 / 48.75 / 59.34 | 11.91 |

## Open targets and evidence

| Target | Status |
| --- | --- |
| ARM root under 2 MiB | Passed |
| Every fresh launch under load below 100 ms | Missed on direct HVF, QEMU and nested Firecracker |
| Installed QEMU median shell under 30 ms | Missed at 37.31 ms |
| Every 128-job budget update below 5 ms | Missed on six of 300 round trips |
| Isolated developer command below 0.5 ms | Missed on standard and direct transports |
| Single-client small-file transfers above 100 MiB/s | Missed. Larger transfers passed in both directions. |
| Dedicated hardware results | No bare-metal KVM result. Emulation is a functional check. |
| Desktop trust boundary | Shared compositor and kernel, with a Glycin warning at v12. See the [subsequent security checks](security-best-practices-report.md). |

[Reproduction instructions](benchmarks/v12/README.md#reproduction) · [Image hashes](benchmarks/v12/SHA256SUMS) · [Run 1 targets](benchmarks/v12/targets.txt) · [Run 2 targets](benchmarks/v12/targets-core.txt) · [Verification](benchmarks/v12/verification.txt)

Earlier reports preserve additional experiments, older builds and their original test conditions. Compare like-for-like workloads and timers.

[Original report](benchmarks/README.md) · [v2](benchmarks/v2/README.md) · [v3](benchmarks/v3/README.md) · [v4](benchmarks/v4/README.md) · [v5](benchmarks/v5/README.md) · [v6](benchmarks/v6/README.md) · [v7](benchmarks/v7/README.md) · [v8](benchmarks/v8/README.md) · [v9](benchmarks/v9/README.md) · [v10](benchmarks/v10/README.md) · [v11](benchmarks/v11/README.md) · [v12](benchmarks/v12/README.md) · [v11 first pass](benchmarks/v11/initial/README.md)
