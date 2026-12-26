#!/bin/sh
# Launch disposable Firecracker processes on a Linux KVM host.
set -eu
if ! test -c /dev/kvm || ! test -r /dev/kvm || ! test -w /dev/kvm; then
    echo "Firecracker requires read/write access to /dev/kvm" >&2
    exit 1
fi
fc=${FIRECRACKER:-firecracker}
ctl=${VM_FREEZER:-vm-freezer}
if [ "$(uname -m)" = x86_64 ]; then : "${KERNEL:=build/vmlinux}"; fi
kernel=$(realpath "${KERNEL:-build/kernel}")
"$fc" --version
umask 077
dir=$(mktemp -d /tmp/bonsai-fc.XXXXXXXX)
pids=""
stop_vms() {
    for pid in $pids; do kill "$pid" 2>/dev/null || true; done
    for pid in $pids; do wait "$pid" 2>/dev/null || true; done
    pids=""
}
cleanup() {
    rc=$?
    stop_vms
    if [ "$rc" != 0 ]; then
        for log in "$dir"/*.log; do tail -40 "$log" >&2; done
    fi
    rm -rf "$dir"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
root=$dir/root.squashfs
cp "${ROOTFS_IMAGE:-build/rootfs.squashfs}" "$root"
chmod 444 "$root"

launch() {
    mkfifo "$dir/$1.in"
    "$fc" --api-sock "$dir/$1.sock" 0<>"$dir/$1.in" >"$dir/$1.log" 2>&1 &
    pid=$!
    pids="$pids $pid"
    for attempt in $(seq 1 100); do
        test ! -S "$dir/$1.sock" || return 0
        kill -0 "$pid" || return 1
        sleep .1
    done
    return 1
}

expect() {
    for attempt in $(seq 1 300); do
        if grep -Fq "$2" "$dir/$1.log"; then
            echo "$1 $2"
            return 0
        fi
        sleep .1
    done
    echo "Missing $2 on $1" >&2
    return 1
}

# Opening the FIFO read-write avoids a blocked writer if Firecracker exits.
# Split each marker so echoed input cannot make a failed command pass.
check() {
    printf '%s && echo FC_"%s"\n' "$2" "$3" 1<>"$dir/$1.in"
    expect "$1" "FC_$3"
}

if [ "${FC_BOOT_PROFILE:-}" = 1 ]; then
    # Profile a separate kernel. Keep the ordinary source and its clones clean.
    launch profile
    "$ctl" "$dir/profile.sock" start-profile "$kernel" "$root"
    expect profile 'agentos# '
    check profile 'dmesg | grep "initcall .* returned .* after .* usecs"' INITCALL_LOG
    awk '/initcall .* returned .* after [0-9]+ usecs/ {
        count++
        if ($(NF-1)+0 >= 500) print "guest_initcall", $0
    } END { if (!count) exit 1; print "guest_initcalls=" count }' "$dir/profile.log"
    stop_vms
fi

launch source
"$ctl" "$dir/source.sock" start "$kernel" "$root"
expect source 'agentos# '
check source 'test -S /run/agentos/mcp.sock && test ! -e /sys/class/net/eth0 && claim=in_ram && echo retained > /workspace/probe' SOURCE_READY
if [ "$(uname -m)" = x86_64 ]; then
    # Require kernel evidence. A requested command-line option can fall back.
    check source 'echo; read -r state < /sys/devices/system/cpu/vulnerabilities/retbleed && echo RETBLEED_STATUS="$state"' CPU_STATUS
    grep '^RETBLEED_STATUS=' "$dir/source.log"
    grep -Eq '^RETBLEED_STATUS=(Not affected|Mitigation: )' "$dir/source.log" || exit 1
    if grep -iq '^RETBLEED_STATUS=.*vulnerable' "$dir/source.log"; then exit 1; fi
fi
check source 'echo; for f in /sys/devices/system/cpu/vulnerabilities/*; do read -r v < "$f" || exit 1; echo "GUEST_CPU ${f##*/} $v"; done' ALL_CPU
grep '^GUEST_CPU' "$dir/source.log"
# Preserve admission markers in the summary used by offline replay.
if grep -q 'BONSAI_TRUSTED_FIXTURE' "$dir/source.log"; then echo BONSAI_TRUSTED_FIXTURE; fi
# The standalone native target checks the guest here. The benchmark suite
# checks its saved report separately. Emulation only collects diagnostics.
if [ "${FC_CHECK_GUEST:-}" = 1 ]; then
    node tests/firecracker/host.mjs --guest-log "$dir/source.log"
