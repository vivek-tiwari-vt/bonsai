#!/bin/sh
# Create a fresh ext4 image. Publish only by linking the completed private file.
set -eu
[ "$#" -ge 1 ] && [ "$#" -le 2 ] || { echo 'usage: tools/workspace-create.sh /absolute/image [MiB]' >&2; exit 2; }
case $1 in /*) ;; *) echo 'Use an absolute workspace path' >&2; exit 2 ;; esac
case $1 in *,*|*:*) echo 'Commas and colons in paths are unsupported' >&2; exit 2 ;; esac
[ ! -e "$1" ] && [ ! -L "$1" ] || { echo 'Workspace path exists' >&2; exit 1; }
size=${2:-512}
case $size in *[!0-9]*|'') exit 2 ;; esac
[ "$size" -ge 32 ] && [ "$size" -le 1048576 ] || { echo 'Expected 32 to 1048576 MiB' >&2; exit 2; }
umask 077
tmp=$(mktemp -d "$(dirname "$1")/.bonsai.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
# Only the new, empty staging directory is visible inside the builder.
"${ENGINE:-podman}" run --network=none --rm --read-only --tmpfs /tmp:size=1m \
    -v "$tmp:/out" localhost/agent-os-builder sh -ec '
        mkdir /tmp/seed
        ln -s bonsai-v1-new /tmp/seed/.head
        truncate -s "${1}M" /out/disk
        mkfs.ext4 -q -F -L BONSAI_WORKSPACE -d /tmp/seed /out/disk
    ' sh "$size"
chmod 600 "$tmp/disk"
ln "$tmp/disk" "$1"
