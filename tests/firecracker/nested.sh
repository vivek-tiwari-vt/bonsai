#!/bin/sh
# Run in the ARM64 builder. EL2 belongs to this disposable TCG guest only.
set -eu
test "$(uname -m)" = aarch64
work=$PWD/build/firecracker
mkdir -p "$work/packages"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
# Build the host coordinator separately from any cross-target guest artifacts.
export CARGO_TARGET_DIR="$stage/target"
cargo build --locked --release -p vm-freezer
mkdir -p "$stage/root/bin" "$stage/root/dev" "$stage/root/lib" "$stage/root/proc" "$stage/root/sys" "$stage/root/tmp"
cp /bin/busybox.static "$stage/root/bin/busybox"
ln -s busybox "$stage/root/bin/sh"
cp -L /lib/ld-musl-aarch64.so.1 "$stage/root/lib/"
cp -L /usr/lib/libgcc_s.so.1 "$stage/root/lib/"
cp "$CARGO_TARGET_DIR/release/vm-freezer" "$stage/root/bin/"
cp build/kernel "$stage/root/kernel"
cp "${ROOTFS_IMAGE:-build/rootfs.squashfs}" "$stage/root/base"
cp tests/firecracker/run.sh "$stage/root/run.sh"
cd "$work/packages"
for package in linux-virt firecracker; do
    set -- "$package"-*.apk
    if ! test -f "$1"; then
        apk fetch --no-cache "$package"
        set -- "$package"-*.apk
    fi
    test "$#" = 1
    apk verify "$1"
done
tar -xOzf linux-virt-*.apk boot/vmlinuz-virt > "$stage/host"
tar -xOzf firecracker-*.apk usr/bin/firecracker > "$stage/root/bin/firecracker"
cd "$stage/root"
cat > init <<'INIT'
#!/bin/sh
export PATH=/bin
/bin/busybox --install -s /bin
mount -t devtmpfs devtmpfs /dev
mount -t proc proc /proc
mount -t sysfs sysfs /sys
test -c /dev/kvm && echo 'KVM device present'
uname -a
BONSAI_TRUSTED_FIXTURE=1 FIRECRACKER=/bin/firecracker VM_FREEZER=/bin/vm-freezer KERNEL=/kernel ROOTFS_IMAGE=/base sh /run.sh || echo BONSAI_TEST_FAILED
poweroff -f
INIT
chmod 755 init bin/firecracker
find . | cpio -o -H newc > "$stage/initrd"
cd "$work"
timeout 180 qemu-system-aarch64 -machine virt,gic-version=3,virtualization=on -cpu max -accel tcg -m 768M -smp 2 \
    -kernel "$stage/host" -initrd "$stage/initrd" -append 'console=ttyAMA0 panic=1 quiet' \
    -nodefaults -no-reboot -display none -serial stdio -nic none >nested.log 2>&1 || { tail -40 nested.log; exit 1; }
cat nested.log
grep -q BONSAI_FIRECRACKER_OK nested.log
