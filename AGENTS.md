# Bonsai development

## Current Status

The ARM64 headless prototype boots a custom Linux 6.12.123 kernel with Rust PID 1, BusyBox, SquashFS, session limits and volatile OverlayFS branches. See [README.md](README.md) for the build and console workflow. All destructive test operations belong inside a disposable guest.

The latest local verification used one virtual CPU, 128 MiB guest RAM and QEMU 11.2 with Apple Hypervisor acceleration. These measurements are local observations, not a CI guarantee.

| Result | Evidence |
| --- | --- |
| PASS | `make check` produced a 1,085,440-byte SquashFS image and 397,632-byte static init. All three guest executables passed ELF inspection. |
| PASS | `make smoke` booted with QEMU software emulation and exercised the session assertions. The interactive README walkthrough also passed on HVF. |
| FAIL | `make ACCEL=hvf verify-boot-ram` took 172.880 ms to the shell, above 100 ms. Init took 4.615 ms, guest usage was 9,367,552 bytes and host QEMU RSS was 66,144 KiB. A subsequent guest reached the prompt in 72.244 ms. |
| PASS | `make ACCEL=hvf verify-branch-rollback` restored 500 files in 0.910 ms inside the CLI. Rollback with the SHA-256 manifest check took 3.116 ms between serial markers. Ten concurrent sessions wrote independently. Nine branches were discarded and one was promoted. |
| NOT RUN | x86-64, KVM, Firecracker and workstation testing. |

Next, separate host launch overhead from guest startup in repeated benchmarks while retaining the end-to-end timer. Stabilize the boot gate before adding the egress proxy and kernel event recorder. Keep `verify-zero-trust` failing until real interception and audit tests exist.

The current boot endpoint is the shell. MCP readiness, memory snapshots, freeze and resume, shared model weights, the detachable desktop and app compatibility remain open. Filesystem snapshots cover the workspace only. Never use real credentials in guest fixtures.
