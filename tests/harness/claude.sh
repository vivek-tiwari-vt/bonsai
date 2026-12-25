#!/bin/sh
# From the repo root after make kernel developer-image tests/external_mcp/node_modules/.package-lock.json.
# Only the initial public npm archive download needs network access.
set -eu
work="$PWD/build/harness/claude"
mkdir -p "$work"
archive=claude-code-linux-arm64-musl-2.1.358.tgz
if ! test -f "$work/$archive"; then
    curl -qfsS --retry 2 --connect-timeout 10 --max-time 180 \
        "https://registry.npmjs.org/@anthropic-ai/claude-code-linux-arm64-musl/-/$archive" \
        -o "$work/$archive.part"
    mv "$work/$archive.part" "$work/$archive"
fi
# npm dist.integrity for @anthropic-ai/claude-code-linux-arm64-musl@2.1.358.
digest=$(openssl dgst -sha512 -binary "$work/$archive" | openssl base64 -A)
test "$digest" = '5Pep2fW9+VIUCm02ZZGPMealGtbLFRvCQQFboxEml0q3SxGb4UXFzBtRb5LKW27aqBVRjmW40K/06P6ADmOGdA==' || {
    echo "Claude Code tarball integrity check failed" >&2
    exit 1
}
# The developer image supplies the musl loader, Bash and Git. Do not run the
# executable in the build container or mount a host home directory.
"${ENGINE:-podman}" run --rm --network=none --read-only --memory=900m --tmpfs /tmp:rw,size=768m \
    -v "$PWD/build/developer.squashfs:/base.squashfs:ro" -v "$work:/out" \
    localhost/agent-os-builder sh -eu -c '
        unsquashfs -no-progress -d /tmp/root /base.squashfs
        binary=/tmp/root/bin/claude
        tar -xOzf "/out/$1" package/claude > "$binary"
        chmod 755 "$binary"
        readelf -h "$binary" | grep -q "Machine:.*AArch64"
        readelf -l "$binary" | grep -q "/lib/ld-musl-aarch64.so.1"
        test -e /tmp/root/lib/ld-musl-aarch64.so.1
        mksquashfs /tmp/root /out/guest.tmp -noappend -comp gzip -Xcompression-level 1 \
            -processors 2 -mem 64M -all-root -no-xattrs -mkfs-time 0 -all-time 0 -no-progress
    ' sh "$archive"
mv "$work/guest.tmp" "$PWD/build/harness/claude.squashfs"
node tests/harness/claude.mjs
