set -eu
echo
for report in /sys/devices/system/cpu/vulnerabilities/*; do
    read -r state < "$report"
    echo "GUEST_CPU ${report##*/} $state"
done
printf 'AGENTOS_%s\n' CPU_OK
