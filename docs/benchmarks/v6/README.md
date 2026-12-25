# Bonsai v6 measurements

Measurements on an Apple M2 with 8 GiB and on a separate x86_64 Linux KVM runner. [Verification extracts](verification.txt) · [Artifact hashes](SHA256SUMS) · [v5 results](../v5/README.md)

## What the timers mean

The strict Mac timer starts before creating a VMM process. The MCP marker indicates that the in-guest listener is published and its job monitor has started. The later `agentos#` prompt is BusyBox running on the privileged recovery console. Only trusted operators should see this console. Neither marker includes an external SDK handshake or a model turn. The isolation and memory checks run after prompt timing. Both markers must arrive in order, the prompt must take less than 100 ms, PID 1 setup must take less than 15 ms and guest memory after a 200 ms settling period must be at most 30 MB.

[Direct HVF](../../direct-hvf.md) boots the same 2,203,648-byte SquashFS as QEMU in a fixed one-vCPU 128 MiB machine. It supports the serial console and the guest MCP socket. It has no host MCP transport, NIC or extra disks. The full QEMU profile still handles external agents, attachments, the desktop and the pressure workload. The direct launcher is 53,008 bytes, compared with 4,739,376 for the small QEMU binary. Both are separate from the guest.

**New installation** means a newly created APFS clone of each signed executable, kernel and root on each direct attempt. The clock includes the first execution of that file, excluding copying, linking and signing. **Installed** still creates a new Linux VM and process each time but reuses the files. No guest snapshots, retries, discarded warm-up boots or host-cache flushes. A reboot of the physical host was not tested. The Linux tests below include file staging in the timer. The platforms, virtual hardware, guest architectures and clocks differ, so cross-host speed ratios would be misleading.

## Booting while another guest works

The strict deadline remains open. This table includes all 600 final attempts, with times in milliseconds and no missing markers. Percentiles use linear interpolation and include slow attempts.

| Profile and competing CPU load | Passed | MCP median | Shell median | Shell p95 | Shell max |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Direct, new installation](final-fresh.jsonl) | 85/100 | 82.65 | 83.66 | 134.81 | 500.73 |
| [Direct, new installation, 128 normal](final-normal.jsonl) | 94/100 | 78.28 | 79.83 | 103.48 | 212.80 |
| [Direct, new installation, 128 utility](final-fresh-burn.jsonl) | 100/100 | 64.36 | 65.26 | 76.75 | 91.48 |
| [Direct, installed](final-direct.jsonl) | 100/100 | 33.97 | 34.98 | 37.10 | 38.92 |
| [Direct, installed, 128 utility](final-burn.jsonl) | 99/100 | 25.60 | 26.55 | 32.38 | 142.84 |
| [QEMU, installed](final-qemu.jsonl) | 95/100 | 43.39 | 44.70 | 94.26 | 310.53 |

The [load generator](../../../tests/benchmarks/sustained.mjs) checked CPU progress for every worker in a separate four-vCPU, 2 GiB QEMU guest across each series. These are busy shell loops at the indicated host priority. The final line in each pressure file verifies that load, separately from the strict gate. A faster loaded sample does not establish that adding load improves performance.

The first new installation took 366.78 ms, including 321.78 ms to the first marker in the launcher. The worst took 500.73 ms, including 462.98 ms to that marker. Even eliminating guest init would leave both over budget. Conversely, the installed utility outlier reached the launcher in under 6 ms. Host startup alone cannot explain every delay. A separate [ten-run Make check](make-direct.jsonl) correctly failed at 7/10. The console test still passed image rejection, RTC, marker ordering, 100 checksummed serial transfers and EOF shutdown.

The fixed kernel measures 8,345,608 bytes, down 833,536 bytes from the 9,179,144-byte general kernel. With the base filesystem the fixed guest totals 10.06 MiB. The installed direct series used a median of 13.93 MiB inside the guest and 40.84 MiB host RSS. Installed QEMU used 12.87 MiB and 54.70 MiB respectively. The RAM disk trades guest memory for simpler hardware.

To repeat on the [direct build](../../direct-hvf.md) with the ordinary QEMU and external MCP prerequisites installed, select the small QEMU binary for the competing VM. A single miss makes the command exit nonzero.

```sh
export QEMU="$PWD/build/qemu-small/qemu-system-aarch64" ACCEL=hvf BOOT_RUNS=100 BONSAI_BOOT_TRACE=1
export BONSAI_HVF="$PWD/build/direct-hvf"
FRESH_INSTALL=1 node tests/benchmarks/boot.mjs > build/new.jsonl
FRESH_INSTALL=1 WORKER_CPUS=4 BULK_QOS=utility node tests/benchmarks/sustained.mjs > build/loaded.jsonl
node tests/benchmarks/report.mjs build/loaded.jsonl
```

