#!/bin/sh
# Build a host-only QEMU for Apple's Hypervisor.framework. Requires uv, glib and pkg-config.
set -eu
[ "$(uname -sm)" = "Darwin arm64" ] || { echo 'Requires Apple Silicon' >&2; exit 1; }
mkdir -p build/qemu-small
cd build
fetch() {
    if ! test -f "$1"; then
        curl -fSL --retry 2 "$2" -o "$1.part"
        mv "$1.part" "$1"
    fi
    echo "$3  $1" | shasum -a 256 -c -
}
version=11.2.0
fetch qemu-$version.tar.xz https://download.qemu.org/qemu-$version.tar.xz \
    baae6eac4a6dbeffaff194e23f0fe7f72514480071bb2d0f0e9b70c3b4aaded5
if [ ! -f "qemu-$version/.extracted" ]; then
    tar -xJf qemu-$version.tar.xz
    touch "qemu-$version/.extracted"
fi
if ! grep -Fq 'Bonsai: map a raw Linux Image once' "qemu-$version/hw/arm/boot.c"; then
    patch -d "qemu-$version" -p1 < ../tools/hvf-image.patch
fi
if ! grep -Fq 'BONSAI_VMM_MAIN' "qemu-$version/system/main.c"; then
    patch -d "qemu-$version" -p1 < ../tools/hvf-qos.patch
fi
if ! grep -Fq 'Bonsai: accept four 4 KiB buffers' "qemu-$version/chardev/char-socket.c"; then
    patch -d "qemu-$version" -p1 < ../tools/hvf-serial.patch
fi
grep -Fq 'virtqueue_get_avail_bytes(vq, &bytes, NULL, 16384, 0);' "qemu-$version/hw/char/virtio-serial-bus.c"
uv venv --allow-existing --python 3.13 qemu-tools
uv pip install --python qemu-tools/bin/python ninja==1.13.2 meson==1.13.1
export PATH="$PWD/qemu-tools/bin:$PATH"
printf '%s\n' CONFIG_ARM_VIRT=y CONFIG_VIRTIO_BLK=y CONFIG_VIRTIO_NET=y CONFIG_VIRTIO_SERIAL=y CONFIG_VMAPPLE=n \
    > "qemu-$version/configs/devices/aarch64-softmmu/bonsai.mak"
cd qemu-small
dtc=${DTC_PREFIX:-/opt/homebrew/opt/dtc}
mkdir -p static
# Homebrew archives may be read-only. Replace a changed copy atomically.
if ! cmp -s "$dtc/lib/libfdt.a" static/libfdt.a; then
    cp "$dtc/lib/libfdt.a" static/libfdt.part
    mv -f static/libfdt.part static/libfdt.a
fi
../qemu-$version/configure --target-list=aarch64-softmmu --without-default-features \
    --enable-hvf --disable-tcg --enable-fdt=system --extra-cflags="-I$dtc/include" \
    --extra-ldflags="-L$PWD/static -Wl,-dead_strip -Wl,-x" --without-default-devices --with-devices-aarch64=bonsai \
    --disable-werror --disable-docs
# No application icon or exported plugin symbols are needed on a headless VMM.
# Retain the upstream Hypervisor entitlement. Never execute the VMM at build time.
target=qemu-system-aarch64
ninja -j"${JOBS:-5}" "$target-unsigned"
strip -o "$target.part" "$target-unsigned"
codesign --entitlements "../qemu-$version/accel/hvf/entitlements.plist" --force -s - "$target.part"
codesign --verify --strict "$target.part"
# Preserve the installed executable across identical builds. A new inode alone
# can cost more than the entire guest boot on first launch under macOS.
if test -f "$target" && test -x "$target" && ! test -L "$target" && cmp -s "$target.part" "$target"; then
    unlink "$target.part"
else
    mv "$target.part" "$target"
fi
