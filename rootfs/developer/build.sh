#!/bin/sh
# A separate image keeps the interpreter/toolchain cost out of headless metrics.
set -eu
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/etc/apk"
cp -R /etc/apk/keys /etc/apk/repositories "$stage/etc/apk/"
apk --root "$stage" --initdb add --no-cache --no-scripts python3 nodejs bash git
# Overlay the tested static supervisor, its BusyBox applets and /workspace link.
unsquashfs -no-progress -f -d "$stage" build/rootfs.squashfs
chmod 755 "$stage"
find "$stage" -type f -perm /6000 -exec chmod a-s {} +
mksquashfs "$stage" build/developer.squashfs.tmp -noappend -comp gzip -all-root -no-xattrs -no-progress
mv build/developer.squashfs.tmp build/developer.squashfs
