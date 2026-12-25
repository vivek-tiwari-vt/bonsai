# Trusted serial console of a disposable VM. Do not source in the desktop session.
set -eu
test "$(cat /proc/1/comm)" = agentd
test ! -e /dev/bonsai-egress
test ! -e /dev/bonsai-mcp
DESKTOP_BACKEND=virtual agentctl mode set headful
trap 'agentctl mode set headless' EXIT
sleep 1
ui() {
    {
        echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"calibration","version":"1"}}}'
        echo '{"jsonrpc":"2.0","method":"notifications/initialized"}'
        printf '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sys.ui.%s","arguments":%s}}\n' "$1" "$2"
    } | /bin/mcp-sysbus --stdio | tail -1
}
ui act '{"node_id":"result","action":"set_text","value":"Total 42 credits"}' | grep -q '"isError":false'
sleep .5
echo BEFORE="$(ui get_tree '{}')"
echo COMPACT="$(ui get_tree '{"compact":true}')"
chroot /desktop /sbin/su-exec 1001:1001 /bin/sh -ec '
    export XDG_RUNTIME_DIR=/run/user HOME=/run/user/home
    set -- /run/user/niri*.sock
    test "$#" = 1
    test -S "$1"
    export NIRI_SOCKET="$1"
    niri msg action screenshot-screen --path /tmp/view.png
'
png=/desktop/tmp/view.png
# The encoder writes asynchronously. Wait for a complete PNG with IEND trailer.
complete() {
    [ -s "$png" ] && [ "$(tail -c 12 "$png" | od -An -tx1 | tr -d ' \n')" = 0000000049454e44ae426082 ]
}
for attempt in $(seq 1 50); do
    complete && break
    sleep .1
done
complete
echo PNG="$(head -c 24 "$png" | od -An -tx1 | tr -d ' \n')"
echo BYTES="$(wc -c < "$png")"
echo AFTER="$(ui get_tree '{}')"
if [ "${PREVIEW:-}" = 1 ]; then
    printf 'PREVIEW_PNG='
    base64 "$png" | tr -d '\n'
    echo
fi
agentctl mode set headless
trap - EXIT
printf 'CALIBRATION_%s\n' OK
