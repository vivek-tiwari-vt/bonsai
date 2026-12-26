#!/bin/sh
set -eu
# Generate the fixed, non-interactive launch vector from the full launcher.
print_args=
if [ "${1:-}" = --print-args ]; then print_args=1; fi
case ${QEMU_ARCH:-$(uname -m)} in
    arm64|aarch64)
        emulator=qemu-system-aarch64
        machine=virt,gic-version=3
        # The small direct-boot guest uses the device tree and VirtIO MMIO.
        # Keep the full address map and PCI interrupt controller for larger guests.
        if [ "${KERNEL:-build/kernel}" = build/kernel ]; then
            case ${GUEST_RAM:-128M} in
                128M|256M|512M|768M|1024M|1536M|2048M)
                    machine=$machine,its=off,acpi=off,highmem=off ;;
            esac
        fi
        console=ttyAMA0
        bus=device
        ;;
    x86_64)
        emulator=qemu-system-x86_64
        machine=q35
        console=ttyS0
        bus=pci
        ;;
    *) echo 'Unsupported architecture' >&2; exit 1 ;;
esac
accel=${ACCEL:-tcg}
cpu=host
if [ "$accel" = tcg ]; then cpu=max; fi
serial=stdio
mode=tty
if [ ! -t 0 ]; then mode=pipe; fi
if [ "${1:-}" = interactive ]; then serial=mon:stdio; fi
workspace=
# Destructive test probes must never inherit a user's real workspace.
case ${1:-} in
    interactive) workspace=${WORKSPACE_IMAGE:-} ;;
    persistent) workspace=${WORKSPACE_IMAGE:?persistent mode requires WORKSPACE_IMAGE} ;;
esac
set --
slots=1 # root disk
nic=bonsai.nic=none
fixture=
if [ "${BONSAI_TRUSTED_FIXTURE:-}" = 1 ]; then fixture=" bonsai.trusted_fixture=1"; fi
if [ "$bus" = pci ]; then
    # Preserve the x86 machine. ARM uses VirtIO serial for brokered egress.
    set -- -device virtio-net-pci
    slots=2
    nic=
fi
if [ -n "${EGRESS_SOCKET:-}${MCP_SOCKET:-}${AUDIT_SOCKET:-}" ]; then
    slots=$((slots+1))
    set -- "$@" -device "virtio-serial-$bus,id=ports"
fi
if [ -n "${AUDIT_SOCKET:-}" ]; then
    case "$AUDIT_SOCKET" in *,*) echo 'Invalid socket path' >&2; exit 2 ;; esac
    set -- "$@" -chardev "socket,id=audit,path=$AUDIT_SOCKET" \
        -device virtserialport,bus=ports.0,nr=3,chardev=audit,name=bonsai.audit
fi
bridge=
if [ -n "${MCP_SOCKET:-}" ]; then
    bridge=bonsai.mcp=required
    case "$MCP_SOCKET" in *,*) echo 'Invalid socket path' >&2; exit 2 ;; esac
    # The Node SDK can pass one connected, private socket directly to QEMU.
    case "$MCP_SOCKET" in
        @fd3) control=fd=3 ;;
        *) control=path=$MCP_SOCKET ;;
    esac
    set -- "$@" -chardev "socket,id=control,$control" \
        -device virtserialport,bus=ports.0,nr=2,chardev=control,name=bonsai.mcp
fi
if [ -n "${EGRESS_SOCKET:-}" ]; then
    case "$EGRESS_SOCKET" in *,*) echo 'Invalid socket path' >&2; exit 2 ;; esac
    set -- "$@" -chardev "socket,id=broker,path=$EGRESS_SOCKET" \
        -device virtserialport,bus=ports.0,nr=1,chardev=broker,name=bonsai.egress
fi
rootfs=${ROOTFS_IMAGE:-build/rootfs.squashfs}
case "$rootfs" in *,*) echo 'Invalid rootfs path' >&2; exit 2 ;; esac
case "${MAX_JOBS:-8}" in *[!0-9]*) echo 'Invalid job limit' >&2; exit 2 ;; esac
set -- "$@" -drive "file=$rootfs,if=none,id=os,format=raw,readonly=on" \
    -device "virtio-blk-$bus,drive=os,serial=bonsai-os"
storage=
for id in desktop models deps workspace; do
    access=readonly=on
    case $id in
        desktop) image=${DESKTOP_IMAGE:-} ;;
        models) image=${MODELS_IMAGE:-} ;;
        deps)
            image=
            if [ -n "${DEPS_SHA256:-}" ]; then
                case "$DEPS_SHA256" in *[!0-9a-f]*) echo 'Invalid dependency digest' >&2; exit 2 ;; esac
                [ "${#DEPS_SHA256}" = 64 ] || { echo 'Invalid dependency digest' >&2; exit 2; }
                image="build/deps/$DEPS_SHA256.squashfs"
                [ -f "$image" ] && [ ! -L "$image" ] || { echo 'Dependency image missing' >&2; exit 2; }
                if command -v sha256sum >/dev/null; then
                    digest=$(sha256sum < "$image")
                else
                    digest=$(shasum -a 256 < "$image")
                fi
                [ "${digest%% *}" = "$DEPS_SHA256" ] || { echo 'Dependency digest mismatch' >&2; exit 2; }
                storage="bonsai.deps=required"
            fi ;;
        workspace)
            image=$workspace
            if [ -n "$image" ]; then
                case $image in /*) ;; *) echo 'Use an absolute workspace path' >&2; exit 2 ;; esac
                [ -f "$image" ] && [ ! -L "$image" ] && [ -w "$image" ] || {
                    echo 'Expected a writable workspace image file' >&2; exit 2;
                }
                access=cache=writeback,file.locking=on
                storage="$storage bonsai.workspace=required"
            fi ;;
    esac
    [ -n "$image" ] || continue
    slots=$((slots+1))
    case "$image" in *,*) echo 'Invalid image path' >&2; exit 2 ;; esac
    disk="file=$image,if=none,id=$id,format=raw,$access"
    device="virtio-blk-$bus,drive=$id,serial=bonsai-$id"
    # ARM virt discovers MMIO devices in reverse order. Keep the root disk on vda.
    if [ "$bus" = device ]; then
        set -- -drive "$disk" -device "$device" "$@"
    else
        set -- "$@" -drive "$disk" -device "$device"
    fi
done
# The bundled ARM VMM can skip empty buses and their guest device probes.
case "${QEMU:-}:$bus" in
    */qemu-small/*:device)
        machine=$machine,virtio-mmio-transports=$slots
        # Interactive guests get user-initiated QoS. Bulk workers retain host policy.
        if [ "${VCPUS:-1}" = 1 ]; then export BONSAI_FOREGROUND=1; fi ;;
esac
set -- -machine "$machine" -accel "$accel" -cpu "$cpu" -m "${GUEST_RAM:-128M}" -smp "${VCPUS:-1}" \
    -no-user-config -nodefaults -no-reboot -display none -serial "$serial" -nic none \
    -kernel "${KERNEL:-build/kernel}" \
    "$@" \
    -append "console=$console root=/dev/vda rootfstype=squashfs ro init=/sbin/agentd quiet panic=1 pty.legacy_count=0 bonsai.console=$mode bonsai.max_jobs=${MAX_JOBS:-8} $bridge $storage $nic$fixture"
if [ -n "$print_args" ]; then
    printf '%s\n' "$@"
    exit
fi
exec "${QEMU:-$emulator}" "$@"
