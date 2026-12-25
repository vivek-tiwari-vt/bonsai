#!/bin/sh
# Build the fixed 128 MiB guest launcher on Apple Silicon without running it.
set -eu
[ "$(uname -sm)" = "Darwin arm64" ] || { echo 'Requires Apple Silicon' >&2; exit 1; }
[ "$(uname -r | cut -d. -f1)" -ge 24 ] || { echo 'Requires macOS 15+' >&2; exit 1; }
dtc=${DTC_PREFIX:-/opt/homebrew/opt/dtc}
mkdir -p build
target=build/direct-hvf
dir=$(mktemp -d build/hvf.XXXXXXXX)
trap 'rm -f "$dir/direct-hvf"; rmdir "$dir"' EXIT
cc -Oz -I"$dtc/include" -Wall -Wextra -Werror \
    -framework Hypervisor tools/hvf.c "$dtc/lib/libfdt.a" -Wl,-dead_strip -o "$dir/direct-hvf"
strip "$dir/direct-hvf"
codesign --options runtime --entitlements tools/hvf.plist --force -s - "$dir/direct-hvf"
codesign --verify --strict "$dir/direct-hvf"
# Replacing a byte-identical signed executable would incur another first launch.
if test ! -f "$target" || test ! -x "$target" || test -L "$target" || ! cmp -s "$dir/direct-hvf" "$target"; then
    mv "$dir/direct-hvf" "$target"
fi
