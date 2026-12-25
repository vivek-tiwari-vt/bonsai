#!/bin/sh
# From the repo root, after make kernel image tests/external_mcp/node_modules/.package-lock.json.
# Only the first archive download needs network. The build and the guest are offline.
set -eu
work="$PWD/build/harness"
mkdir -p "$work"
archive=codex-0.130.0-linux-arm64.tgz
if ! test -f "$work/$archive"; then
    curl -qfsS --retry 2 --connect-timeout 10 --max-time 180 \
        "https://registry.npmjs.org/@openai/codex/-/$archive" -o "$work/$archive.part"
    mv "$work/$archive.part" "$work/$archive"
fi
# npm dist.integrity for @openai/codex@0.130.0-linux-arm64.
digest=$(openssl dgst -sha512 -binary "$work/$archive" | openssl base64 -A)
test "$digest" = 'tFtH0V9/hEI3d9y7zP92BXI9FM4Z3+STNQaOR52Czv18TRtCFUp7CbIUYaToopuq6UBfnE1VKr8RLhwT5FcbmA==' || {
    echo "Codex tarball integrity check failed" >&2
    exit 1
}
"${ENGINE:-podman}" run --rm --network=none --read-only --tmpfs /tmp:rw,size=512m \
    -v "$PWD/${CODEX_BASE:-build/rootfs.squashfs}:/base.squashfs:ro" -v "$work:/out" \
    localhost/agent-os-builder sh -eu -c '
        unsquashfs -no-progress -d /tmp/root /base.squashfs
        for item in codex/codex codex-resources/bwrap; do
            binary="/tmp/root/bin/${item##*/}"
            tar -xOzf "/out/$1" "package/vendor/aarch64-unknown-linux-musl/$item" > "$binary"
            chmod 755 "$binary"
            readelf -h "$binary" | grep -q "Machine:.*AArch64"
            if readelf -l "$binary" | grep -q INTERP; then exit 1; fi
        done
        mksquashfs /tmp/root /out/codex.squashfs.tmp -noappend -comp gzip -Xcompression-level 1 \
            -all-root -no-xattrs -mkfs-time 0 -all-time 0 -no-progress
        mv /out/codex.squashfs.tmp /out/codex.squashfs
    ' sh "$archive"
node tests/harness/codex.mjs
