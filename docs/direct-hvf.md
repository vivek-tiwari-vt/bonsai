# Direct Hypervisor boot

ARM64 boot now requires [CPU admission](security-best-practices-report.md). On the tested Mac, run functional checks with `BONSAI_TRUSTED_FIXTURE=1 make verify-direct-hvf BOOT_RUNS=100` only with trusted, disposable data. The launcher overlaps vCPU register setup with image validation. Guest RAM stays unmapped until the loader finishes.

The fixed launcher runs a disposable Bonsai shell on Apple Silicon. It needs
macOS 15 or later with hardware GIC support, an SDK exposing the GIC API,
the Xcode command line tools, Node.js for verification and the regular Linux
image builder. Install the Homebrew `dtc` package or set `DTC_PREFIX` to a
prefix containing `include/libfdt.h` and `lib/libfdt.a`. Build from the repository
root. Rebuild locally when changing Apple SDK or library versions.

```sh
make direct-hvf build/bench
make verify-direct-hvf BOOT_RUNS=100
```

The build uses a local ad hoc signature with the Hypervisor entitlement and
[Hardened Runtime](https://developer.apple.com/documentation/security/hardened-runtime).
The loader thread reads and validates both images and prepares the device
tree while the main thread sets up the VM and interrupt controller. The
main thread joins the loader before mapping guest RAM. An
identical rebuild preserves the installed file. The strict test uses APFS
clones of the launcher, kernel and root with new paths on every attempt.
The benchmark clock starts immediately before launching the host process.
The separate `stageMs` value covers directory setup and copying inside the
Rust launcher. It uses Darwin [copyfile](https://github.com/apple-oss-distributions/copyfile/blob/main/copyfile.c)
with exclusive destinations and forced [clones](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/man/man2/clonefile.2).
For a staged direct HVF launch, the installer also requests asynchronous
reads of up to 8 MiB per new file with Darwin `F_RDADVISE`. These requests
are inside the total timer. The launcher still reads and validates both
images, including when the filesystem ignores the advisory request.
Existing files, QEMU and ordinary invocations of `build/direct-hvf` skip this step.
`VMM_COPY=1 FRESH_INSTALL=1` copies only the executable conventionally
and still clones both images. The staging test checks distinct files,
contents, modes, signature validity and rejection of symlinks and existing
destinations. No separate copy process runs in either mode. The
`endToEndMs` clock starts before staging and includes the test runner's
startup and delivery of the shell-ready marker. It excludes the later
memory probe. Compilation and signing are outside these measurements. A new copy can share
cached data. A newly linked executable and a machine starting after power
loss may have different latency. Check the raw attempts in
`build/direct-boots.jsonl`, including any that miss the gate.

To test a kernel and root update with the signed launcher already installed,
use the following command. Every VM begins with fresh RAM. The full installer
case uses `FRESH_INSTALL=1` and clones the executable as well.

```sh
ACCEL=hvf BONSAI_HVF="$PWD/build/direct-hvf" BONSAI_BOOT_TRACE=1 \
  FRESH_INSTALL=images BOOT_RUNS=100 node tests/benchmarks/boot.mjs
```

With `BONSAI_BOOT_TRACE=1`, the launcher and the first statement of the direct
VMM's `main` sample the same monotonic uptime clock. `entryMs` includes process
creation, runtime startup and scheduling. `entryCpuMs` is the new process's
CPU consumption at that point. The two timers have different origins.
`vmmMainMs` includes the host reader's delivery delay and `vmmInitMs`
extends through VM setup. [Apple's guidance on launch time](https://developer.apple.com/documentation/xcode/reducing-your-app-s-launch-time)
describes work before entry into `main`. The marker cannot identify an individual
cause. The local build uses system libraries and links libfdt statically.
For public distribution, follow [Apple's Developer ID and notarization process](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/).
The local timings do not predict the first launch of a downloaded notarized package.

For a persistent executable and a fresh guest, run
`ACCEL=hvf BONSAI_HVF=build/direct-hvf BONSAI_BOOT_TRACE=1 build/bench --strict`.
Use `build/direct-hvf build/ram-kernel build/rootfs.squashfs` to connect a
private operator terminal directly. The shell is root. Keep stdin open until
the command has finished. EOF or a guest shutdown or reset ends the VM and
discards changes.

## Hardware and trust boundaries

* One ARM64 CPU, 128 MiB RAM, Apple GICv3, virtual timer and an 8250 console.
  A minimal PL031 clock supplies current host UTC to Linux at boot. Alarm
  delivery and writing the host clock are unsupported. The device tree gets
  independent random bytes for the kernel RNG and KASLR on every launch.
* Use a trusted, uncompressed ARM64 Linux Image with zero text offset, loaded
  at 1 GiB. The launcher checks the declared memory footprint against the
  device tree 62 MiB above the base. Linux loads the unchanged read-only
  SquashFS from a 4 MiB maximum initial RAM disk into `/dev/ram0`. Both inputs
  must be regular files. The launcher rejects final-component symlinks.
  Header checks cannot authenticate disk or kernel contents.
* Only loopback is brought up. No NIC, shared host directories, PCI, VirtIO,
  external MCP channel, desktop, or persistent volume is attached. The MCP
  marker signals the in-guest socket. Use the [QEMU profile](../README.md)
  for external MCP clients, additional disks and larger worker pools.
* The [console check](../tests/boot_bench/hvf.mjs) verifies invalid image
  rejection, a host-time comparison, 100 checksummed serial transfers and
  EOF shutdown. The strict guest checks also verify namespace isolation,
  filesystem protections, job limits, seccomp and lack of external networking.
