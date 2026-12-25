#!/bin/sh
set -eu
case $(uname -m) in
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
# Deliberately leave the NIC disconnected. This is a root console.
exec "${QEMU:-$emulator}" -machine "$machine" -accel "$accel" -cpu "$cpu" -m 128M -smp 1 \
    -nodefaults -no-reboot -display none -serial "$serial" -nic none \
    -kernel build/kernel -drive file=build/rootfs.squashfs,if=none,id=os,format=raw,readonly=on \
    -device "virtio-blk-$bus,drive=os" -device "virtio-net-$bus" \
    -append "console=$console root=/dev/vda rootfstype=squashfs ro init=/sbin/agentd quiet panic=1"
