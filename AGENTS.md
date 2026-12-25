# Bonsai development

## Current Status

The ARM64 build runs isolated commands, branchable workspaces, a guest MCP service, an opt-in host GET broker, an Aya event recorder, cgroup freezing, read-only model mappings and a detachable semantic Wayland desktop. See [README.md](README.md) for commands and [benchmark results](docs/benchmarks/README.md) for raw data. Treat the console and the MCP bridge as privileged operator endpoints. Keep destructive probes inside disposable VMs and use synthetic credentials.

Local validation used an Apple M2 with 8 GiB RAM, QEMU 11.2.0, HVF and a Podman build environment. These observations apply to this configuration.

| Status | Check and evidence |
| --- | --- |
| PASS | `make check` produced a 2,134,016-byte LZ4 headless SquashFS and 463,168-byte static agentd. Five guest binaries passed ELF inspection. Eleven Linux Rust tests passed, one ignored. The standalone branch test exercises ten scenarios. Software-emulated smoke passed in 1.53 s. |
| PASS | Two 100-boot series using `make ACCEL=hvf verify-prepared-boots` passed 200/200. Pooled median 55.04 ms, p95 57.59 ms, max 73.46 ms to prompt. The separate QEMU check and hashing took 27.87 and 52.97 ms inside Node. |
| VARIABLE | A 100-launch direct HVF series passed 99/100. Median shell 54.879 ms, p95 62.012 ms, max 106.523 ms on launch 1. MCP median 50.468 ms. Median idle guest usage 14.40 MB. The interleaved comparison passed 30/30 under 100 ms. See the report for other series and contention. |
| PASS | `verify-branch-rollback` recovered the original 500-file SHA-256 manifest in 4.183 ms including verification. Ten concurrent writers remained isolated. Nine branches were discarded and one promoted. |
| PASS | `verify-zero-trust` passed three host tests, denied 12 synthetic requests and allowed one TLS control. No fixture token appeared in the audited outputs. The BPF probe observed the broker connections with no reported ring loss. Deliberately suspending the consumer produced 1,579 dropped events. |
| PASS | `verify-mcp` and `verify-external-mcp` observed zero additional cgroup CPU time during freeze. The external SDK measured a 57 µs transition to awake. The bus exposes 23 headless tools plus two when attached. |
| PASS | `verify-models` mapped a 4 MiB fixture from 50 sessions. Summed RSS was 204,800 KiB and proportional memory was 4,050 KiB, subject to per-process rounding. This covers one guest. |
| PASS | `verify-integrated` ran a scripted receipt repair through the visible command bar, five branches, a broker denial and deletion confined to branch three, cgroup log verification, promotion and a semantic result node. The controller is deterministic. Five jobs reached readiness in 53.91 ms and added 2.99 MB. The final tree used 259 o200k_base tokens. There was no paired vision measurement. |
| PASS | `verify-desktop` and `verify-compat` exercised Niri nested in Weston, Iced, Foot, Mousepad and a trusted local page in NetSurf. The workstation kernel test measured 134,676,480 bytes idle. A semantic request timed out during a concurrent package build and passed on retry. GTK warned about unavailable Bubblewrap image isolation. |
| PASS | 72 stress batches across shell, Python, Node and unmodified ARM64 Codex CLI. The default ring lost events in 4 Codex batches. All 18 additional high-capacity batches completed with no reported ring loss. The largest batches ran 128 distinct live jobs under the configured cap, rejecting job 129. Codex only initialized app servers and listed threads. No model inference. |
| PASS | Wine 11.21 with the workstation kernel, ARM64 cmd.exe and an independent Win32 file writer. Verified prefix and file promotion and rollback. No GUI coverage. Headless OLE, driver, GnuTLS and display warnings plus a loader retry. |
| PASS | Claude Code 2.1.358 version, help and project MCP configuration through an offline UID 1000 session. A pinned Alpine OCI layer ran an isolated shell workload and passed rollback. |
| PARTIAL | Nix launch and Flatpak registration passed in a separate Alpine test. Full Flatpak platform execution, commercial applications and Proton remain unverified. |
| NOT RUN | x86-64, physical DRM and audio hardware, live Firecracker snapshot/restore, cross-VM shared weights and live LLM turns. Firecracker control requests have mock socket tests covering coordinated restoration and failed resume recovery. |

The [repeat verification](docs/benchmarks/verification.txt) passed the core gates, workstation, OCI, Claude and both Windows console applications. The Wine run used the previously built signed-package disk and the current probe. The complete acceptance target has been exercised in stages on this host.

Use the high-capacity profile for dense Codex workloads. Keep the many optional runtime packages outside the headless base. Node requires `CONFIG_ADVISE_SYSCALLS=y`. VirtIO controller numbers change with disk order, so use port names. With limited Podman RAM, build the workstation kernel, desktop and large runtime fixtures sequentially.

Next priorities are a repeatable Linux KVM test lane for coordinated disk and memory restores, aggregate memory admission control, durable host storage for the audit log and its loss counters, and semantic inspection of third-party application widgets. Review the broker and event coverage before relying on them for untrusted multi-tenant work.
