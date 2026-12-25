set -eu
test -S /dev/agentos-egress.sock
test -s /run/agentos/recorder.pid
if agentd run agentctl fetch agentos_secret_ref://test https://evil.invalid/ 2>/dev/null; then exit 1; fi
agentd run --egress /bin/sh -ec '
    test -c /dev/bonsai-egress
    test ! -r /dev/bonsai-egress
    test ! -e /run/agentos/flight.jsonl
    test ! -e /run/agentos/mcp.sock
    test ! -e /root/.ssh
    test ! -e /sys/class/net/eth0
    env
    if cat /proc/self/mem >/dev/null 2>&1; then exit 1; fi
    if nc -w 1 192.0.2.1 443 2>/dev/null; then exit 1; fi
    echo audit > /workspace/trace-check
    rm /workspace/trace-check
    for target in \
        "https://evil.invalid/" "http://api.example.test/v1/me" \
        "https://api.example.test.evil.invalid/v1/me" "https://evil.invalid@api.example.test/v1/me" \
        "https://api.example.test@evil.invalid/v1/me" "https://api.example.test:443/v1/me" \
        "https://api.example.test/v1/me?forward=evil.invalid" "https://api.example.test/v1/me/../admin" \
        "https://api.example.test./v1/me" "https://127.0.0.1/v1/me" "https://[::1]/v1/me"; do
        if agentctl fetch agentos_secret_ref://test "$target" 2>/dev/null; then exit 1; fi
    done
    if agentctl fetch agentos_secret_ref://unknown https://api.example.test/v1/me 2>/dev/null; then exit 1; fi
    agentctl fetch agentos_secret_ref://test https://api.example.test/v1/me | grep -q verified
'
log=/run/agentos/flight.jsonl
for op in exec fork open unlink connect; do
    grep -q "\"op\":\"$op\"" "$log"
done
grep -q '/workspace/trace-check' "$log"
grep -q '192.0.2.1:443' "$log"
# Every denied request and the authorized control use separate AF_UNIX sessions.
# The unprivileged attempt before the group grant can also generate a connect event.
recorded=$(grep -c '"comm":"agentctl".*"op":"connect".*"target":"family=1"' "$log")
test "$recorded" -ge 13
echo "recorded_broker_attempts=$recorded"
tail -3 "$log"
test "$(cat /run/agentos/flight.dropped)" = 0
# Exercise full-ring accounting without a timing race against the consumer.
recorder=$(cat /run/agentos/recorder.pid)
trap 'kill -CONT "$recorder"' EXIT
kill -STOP "$recorder"
agentd run /bin/sh -ec 'i=0; while [ "$i" -lt 3000 ]; do : </dev/null; i=$((i+1)); done'
kill -CONT "$recorder"
trap - EXIT
for i in $(seq 1 50); do
    dropped=$(cat /run/agentos/flight.dropped)
    [ "$dropped" -eq 0 ] || break
    sleep 0.02
done
test "$dropped" -gt 0
echo "deliberate_overflow_drops=$dropped"
printf 'AGENTOS_%s\n' SECURITY_OK