Omit `BULK_QOS` for normal priority, omit `FRESH_INSTALL` for installed files and unset `BONSAI_HVF` for QEMU. Run the reporter separately for each file so that loads stay separate.

## Hardware-backed Firecracker

[The final hosted run](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51815216710) tested f96f71e with Firecracker 1.18.0 on Ubuntu 24.04, nested x86_64 KVM, Intel Xeon 6975P-C, four logical CPUs and 15 GiB. It reused the x86 images from b38c0b9. The subsequent Mac RAM-kernel split and desktop changes were outside this run. This is real Linux KVM on a hosted VM. Bare-metal and native ARM64 results remain unknown. [Instructions](../../kvm.md) · [Hashes, diagnostics and checks](kvm-51815216710/verification.txt)

**All 300 shells ran the UID and MCP checks. Zero met the 100 ms deadline.** The workflow failed its latency gate. All 60 separate restore tests verified the original shell variable, workspace data and a new UID 1000 command. Cloning, isolation, source resume and rewinding two checkpoints after the source stopped also passed. The separate diagnostic VM logged PCI probing and a busy VirtIO MMIO region despite booting the expected root. Its console and dmesg overlap, so the printed gaps are not additive.

| Cold profile | MCP median | Shell median | Shell p95 | Shell max | Restored prompt median | Verified restore command median |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Installed](kvm-51815216710/boots.jsonl) | 128.49 | 131.57 | 134.76 | 143.62 | 20.75 | 53.10 |
| [Fresh](kvm-51815216710/fresh.jsonl) | 139.74 | 142.91 | 145.26 | 146.74 | 21.61 | 54.48 |
| [Fresh under pressure](kvm-51815216710/pressure.jsonl) | 175.87 | 179.60 | 188.57 | 212.70 | 23.60 | 59.35 |

All values are milliseconds. Each series starts 100 new cold guests followed by 20 restores from its last guest using the installed VMM. Every cold timer includes copying a fresh disk. Fresh series also copy the VMM and kernel. Under pressure, 128 host loops shared CPUs 1–3 and the foreground process had CPU 0. Every loop advanced at least 450 ms of CPU time. Restore timing includes FIFO setup and a new process. The API acknowledgment alone does not establish guest readiness. Snapshot creation took 113–118 ms and wrote a 128 MiB memory file before each restore series.

### Prior KVM attempts

