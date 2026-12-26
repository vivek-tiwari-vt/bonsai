set -eu
echo
if grep -qw 'bonsai[.]trusted_fixture=1' /proc/cmdline; then exit 1; fi
for report in /sys/devices/system/cpu/vulnerabilities/*; do
    read -r state < "$report"
    echo "GUEST_CPU ${report##*/} $state"
done
if [ "$(uname -m)" = aarch64 ]; then
    # Confirm the mitigation survives PID 1 spawning a worker and its exec.
    agentd run /bin/cat /proc/self/status > /tmp/worker-status
    for status in /proc/1/status /tmp/worker-status; do
        grep -E '^Speculation_Store_Bypass:[[:space:]]+(thread force mitigated|globally mitigated|not vulnerable)$' "$status"
    done
fi
printf 'AGENTOS_%s\n' CPU_OK
