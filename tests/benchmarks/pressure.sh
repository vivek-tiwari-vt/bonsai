#!/bin/sh
# One foreground VM boot series plus an independent stream of worker batches.
set -eu
prefix=${1:-build/pressure}
export PRESSURE_TIMING=1
mkdir -p "$(dirname "$prefix")"
set -- node tests/external_mcp/stress.mjs
if [ -n "${BULK_QOS:-}" ]; then
    case "$BULK_QOS" in
        utility|background) ;;
        *) echo 'Invalid BULK_QOS' >&2; exit 2 ;;
    esac
    case $(uname -s) in
        Darwin) set -- /usr/sbin/taskpolicy -c "$BULK_QOS" "$@" ;;
        *) echo 'Bulk QoS requires macOS' >&2; exit 2 ;;
    esac
elif [ "${BULK_BACKGROUND:-0}" = 1 ]; then
    case $(uname -s) in
        Darwin) set -- taskpolicy -b "$@" ;;
        *) set -- nice -n 10 "$@" ;;
    esac
fi
# Scope worker sizing to the other VM. The strict guest stays at 128 MiB and one CPU.
GUEST_RAM=${WORKER_RAM:-2048M} VCPUS=${WORKER_CPUS:-2} WORKLOADS=python,node \
    LEVELS=${WORKERS:-128} ROUNDS=${WORKER_ROUNDS:-5} "$@" >"$prefix-workers.jsonl" 2>"$prefix-workers.log" &
work=$!
rc=0
BOOT_RUNS=${BOOT_RUNS:-100} GUEST_RAM=128M VCPUS=1 BOOT_INTERVAL_MS=0 \
    node tests/benchmarks/boot.mjs >"$prefix.jsonl" 2>"$prefix.log" || rc=1
wait "$work" || rc=1
node tests/benchmarks/report.mjs "$prefix.jsonl" "$prefix-workers.jsonl" || rc=1
exit "$rc"
