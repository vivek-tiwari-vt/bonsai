#!/bin/sh
# Reserve one allowed logical CPU for the VM. Saturate every other allowed CPU.
set -eu
command -v taskset >/dev/null
set -- $(awk '/^Cpus_allowed_list:/ {
    n=split($2, ranges, ",")
    for (i=1; i<=n; i++) {
        m=split(ranges[i], bounds, "-")
        for (j=bounds[1]; j<=bounds[m]; j++) print j
    }
}' /proc/self/status)
cpus=$#
test "$cpus" -ge 2 || { echo "Need at least two allowed CPUs" >&2; exit 1; }
foreground=$1
shift
bulk=$(IFS=,; echo "$*")
ticks=$(getconf CLK_TCK)
work=$(mktemp -d)
pids=""
cleanup() {
    for pid in $pids; do kill "$pid" 2>/dev/null || true; done
    wait
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
for i in $(seq 1 128); do
    taskset -c "$bulk" sh -c 'while :; do :; done' &
    pids="$pids $!"
done
sample() {
    for pid in $pids; do
        read -r _ _ state _ _ _ _ _ _ _ _ _ _ user system rest <"/proc/$pid/stat"
        test "$state" = R
        echo "$pid $((user + system))"
    done
}
sleep 1
sample >"$work/before"
rc=0
taskset -c "$foreground" node tests/firecracker/benchmark.mjs || rc=1
sample >"$work/after"
awk -v cpus="$cpus" -v hz="$ticks" -v cpu="$foreground" -v bulk="$bulk" '
    NR==FNR { before[$1]=$2; next }
    { delta=$2-before[$1]; total+=delta; if (FNR==1 || delta<min) min=delta }
    END {
        if (FNR!=128 || min<=0) exit 1
        printf "{\"kind\":\"firecracker-pressure\",\"count\":128,\"cpus\":%d,\"foreground\":%d,\"workers\":\"%s\",\"minCpuMs\":%.3f,\"totalCpuMs\":%.3f,\"ok\":true}\n",cpus,cpu,bulk,min*1000/hz,total*1000/hz
    }
' "$work/before" "$work/after"
exit "$rc"
