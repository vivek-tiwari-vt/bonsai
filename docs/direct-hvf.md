# Direct Hypervisor boot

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
The launcher loads and validates the guest images while creating the VM and
interrupt controller. It joins the loader before mapping any guest RAM. An
identical rebuild preserves the installed file. The strict test uses APFS
clones of the launcher, kernel and root with new paths on every attempt.
The benchmark clock starts immediately before launching the host process.
The separate `stageMs` value covers directory creation and cloning. Compilation
and signing are outside both measurements. A new copy can share
cached data. A newly linked executable and a machine starting after power
loss may have different latency. Check the raw attempts in
`build/direct-boots.jsonl`, including any that miss the gate.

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
