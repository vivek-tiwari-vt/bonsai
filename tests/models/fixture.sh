#!/bin/sh
set -eu
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
dd if=/dev/urandom of="$dir/weights" bs=1048576 count=4
rustc --edition 2024 -C target-feature=+crt-static -C opt-level=s -C strip=symbols tests/models/reader.rs -o "$dir/reader"
tools/build-models.sh "$dir" build/test-models.squashfs