fi
if [ "${FC_BOOT_PROFILE:-}" = 1 ]; then
    # Only collect timings from this separate diagnostic VM, outside benchmarks.
    check source 'dmesg' KERNEL_LOG
    awk '/^\[ *[0-9]+[.][0-9]+\]/ {
        line=$0; sub(/^\[ */, "", line); t=line+0
        if (t-previous > 0.005) printf "guest_gap_ms=%.3f %s\n",(t-previous)*1000,substr($0,1,120)
        previous=t
    }' "$dir/source.log"
fi

launch first
launch second
"$ctl" "$dir/source.sock" branch "$root" "$dir/state" "$dir/ram" "$dir/first.sock" "$dir/second.sock"
for vm in first second; do
    check "$vm" 'test "$claim" = in_ram && test "$(cat /workspace/probe)" = retained && echo '"$vm"' > /workspace/probe' CLONE_READY
done
"$ctl" "$dir/source.sock" resume
check source 'test "$(cat /workspace/probe)" = retained && echo source > /workspace/probe' SOURCE_UNCHANGED
for vm in first second; do
    check "$vm" 'test "$(agentd run id -u)" = 1000 && test "$(cat /workspace/probe)" = '"$vm" CLONE_ISOLATED
done
launch restored
"$ctl" "$dir/restored.sock" restore "$dir/state" "$dir/ram"
check restored 'test "$claim" = in_ram && test "$(cat /workspace/probe)" = retained' RESTORED_ORIGINAL
stop_vms
# The nested harness stores snapshots in tmpfs. No clone uses this pair now.
rm "$dir/state" "$dir/ram"

# Keep a UID 1000 process blocked in a FIFO read across both checkpoints.
mkdir "$dir/history"
launch live
"$ctl" "$dir/live.sock" start "$kernel" "$root"
expect live 'agentos# '
check live 'agentd run sh -ec '\''v=$(id -u); mkfifo wake; read msg <wake; echo "$v-$msg" > answer'\'' & worker=$!; while ! test -p /workspace/wake; do sleep .1; done' WORKER_BLOCKED
for label in before after; do
    check live "claim=$label && echo data-$label > /workspace/probe" "CAPTURE_$label"
    "$ctl" "$dir/live.sock" checkpoint "$root" "$dir/history" "$label"
    "$ctl" "$dir/live.sock" resume
done
test "$("$ctl" timeline "$dir/history")" = '{"checkpoints":["after","before"]}'
check live 'claim=later && echo changed > /workspace/probe && echo later > /workspace/wake && wait "$worker" && test "$(cat /workspace/answer)" = 1000-later' SOURCE_ADVANCED
stop_vms
for label in after before; do
    launch "$label"
    "$ctl" "$dir/$label.sock" rewind "$root" "$dir/history" "$label"
    check "$label" 'test "$claim" = '"$label"' && test "$(cat /workspace/probe)" = data-"$claim" && test ! -e /workspace/answer && echo "$claim" > /workspace/wake && wait "$worker" && test "$(cat /workspace/answer)" = 1000-"$claim"' "REWOUND_$label"
done
echo BONSAI_TIMELINE_OK
echo BONSAI_FIRECRACKER_OK
