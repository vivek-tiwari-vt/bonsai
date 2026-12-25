#!/bin/sh
set -eu
if ! command -v bpf-linker >/dev/null; then
    RUSTFLAGS="-C link-arg=-lLLVM-23" CARGO_TARGET_DIR=/cache/linker \
        cargo install --locked bpf-linker --version 0.13.0 --features no-llvm-linking --jobs 2
fi
# The Alpine compiler and rust-src are matched. build-std is needed only for the BPF target.
export RUSTC_BOOTSTRAP=1
export AYA_BPF_TARGET_ARCH=$(uname -m)
cargo build --locked --release --manifest-path crates/ebpf-probes/Cargo.toml \
    --target bpfel-unknown-none -Z build-std=core "$@"
