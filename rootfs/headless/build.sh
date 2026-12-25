#!/bin/sh
set -eu
mkdir -p build
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
for dir in bin sbin usr/bin usr/sbin etc dev proc sys run tmp base; do
    mkdir -p "$root/$dir"
done
install -m 755 "$CARGO_TARGET_DIR/release/agentd" "$root/sbin/agentd"
install -m 755 "$CARGO_TARGET_DIR/release/agentctl" "$root/bin/agentctl"
ln -s /run/agentos/current "$root/workspace"
install -m 755 /bin/busybox.static "$root/bin/busybox"
"$root/bin/busybox" --list | while read -r applet; do
    [ "$applet" = busybox ] || ln -s busybox "$root/bin/$applet"
done
for applet in sh ip cat grep unshare stty; do
    test -x "$root/bin/$applet" || { echo "Missing BusyBox applet $applet" >&2; exit 1; }
done
echo 'root:x:0:0:root:/workspace:/bin/sh' > "$root/etc/passwd"
echo agent:x:1000:1000:agent:/workspace:/bin/sh >> "$root/etc/passwd"
echo 'root:x:0:' > "$root/etc/group"
echo agent:x:1000: >> "$root/etc/group"
echo 'Agent OS' > "$root/base/welcome"
chmod 755 "$root"
mksquashfs "$root" build/rootfs.squashfs -noappend -comp gzip -all-root -no-xattrs \
    -mkfs-time 0 -all-time 0 -no-progress
cp "$root/sbin/agentd" build/agentd
