# Bonsai development

## Current Status

The ARM64 build runs isolated commands, branchable workspaces, a guest MCP service, an opt-in host GET broker, an Aya event recorder, cgroup freezing, read-only model mappings and a detachable semantic Wayland desktop. See [README.md](README.md) for commands and [benchmark results](docs/benchmarks/README.md) for raw data. Treat the console and the MCP bridge as privileged operator endpoints. Keep destructive probes inside disposable VMs and use synthetic credentials.

Local validation used an Apple M2 with 8 GiB RAM, QEMU 11.2.0, HVF and a Podman build environment. These observations apply to this configuration.

| Status | Check and evidence |
| --- | --- |
| PASS | `make check` produced a 1,822,720-byte headless SquashFS and 463,168-byte static agentd. Five guest binaries passed ELF inspection. Ten Rust workspace tests passed. The default software-emulated smoke test passed in 9.52 seconds under load. |
| VARIABLE | A 30-boot comparison reached the shell in 67.32 ms median and 74.93 ms p95. A separate strict five-run suite passed four times. Its slowest prompt took 104.115 ms with MCP ready at 97.338 ms. The fastest and slowest guest memory samples in this five-run set were 14.21 and 14.56 MB. Startup varies under contention. |
| PASS | `verify-branch-rollback` recovered the original 500-file SHA-256 manifest in 3.364 ms including verification. Ten concurrent writers remained isolated. Nine branches were discarded and one promoted. |
| PASS | `verify-zero-trust` passed three host tests, denied 12 synthetic requests and allowed one TLS control. No fixture token appeared in the audited outputs. The BPF probe observed the broker connections. |
| PASS | `verify-mcp` and `verify-external-mcp` observed zero additional cgroup CPU time during freeze. The external SDK measured a 130 µs transition to awake. The bus exposes 23 headless tools plus two when attached. |
| PASS | `verify-models` mapped a 4 MiB fixture from 50 sessions. Summed RSS was 204,800 KiB and proportional memory was 4,050 KiB, subject to per-process rounding. This covers one guest. |
| PASS | `verify-integrated` ran a scripted receipt repair through the visible command bar, five branches, a broker denial and deletion confined to branch three, cgroup log verification, promotion and a semantic result node. The controller is deterministic. One sample contained 228 o200k_base tokens for the structured tree. There was no paired vision measurement. |
| PASS | `verify-desktop` and `verify-compat` exercised Niri nested in Weston, Iced, Foot, Mousepad and a trusted local page in NetSurf. The browser build measured 111,706,112 bytes idle in one run. A semantic request timed out during a concurrent package build and passed on retry. GTK warned about unavailable Bubblewrap image isolation. |
| PASS | 72 stress batches across shell, Python, Node and unmodified ARM64 Codex CLI. The largest batches ran 128 distinct live jobs under the configured cap, rejecting job 129. Codex only initialized app servers and listed threads. No model inference. |
| PARTIAL | Nix launch and Flatpak registration passed in a separate Alpine test. Full Flatpak platform execution, commercial applications and Proton remain unverified. |
| NOT RUN | x86-64, physical DRM and audio hardware, live Firecracker snapshot/restore, cross-VM shared weights and live LLM turns. Firecracker control requests have a mock socket test. |

Keep the many optional runtime packages outside the headless base. Node requires `CONFIG_ADVISE_SYSCALLS=y`. VirtIO controller numbers change with disk order, so use port names. With limited Podman RAM, build the workstation kernel, desktop and large runtime fixtures sequentially.

Next priorities are a repeatable Linux KVM test lane for coordinated disk and memory restores, aggregate memory admission control, a persistent audit sink with event-loss accounting, and semantic inspection of third-party application widgets. Review the broker and event coverage before relying on them for untrusted multi-tenant work.
