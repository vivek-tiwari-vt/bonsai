set -eu
test "$(cat /proc/1/comm)" = agentd
if [ -e /sys/class/rtc/rtc0 ]; then test "$(date +%s)" -gt 1700000000; fi
test -S /run/agentos/mcp.sock
test -s /run/agentos/recorder.pid
agentctl mode set headless
if [ ! -b /dev/vdb ] && agentctl mode set headful 2>/dev/null; then exit 1; fi
grep -q ' / squashfs ro,' /proc/mounts
grep -q ' /dev devtmpfs ' /proc/mounts
grep -q ' /dev/pts devpts ' /proc/mounts
grep -q ' /run/agentos/views/.* overlay ' /proc/mounts
for control in cpu memory pids; do
    grep -qw "$control" /sys/fs/cgroup/cgroup.subtree_control
done
for nic in lo eth0; do
    read -r flags < "/sys/class/net/$nic/flags"
    test "$((flags & 1))" = 1
done
test "$(pwd -P)" = "$(readlink -f /workspace)"
test "$(cat welcome)" = "Agent OS"
printf '%s\n' copy | cat > welcome
test "$(cat welcome)" = copy
test "$(cat /base/welcome)" = "Agent OS"
AGENT_PIDS=12 AGENT_MEMORY_BYTES=33554432 AGENT_CPU_US=30000 agentd run /bin/sh -ec '
    test "$$" = 1
    test "$(id -u)" = 1000
    test ! -e /sys/class/net/eth0
    if ip link show eth0 2>/dev/null; then exit 1; fi
    grep -q "^NoNewPrivs:[[:space:]]*1" /proc/self/status
    group=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
    test "$(cat "$group/pids.max")" = 12
    test "$(cat "$group/memory.max")" = 33554432
    test "$(cat "$group/cpu.max")" = "30000 100000"
    echo bounded > result
'
test "$(cat result)" = bounded
test -d /sys/class/net/eth0
agentd run /bin/sh -c 'exit 42' && exit 1 || test "$?" = 42
test ! -d /sys/fs/cgroup/session-*
printf 'AGENTOS_%s\n' PROBE_OK
