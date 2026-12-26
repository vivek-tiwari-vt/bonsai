#!/bin/sh
# Use the same guest and deadlines on a dedicated machine and in hosted CI.
set -eu
umask 077
case "$#:${1:-}" in
    1:--dedicated) results=$(mktemp -d build/kvm-dedicated-XXXXXXXX) ;;
    1:--hosted) results=/results ;;
    *) echo "Usage: $0 --dedicated|--hosted" >&2; exit 2 ;;
esac
echo "Firecracker results in $results"

run_series() {
    file=$results/$1.jsonl
    expected=$2
    shift 2
    "$@" > "$file" || rc=1
    node tests/benchmarks/report.mjs "$file" || rc=1
    # Continue after timing misses, stop on guest errors or incomplete evidence.
    if [ "$(wc -l < "$file")" -ne "$expected" ] || grep -q '"error"' "$file"; then
        echo "Failed or incomplete Firecracker series in $file" >&2
        exit 1
    fi
}

# Capture both streams and preserve the suite status on shells without pipefail.
set +e
(
    set -e
    if [ "$1" = --dedicated ]; then
        node tests/firecracker/host.mjs --dedicated > "$results/host.json"
        lscpu
        free -h
    else
        # The workflow records the outer host separately before building.
        node tests/firecracker/host.mjs > "$results/container.json"
    fi
    test -r /dev/kvm && test -w /dev/kvm || exit 1
    cat /proc/loadavg
    df -T /tmp
    FIRECRACKER=$(command -v "${FIRECRACKER:-firecracker}")
    FIRECRACKER=$(realpath "$FIRECRACKER")
    VM_FREEZER=$(command -v "${VM_FREEZER:-build/host-target/release/vm-freezer}")
    if [ "$(uname -m)" = x86_64 ]; then : "${KERNEL:=build/vmlinux}"; fi
    export KERNEL="${KERNEL:-build/kernel}" ROOTFS_IMAGE="${ROOTFS_IMAGE:-build/rootfs.squashfs}"
    export FIRECRACKER VM_FREEZER BOOT_RUNS=100 RESTORE_RUNS=20
    unset FRESH_INSTALL FC_RAM_ROOT FC_RESERVE_CORE
    rc=0
    run_series boots 120 node tests/firecracker/benchmark.mjs
    export FRESH_INSTALL=1
    run_series fresh 120 node tests/firecracker/benchmark.mjs
    run_series pressure 121 sh tests/firecracker/pressure.sh
    "$FIRECRACKER" --version
    sha256sum -- "$KERNEL" "$ROOTFS_IMAGE" "$VM_FREEZER" "$FIRECRACKER"
    FC_BOOT_PROFILE=1 tests/firecracker/run.sh
    if [ "$1" = --dedicated ]; then
        node tests/firecracker/host.mjs --dedicated --guest-log "$results/verification.txt"
        node tests/firecracker/host.mjs --dedicated > "$results/host-final.json"
        cmp "$results/host.json" "$results/host-final.json"
    else
        node tests/firecracker/host.mjs --guest-log "$results/verification.txt"
        if [ "$(uname -m)" = x86_64 ]; then
            export FC_RAM_ROOT=1
            run_series ram-pressure 121 sh tests/firecracker/pressure.sh
            unset FC_RAM_ROOT
            export FC_RESERVE_CORE=1
            run_series core-pressure 121 sh tests/firecracker/pressure.sh
        fi
    fi
    exit "$rc"
) > "$results/verification.txt" 2>&1
status=$?
cat "$results/verification.txt" || exit 1
exit "$status"