The [first run](kvm-51811799742.jsonl) was cancelled during restore testing after 100 boots. It reached a median of 631.55 ms to the shell and recorded four restore timeouts. The [second run](kvm-51812327765.jsonl) also timed out on restore. The x86 command line now skips legacy device probes for this fixed MMIO guest, following the [Firecracker demo](https://github.com/firecracker-microvm/firecracker-demo/blob/main/start-firecracker.sh).

[Run 51813551792](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51813551792) ran the revised guest on a Xeon 6975P-C. All 300 cold attempts verified UID 1000 and the in-guest socket, with shell medians of [125.47 ms installed](kvm-51813551792/boots.jsonl), [135.45 ms fresh](kvm-51813551792/fresh.jsonl) and [166.20 ms fresh under load](kvm-51813551792/pressure.jsonl). All missed 100 ms. The [standalone clone and rewind suite](kvm-51813551792/verification.txt) passed but each timed series stalled on its first restore after API success.

[Run 51814916762](https://github.com/vivek-tiwari-vt/bonsai/actions/runs/51814916762) used a private Linux serial FIFO per restore and verified the response to a command. All 40 timed restores after the [installed](kvm-51814916762/boots.jsonl) and [fresh](kvm-51814916762/fresh.jsonl) series passed. [Pressure attempt 19](kvm-51814916762/pressure.jsonl) hit a connection refusal between socket creation and server readiness. The [independent suite](kvm-51814916762/verification.txt) passed. The benchmark now waits for the API server announcement before issuing commands. It never repeats a VM launch to replace a slow sample.

## Development trials and failures

- The v5 QEMU test missed all 30 first-install deadlines. Repeat experiments with [dynamic](trial-dynamic.jsonl) and [static GLib](trial-static.jsonl) QEMU builds missed all ten each. A [small CLI and freshly copied shared library](early-cli.jsonl) missed 20/20 with a median of 211.84 ms. A separate Apple Virtualization.framework experiment with the larger PCI-capable workstation kernel missed [ten fresh](trial-vz-new.jsonl) and [ten installed](trial-vz-repeat.jsonl) attempts. These were discarded implementations.
- The [first 20 direct probes](early-direct-initial.jsonl) rejected Linux's virtual sit0 tunnel. The direct profile now verifies that no physical or virtual hardware NIC is present and that loopback is up. QEMU checks still require eth0. The [next prototype](early-direct-probe.jsonl) passed 22/30 during other builds. A [newly linked launcher](early-newlink.jsonl) reached its first shell at 93.28 ms. All ten launches passed in that series.
- In [100 development installs](early-install.jsonl), three checks timed out. A trace showed the prompt before the MCP marker. The supervisor used to start the shell when the socket appeared, which could happen before the service announced readiness. It now waits for the service to write a readiness file after the announcement. The harness still requires both markers in order.
- With the corrected guest and before trimming unused drivers, [88/100 new installs](early-fresh.jsonl) and [99/100 under continuous load](early-fresh-burn.jsonl) met the deadline. The loaded miss took 111.80 ms, including 79.04 ms to the VMM main marker. Installed runs passed [100/100 alone](early-direct.jsonl) and [100/100 under load](early-burn.jsonl). Those four series had zero missing timings. In the standalone fresh series the slowest launch spent 362.60 ms just reaching the first marker. The measurements cannot identify the responsible host subsystem.

## Desktop isolation

All [five complete cycles](desktop.log) passed on the virtual desktop using the production extension. This series preceded the PID 1 ordering change. The [five final cycles](desktop-release.log) and integrated desktop test passed with the updated guest. The separate disk is 232,452,096 bytes, up 8 KiB. The base root size is unchanged. Files in each catalog application's home are temporary and vanish on exit.

The [catalog supervisor](../../../rootfs/desktop/catalog.c) launches only Foot, Mousepad and NetSurf. Tests checked namespace IDs, device access, console file descriptors, private home and temporary file visibility, zero effective capabilities, seccomp, no-new-privileges, the UID 1002 task ceiling, separate editor control sockets, stale focus rejection and cleanup. The browser could not retrieve the first editor's field. The two editors did not share a field or accessibility bus.

The common Wayland display, including clipboard and input protocols, and the guest kernel remain shared. Custom launchers require separate review. GTK reports Bubblewrap unavailable. The packaged decoder filter and per-application namespace isolation are independent of that helper. See [desktop boundaries](../../../rootfs/desktop/README.md#catalog-and-trust).

## Jobs, transfer and search

During host compilation [54 shell, Python and Node.js batches](stress.jsonl) and [18 offline Codex batches](codex.jsonl) passed on a four-vCPU, 2 GiB guest. Three repetitions per level, up to 128 simultaneous jobs. All 12 attempts to add job 129 were refused and these batches reported no lost events. At 128, the medians to all jobs ready were 326 ms for shell, 1,286 ms for Python, 2,454 ms for Node.js and 2,443 ms for offline Codex app-server RPC. These include interference from the build. No external model turns were run.

A [second series](release-128.jsonl) with the build stopped passed 12/12 batches at 128 and refused job 129 in every batch. No events were reported dropped. Median time to have all 128 ready fell to 152 ms for shell, 756 ms for Python, 1,472 ms for Node.js and 1,340 ms for Codex. This is a configured job cap. These results do not measure live LLM concurrency.

In [three](files-1.jsonl) [separate](files-2.jsonl) [guests](files-3.jsonl) after compilation, each with 8,192 files, median throughput across 768 batches per direction was **16.55 MiB/s write and 21.38 MiB/s read**. These are 3.2% and 5.7% below v5's 17.09 and 22.68 MiB/s on those samples. Transfer code was unchanged. Median filename search took 6.06 ms, literal search over 8 MiB took 54.15 ms and the diff summary took 6.75 ms. A [smaller test during compilation](context.jsonl) ran at 4.41 and 5.01 MiB/s. Results depend on contention.

## Other verification

The ARM64 checks included static linkage, 27 Linux Rust tests, five host broker checks, software boot, persistent volume recovery, audit and grant checks, compact responses, calibration, preview, workstation, attachments, HTTP, the skill gate and emulated Firecracker. A kernel build attempted while its script was being edited failed with a shell syntax error. The [extract](verification.txt) preserves that error. The corrected script rebuilt the regular kernel and the fixed profile. The regular kernel configuration matched the earlier one. Workstation verification used the existing workstation kernel. The offline Codex, Claude Code and Alpine OCI entry points passed on rerun. Wine ran the ARM64 console checks with warnings. Windows x86 is out of scope.
