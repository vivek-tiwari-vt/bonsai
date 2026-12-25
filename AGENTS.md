# Bonsai development

## Current Status

The ARM64 Linux guest runs a static Rust PID 1, per-job cgroups and namespaces, branchable OverlayFS workspaces, MCP over VirtIO, Aya tracing and an opt-in host broker. A detachable Wayland desktop, developer runtimes, read-only model data and a private workspace volume are optional. Keep the operator console and bridge private. Use fresh test volumes and synthetic credentials for destructive tests.

See the [entry points](README.md), [current report and raw data](docs/benchmarks/v2/README.md), [selected output](docs/benchmarks/v2/verification.txt) and [developer research](docs/developer-research.md). Validation on an Apple M2 with 8 GiB RAM used the small QEMU 11.2.0 HVF build and Podman. Acceptance checks ran in stages. The core `make ACCEL=hvf verify` repeat passed.

| Result | Evidence |
| --- | --- |
| Pass | 2,170,880-byte SquashFS, 528,704-byte static agentd. Five static ELF checks, formatting, 16 Linux workspace tests plus the separately run 128-process test, three desktop tests and three host broker tests. Software-emulated smoke passed. |
| Partial | 310/312 strict fresh boots passed with the optimized launcher. First execution took 348.945 ms and one verification launch took 160.108 ms. Two installed series passed 200/200 at 49.04 ms median, 52.22 ms p95 and 58.57 ms max. Ten spaced launches passed. One interleaved comparison launch took 143.37 ms. No latency guarantee. |
| Pass | 72/72 stress batches through 128 concurrent shell, Python, Node.js and offline Codex app-server jobs. The 129th job was rejected. No reported event losses in these batches. Memory admission charged a frozen job and reclaimed the reservation on stop. Smaller reservations than caps permit overcommit. |
| Pass | A private ext4 workspace recovered across three forced restarts. SDK sync, branch recovery, whiteouts, promotion, rollback, exclusive access, rejection of damaged metadata and simultaneous desktop, model, workspace and MCP attachment passed. Call `sys.state.sync` before closing. |
| Pass | Firecracker 1.18.0 via Linux KVM under emulated ARM64 EL2. Full snapshot, two independent live clones, source resume, UID 1000, preserved shell memory and restoration of the original state passed. Clone only volatile workspaces with a read-only backing disk. |
| Pass | 500-file rollback with SHA-256, freeze and wake, 50 same-VM mappings, five-worker desktop promotion, denial and discard, durable audit stream and loss counter, exact-destination HTTP GET via Unix socket, and isolated local review. No universal egress or tamper-proof logging claim. |
| Pass | Virtual Niri and Weston, GTK field editing and focus rejection, workstation boot, compact UI and paired screenshot estimate. One compact screen measured 64 tokens versus 765 estimated high-detail image tokens. No model calls. |
| Limited | Offline Claude Code 2.1.358, Codex CLI 0.130.0, pinned Alpine OCI, native apps, AppImage, Nix sample and Flatpak registration. Wine 11.21 ran two Windows ARM64 console programs with prefix promotion and rollback. No GUI claim. Windows x86 was dropped from scope. |

Next work is to isolate host and VMM launch stalls on dedicated Apple and native Linux KVM runners, verify native snapshot latency and repeat mixed compiler and browser loads with realistic memory reservations. Live inference, cross-VM model sharing, exhaustive DNS and file telemetry, dynamic LSM policy, general language AST patches, arbitrary app automation, physical GPU and audio, Proton and full Flatpak execution remain unverified or incomplete. Use explicit broker grants and a trusted host. The semantic desktop currently supports Bonsai controls, window management and selected focused editable GTK fields.

Keep optional packages out of the base. Use VirtIO serial names because disk ordering changes. Node requires `CONFIG_ADVISE_SYSCALLS=y`. Build large fixtures serially on low-memory machines. Keep raw measurements, including failed launches, separate from diagnostics and host preparation.
