#!/bin/sh
# Pack only an explicitly selected local directory. The caller mounts it read-only.
set -eu
weights=${1:?directory of model files}
output=${2:?output image}
test -d "$weights"
list=$(mktemp)
trap 'rm -f "$list"' EXIT
find "$weights" ! -type f ! -type d -print > "$list"
if [ -s "$list" ]; then
    echo 'Model images accept only regular files and directories.' >&2
    exit 1
fi
find "$weights" -type f -size +0c -print > "$list"
test -s "$list" || { echo 'No model data' >&2; exit 1; }
mkdir -p build
mksquashfs "$weights" "$output.tmp" -noappend -all-root -no-xattrs -noD -noF \
    -force-file-mode 444 -force-dir-mode 555 -mkfs-time 0 -all-time 0 -no-progress
mv "$output.tmp" "$output"
