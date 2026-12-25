#!/bin/sh
# Pack byte-identical files with the codecs already enabled in Bonsai Linux.
set -eu
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
unsquashfs -no-progress -d "$dir/root" build/rootfs.squashfs
for mode in raw gzip lz4 lz4hc lz4hc64; do
    case $mode in
        raw) set -- -noI -noD -noF -noId ;;
        gzip) set -- -comp gzip -Xcompression-level 9 ;;
        lz4) set -- -comp lz4 ;;
        lz4hc) set -- -comp lz4 -Xhc ;;
        lz4hc64) set -- -comp lz4 -Xhc -b 64K ;;
    esac
    output="build/codec-$mode.squashfs"
    mksquashfs "$dir/root" "$output.tmp" -noappend "$@" -all-root -no-xattrs \
        -mkfs-time 0 -all-time 0 -no-progress
    mv "$output.tmp" "$output"
done
