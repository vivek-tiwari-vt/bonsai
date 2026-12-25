#!/bin/sh
set -eu
target=$(rustc -vV | sed -n 's/^host: //p')
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --locked --target "$target" -p agentd -p mcp-sysbus
export GUEST_BIN="$CARGO_TARGET_DIR/$target/release"
rootfs/headless/build.sh
