#!/bin/sh
set -eu
: "${PROXY:?set PROXY to the host secret-proxy executable}"
private=$(mktemp -d /tmp/bonsai.XXXXXXXX)
export EGRESS_SOCKET=$private/proxy.sock
token="fixture-$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')"
printf '{"handle":"agentos_secret_ref://test","url":"https://api.example.test/v1/me","token":"%s"}\n' "$token" \
    | "$PROXY" "$EGRESS_SOCKET" 2>"$private/audit" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; rm -rf "$private"' EXIT
for attempt in $(seq 1 100); do
    [ ! -S "$EGRESS_SOCKET" ] || break
    sleep 0.05
done
test -S "$EGRESS_SOCKET" || { cat "$private/audit" >&2; exit 1; }
rc=0
if [ "${1:-}" = --http ]; then
    expected=3
    node tests/security_redteam/http.mjs >"$private/console" 2>&1 || rc=$?
elif [ "${1:-}" = --integrated ]; then
    expected=1
    node tests/external_mcp/verify.mjs --integrated >"$private/console" 2>&1 || rc=$?
else
    expected=12
    build/bench --security >"$private/console" 2>&1 || rc=$?
fi
if printf '%s\n' "$token" | grep -Fqf - "$private/audit" "$private/console"; then
    echo "Synthetic credential found in output" >&2
    exit 1
fi
cat "$private/console"
denials=$(grep -c '"decision":"denied"' "$private/audit" || true)
echo "host_denials=$denials"
test "$rc" = 0 && test "$denials" = "$expected" && test "$(grep -c '"decision":"allowed"' "$private/audit")" = 1 || exit 1
