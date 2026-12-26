# Bonsai security verification

## Executive summary

The packaged desktop now refuses image decoding without its guard. The dedicated KVM checks are stricter. **The tested Mac guests failed CPU qualification. No physical Linux KVM host was available to qualify.** Use trusted workloads only on these local profiles and keep the console and MCP bridge private.

This review covered the two reported gaps, their build inputs and their verification paths. It does not certify a multi-tenant deployment.

## High priority

### SEC-01 · Incomplete CPU mitigations · ARM64 admission enforced, local hardware unqualified

[PID 1](../crates/agentd/src/cpu.rs) now checks the Linux CPU reports before mounting workspace disks or starting any services. Missing required reports, incomplete protection and unrecognized states stop normal boot. Where Linux offers per-thread store-bypass control, PID 1 applies [PR_SPEC_FORCE_DISABLE](https://docs.kernel.org/userspace-api/spec_ctrl.html) and verifies the locked state. The [emulation test](benchmarks/v13/README.md) also checks a worker after exec. The three local HVF profiles stopped before the shell and MCP.

Only the trusted boot operator can opt into `bonsai.trusted_fixture=1` through the kernel command line. This permits the guest to run despite a failed check and emits `BONSAI_TRUSTED_FIXTURE`. Keep this exception away from secrets, persistent data and untrusted input. The CPU and KVM checks reject fixture evidence.

A tenant could be exposed to side channels if the operator accepts partial CPU protections. Linux can report incomplete branch-history protection even when a status begins with `Mitigation`. The [kernel reporting code](https://github.com/torvalds/linux/blob/v6.12/arch/arm64/kernel/proton-pack.c#L95-L105) explicitly identifies this case. The [ARM configuration](../kernel/arm64.config#L21) enables branch-history mitigation and the [verifier](../tests/firecracker/host.mjs#L7-L39) now rejects that partial status.

The following results describe the guest-visible CPU. They do not establish the physical processor's firmware state.

| ARM64 guest | Speculative store bypass | Branch history | CPU result |
| --- | --- | --- | --- |
| [QEMU with HVF](security/hvf.txt) | Vulnerable | Incomplete | Rejected |
| [Direct HVF](security/direct-hvf.txt) | Vulnerable | Incomplete | Rejected |
| [Workstation with HVF](security/workstation-hvf.txt) | Vulnerable | Incomplete | Rejected |
| [Firecracker under emulation](security/emulated-firecracker.txt) | Mitigation via prctl | Incomplete | Rejected |

A separate QEMU run with [`ssbd=force-on`](https://docs.kernel.org/admin-guide/kernel-parameters.html) returned the same vulnerable status. Repeat the [local guest check](kvm.md#checking-a-local-guest) on the intended machine after applying vendor-supported firmware, host and hypervisor updates.

### SEC-02 · Dedicated KVM evidence · Checks hardened, hardware pending

Missing or conflicting evidence could allow an operator to mistake a nested or insufficiently protected environment for an eligible host. The [preflight](../tests/firecracker/host.mjs#L42-L99) checks the KVM device, independent virtualization probes, per-processor features, SMT and memory deduplication. The [suite](../tests/firecracker/suite.sh#L54-L60) compares before and after reports. [Replay](../tests/benchmarks/targets.mjs#L169-L210) requires the matching evidence, guest CPU rows and isolation results. Missing, malformed and duplicate guest records fail.

The Mac and local Linux builder lack `/dev/kvm`. GitHub reported zero self-hosted runners. The [dedicated suite](kvm.md#dedicated-machine) still needs an independently confirmed single-tenant Linux host. These checks sample local state and cannot prove physical ownership, firmware provenance or continuous tenancy. The [Firecracker production guidance](https://github.com/firecracker-microvm/firecracker/blob/main/docs/prod-host-setup.md) describes additional host administration requirements.

### SEC-03 · Desktop image handling · Fixed for packaged Glycin providers

The build previously depended on an optional helper directory. A changed provider or in-process module could bypass the intended decoder restrictions. The [provider validation](../rootfs/desktop/guard-providers.sh#L4-L38) requires the reviewed commands, removes the legacy XPM plugin, disables directory sharing and verifies mandatory ELF linkage. The [guard](../rootfs/desktop/image-guard.c#L27-L133) verifies the same-UID Unix peer and limits descriptors, resources and executable mappings. It requires both [Landlock](https://docs.kernel.org/userspace-api/landlock.html) and seccomp before processing images.

GTK still warns that Bubblewrap cannot create its sandbox. Bonsai keeps the session namespace restrictions and checks the guard independently. This applies to the packaged helpers. Browser-internal codecs, custom programs and the shared Wayland display remain separate trust concerns. See [desktop limits](../rootfs/desktop/README.md#image-decoding).

## Verification

- On Linux 6.12.123 and 6.18.71 the [compatibility test](../tests/compat/probe.sh#L10-L57) decoded PNG, SVG and XPM and rejected malformed SVG. Masking the guard prevented all three valid conversions. Both helpers rejected a non-socket descriptor. The previous Linux 6.12 kernel without Landlock refused the PNG conversion with exit 125.
- A packaging check accepted the clean provider set and rejected eight altered copies covering missing and extra files, changed commands and arguments, a symlink, an unexpected module and missing cache.
- All five controller and deadline tests passed. Both archived v12 hosted runs replayed byte for byte, including their original timing misses. Emulated Firecracker passed clone isolation, restoration and live rewind. Its CPU report failed qualification.
- The full verification run passed the security, credential, isolation, recovery, audit and desktop checks. The strict boot check missed its deadline at 126.69 ms during a concurrent workstation kernel build. No performance target was relaxed.

## Size and timing

The ARM64 headless filesystem stayed at 1,789,952 bytes. The desktop-capable microVM kernel grew by 130 KiB to 9,312,264 bytes. The workstation kernel grew by 66 KiB to 13,809,672 bytes. The desktop extension shrank by 8 KiB to 232,443,904 bytes. These are local build sizes.

Two additional runs measured installed QEMU/HVF launch to shell readiness. Both used the new kernel and kept every attempt, including the first launch. The [samples](security/installed-boots.csv) also retain the separate full-suite result. These runs do not measure fresh installation or isolate the cost of any one change.

| Condition | Under 100 ms | Median | Slowest |
| --- | ---: | ---: | ---: |
| Workstation kernel and desktop builds running | 17/20 | 72.00 ms | 177.84 ms |
| After both builds finished | 19/20 | 38.68 ms | 153.40 ms |
