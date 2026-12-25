#!/bin/sh
# Called by Make in the builder with the Alpine OCI root streamed on stdin.
set -eu
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/alpine" "$stage/busybox/bin"
tar -xf - -C "$stage/alpine"
cp /bin/busybox.static "$stage/busybox/bin/busybox"
for applet in sh mount awk true; do ln -s busybox "$stage/busybox/bin/$applet"; done
for name in busybox alpine; do
    root="$stage/$name"
    mkdir -p "$root/dev" "$root/proc" "$root/sys" "$root/tmp" "$root/sbin"
    cat > "$root/sbin/agentd" <<'INIT'
#!/bin/sh
set -eu
export PATH=/bin:/usr/bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t tmpfs tmpfs /tmp
echo BASELINE_READY
while read -r command; do
    sh -c "$command"
done
INIT
    chmod 755 "$root/sbin/agentd"
    mksquashfs "$root" "build/$name.squashfs" -noappend -comp lz4 -Xhc -all-root -no-xattrs -no-progress
done
