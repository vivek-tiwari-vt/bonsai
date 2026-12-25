#!/bin/sh
# Build the isolated command-line Wine fixture after "make builder".
set -eu
cd "$(dirname "$0")/../.."
mkdir -p build/wine
"${ENGINE:-podman}" run --rm -i --tmpfs /tmp:rw,exec,size=2400m \
    -v "$PWD/build/wine:/out" -v "$PWD/rootfs/desktop/compat:/src/rootfs/desktop/compat:ro" \
    localhost/agent-os-builder sh -es <<'BUILD'
test "$(uname -m)" = aarch64
stage=/tmp/rootfs
mkdir -p "$stage/etc/apk" "$stage/dev/pts" "$stage/proc" "$stage/sys" "$stage/run" "$stage/tmp"
cp -R /etc/apk/keys /etc/apk/repositories "$stage/etc/apk/"
set -- /out/wine-*.apk
if [ ! -f "$1" ]; then apk fetch --no-cache --output /out wine; fi
# This disposable root gets packed immediately. Retain normal signature checks.
apk --root "$stage" --initdb add --no-cache --force-non-repository busybox /out/wine-*.apk
sh rootfs/desktop/compat/install.sh "$stage"

# The package contains multiple architectures. Verify the selected PE machine.
cmd=$stage/usr/lib/wine/aarch64-windows/cmd.exe
offset=$(od -An -tu4 -j60 -N4 "$cmd")
machine=$(od -An -tx2 -j"$((offset + 4))" -N2 "$cmd" | tr -d ' ')
echo "cmd.exe machine=$machine"
test "$machine" = aa64
mksquashfs "$stage" /out/wine.squashfs.tmp -noappend -comp gzip -Xcompression-level 1 \
    -processors 1 -mem 96M -no-progress -no-xattrs
mv /out/wine.squashfs.tmp /out/wine.squashfs
BUILD
