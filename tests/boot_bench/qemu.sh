#!/bin/sh
set -eu
case ${QEMU_ARCH:-$(uname -m)} in
    arm64|aarch64)
        emulator=qemu-system-aarch64
        machine=virt,gic-version=3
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
if [ "${1:-}" = interactive ]; then serial=mon:stdio; fi
set --
if [ -n "${EGRESS_SOCKET:-}${MCP_SOCKET:-}" ]; then
    set -- "$@" -device "virtio-serial-$bus,id=ports"
fi
if [ -n "${MCP_SOCKET:-}" ]; then
    case "$MCP_SOCKET" in *,*) echo 'Invalid socket path' >&2; exit 2 ;; esac
    set -- "$@" -chardev "socket,id=control,path=$MCP_SOCKET" \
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
for id in desktop models; do
    if [ "$id" = desktop ]; then image=${DESKTOP_IMAGE:-}; else image=${MODELS_IMAGE:-}; fi
    [ -n "$image" ] || continue
    case "$image" in *,*) echo 'Invalid image path' >&2; exit 2 ;; esac
    disk="file=$image,if=none,id=$id,format=raw,readonly=on"
    device="virtio-blk-$bus,drive=$id,serial=bonsai-$id"
    # ARM virt discovers MMIO devices in reverse order. Keep the root disk on vda.
    if [ "$bus" = device ]; then
        set -- -drive "$disk" -device "$device" "$@"
    else
        set -- "$@" -drive "$disk" -device "$device"
    fi
done
# Deliberately leave the NIC disconnected. This is a root console.
exec "${QEMU:-$emulator}" -machine "$machine" -accel "$accel" -cpu "$cpu" -m "${GUEST_RAM:-128M}" -smp "${VCPUS:-1}" \
    -nodefaults -no-reboot -display none -serial "$serial" -nic none \
    -kernel "${KERNEL:-build/kernel}" -device "virtio-net-$bus" \
    "$@" \
    -append "console=$console root=/dev/vda rootfstype=squashfs ro init=/sbin/agentd quiet panic=1 bonsai.max_jobs=${MAX_JOBS:-8}"
