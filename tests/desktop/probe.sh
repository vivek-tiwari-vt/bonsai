set -eu
test "$(cat /proc/1/comm)" = agentd
test ! -S /run/agentos/ui.sock
DESKTOP_BACKEND=virtual agentctl mode set headful || { cat /run/agentos/desktop.log; exit 1; }
trap 'agentctl mode set headless' EXIT
test -S /run/agentos/ui.sock
sleep 1
guarded() {
    for path in /proc/[0-9]*/comm; do
        if grep -qx "$1" "$path" 2>/dev/null; then
            status=${path%/comm}/status
            grep -q "^Uid:[[:space:]]*${2:-1001}[[:space:]]" "$status"
            grep -q '^CapEff:[[:space:]]*0*$' "$status"
            grep -q '^NoNewPrivs:[[:space:]]*1' "$status"
            grep -q '^Seccomp:[[:space:]]*2' "$status"
            process=${path%/comm}
            return 0
        fi
    done
    echo "missing desktop process: $1" >&2
    return 1
}
guarded weston
guarded semantic-deskto
compositor=$process
isolated() {
    guarded "$1" 1002
    for ns in mnt pid ipc net; do
        test "$(readlink "$process/ns/$ns")" != "$(readlink "$compositor/ns/$ns")"
        if [ -n "${2:-}" ]; then
            test "$(readlink "$process/ns/$ns")" != "$(readlink "$2/ns/$ns")"
        fi
    done
    root=$process/root
    test "$(cat "$root/proc/1/comm")" = "$1"
    # Session leader with no controlling terminal or supervisor log handle.
    test "$(awk '{print $7}' "$process/stat")" = 0
    for fd in 0 1 2; do test "$(readlink "$process/fd/$fd")" = /desktop/dev/null; done
    for fd in "$process"/fd/*; do
        case "$(readlink "$fd" || true)" in
            *desktop.log|*/dev/console|*/dev/ttyAMA*|*/dev/vd*) exit 1 ;;
        esac
    done
    grep -q '^Max processes[[:space:]]*256[[:space:]]*256' "$process/limits"
    test -S "$root/run/user/wayland-0"
    test ! -e "$root/run/catalog"
    test ! -e "$root/run/user/ui.sock"
    test ! -e "$root/run/user/original"
    test ! -e "$root/dev/vda"
    test ! -e "$root/dev/console"
    test ! -e "$root/sys/fs/cgroup"
    test -z "$(ls -A "$root/workspace")"
    test ! -e "$root/tmp/other-app"
    test ! -e "$root/run/user/home/other-app"
    touch "$root/tmp/other-app" "$root/run/user/home/other-app"
}
test -S /desktop/run/catalog
# Other UIDs must not request applications through the launch supervisor.
if chroot /desktop /sbin/su-exec 1002:1000 /usr/bin/bonsai-terminal 2>/dev/null; then exit 1; fi
# Use the existing raw Unix relay in the extension's disposable runtime.
# Both clients reach the same socket. Its owner must not gain operator access.
mkdir /desktop/run/agentos
cp /bin/mcp-sysbus /desktop/run/agentos/relay
ln -s /run/user/ui.sock /desktop/run/agentos/mcp.sock
request='{"name":"sys.ui.get_tree","arguments":{}}'
reply=$(echo "$request" | chroot /desktop /run/agentos/relay --stdio)
echo "$reply" | grep -q '"layout":"dock"'
chroot /desktop /sbin/su-exec 1001:1001 /bin/sh -ec '
    test "$(id -u)" = 1001
    test -x /run/agentos/relay
    test -S /run/agentos/mcp.sock
    test -w /run/agentos/mcp.sock
'
denied=$(echo "$request" | chroot /desktop /sbin/su-exec 1001:1001 /run/agentos/relay --stdio 2>/dev/null || true)
test -z "$denied"
rm /desktop/run/agentos/mcp.sock /desktop/run/agentos/relay
rmdir /desktop/run/agentos
# Replacing the desktop-owned path must not redirect the supervisor's requests.
chroot /desktop /sbin/su-exec 1001:1001 /bin/sh -ec '
    mv /run/user/ui.sock /run/user/original
    touch /run/user/ui.sock
'
call_ui() {
    reply=$({
        echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"desktop-probe","version":"1"}}}'
        echo '{"jsonrpc":"2.0","method":"notifications/initialized"}'
        printf '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sys.ui.%s","arguments":%s}}\n' "$1" "$2"
    } | /bin/mcp-sysbus --stdio | tail -1)
    if [ "${3:-}" = stale ]; then
        echo "$reply" | grep -q '"isError":true'
        echo "$reply" | grep -q 'window focus changed'
        return
    fi
    case "$reply" in
        *'"isError":false'*) ;;
        *) echo "failed sys.ui.$1 $reply" >&2; cat /run/agentos/desktop.log >&2; exit 1 ;;
    esac
}
call_ui get_tree '{}'
echo "$reply" | grep -q '"layout":"dock"'
echo BONSAI_DESKTOP_GUARD_OK
call_ui act '{"node_id":"search","action":"set_text","value":"Term"}'
call_ui act '{"node_id":"tiles","action":"click"}'
call_ui get_tree '{}'
echo "$reply" | grep -q '"layout":"tiles"'
echo "$reply" | grep -q '"value":"Term"'
echo "$reply" | grep -q '"label":"Terminal"'
call_ui act '{"node_id":"search","action":"submit"}'
echo "$reply" | grep -q '"task_request":{"id":"[0-9a-f]*","task":"Term"}'
call_ui act '{"node_id":"result","action":"set_text","value":"Workspace ready"}'
call_ui get_tree '{}'
echo "$reply" | grep -q '"value":"Workspace ready"'
used=$(awk '/MemTotal:/{total=$2}/MemAvailable:/{available=$2}END{print (total-available)*1024}' /proc/meminfo)
echo "desktop_guest_used_bytes=$used"
test "$used" -gt 0
test "$used" -lt 450000000
# The workstation extension runs Niri inside Weston when no hardware seat exists.
if [ -x /desktop/usr/bin/niri ]; then
    wait_focused() {
        attempts=0
        while :; do
            call_ui get_tree '{}'
            if echo "$reply" | grep -q "\"label\":\"$1\",\"node_id\":\"window-[0-9]*\",\"role\":\"Window\",\"selected\":true"; then
                return 0
            fi
            attempts=$((attempts+1))
            [ "$attempts" -lt 30 ] || { echo "$reply" >&2; cat /run/agentos/desktop.log >&2; exit 1; }
            sleep 0.1
        done
    }
    wait_focused Bonsai
    shell=$(echo "$reply" | sed -n 's/.*"label":"Bonsai","node_id":"\(window-[0-9]*\)".*/\1/p')
    test -n "$shell"
    call_ui act '{"node_id":"app-0","action":"click"}'
    wait_focused foot
    isolated foot
    terminal=$process
    call_ui act '{"node_id":"clear","action":"click"}'
    call_ui act '{"node_id":"app-1","action":"click"}'
    wait_focused '.*Mousepad'
    isolated mousepad "$terminal"
    mousepad=$process
    test -S "/desktop/run/editor-${process#/proc/}"
    test -S "$process/root/run/user/bus"
    echo BONSAI_DESKTOP_ISOLATION_OK
    # Wait for GTK to register its focused editor with the accessibility bus.
    wait_editor() {
        attempts=0
        while :; do
            call_ui get_tree '{"widgets":true}'
            editor=$(echo "$reply" | sed -n 's/.*"node_id":"\(atspi-[^"]*\)".*/\1/p')
            [ -z "$editor" ] || break
            attempts=$((attempts+1))
            [ "$attempts" -lt 12 ] || { echo "$reply" >&2; cat /run/agentos/desktop.log >&2; exit 1; }
            sleep 0.1
        done
    }
    wait_editor
    call_ui act "{\"node_id\":\"$editor\",\"action\":\"set_text\",\"value\":\"Bonsai widget check\"}"
    call_ui get_tree '{"widgets":true}'
    echo "$reply" | grep -q '"value":"Bonsai widget check"'
    call_ui get_tree '{}'
    if echo "$reply" | grep -q '"node_id":"atspi-'; then exit 1; fi
    call_ui act "{\"node_id\":\"$shell\",\"action\":\"click\"}"
    wait_focused Bonsai
    call_ui act "{\"node_id\":\"$editor\",\"action\":\"set_text\",\"value\":\"Wrong window\"}" stale
    echo AGENTOS_GTK_EDITOR_OK
    call_ui act '{"node_id":"app-2","action":"click"}'
    wait_focused '.*NetSurf.*'
    isolated netsurf-gtk3 "$mousepad"
    call_ui get_tree '{"widgets":true}'
    if echo "$reply" | grep -q 'Bonsai widget check'; then exit 1; fi
    echo BONSAI_BROWSER_ISOLATION_OK
    # A second instance must have its own bus and editor state.
    previous=$editor
    call_ui act '{"node_id":"app-1","action":"click"}'
    wait_focused '.*Mousepad'
    wait_editor
    test "$previous" != "$editor"
    if echo "$reply" | grep -q 'Bonsai widget check'; then exit 1; fi
    call_ui act "{\"node_id\":\"$previous\",\"action\":\"set_text\",\"value\":\"Wrong editor\"}" stale
    test "$(ls /desktop/run/editor-* | wc -l)" = 2
    echo BONSAI_EDITOR_ISOLATION_OK
    echo AGENTOS_WINDOWS_OK

    cd /
    checkpoint=$(agentctl checkpoint create window-test)
    branch=$(agentctl branch spawn "$checkpoint" --count 1)
    agentd run --branch "$branch" --desktop /bin/sh -ec '
        test ! -e /run/user
        test -z "${WAYLAND_DISPLAY:-}"
    '
    agentd run --branch "$branch" --desktop --wayland /bin/sh -ec '
        test "$(id -u)" = 1000
        test "$(ls -A /run/user)" = wayland-0
        test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
        exec foot -T Branch /bin/sh -c "sleep 2"
    ' &
    app=$!
    wait_focused Branch
    wait "$app"
    agentctl branch discard "$branch"
    echo AGENTOS_APP_WINDOW_OK
fi
agentctl mode set headless
trap - EXIT
test ! -e /run/agentos/ui.sock
test ! -d /sys/fs/cgroup/bonsai-desktop
test ! -e /run/bonsai-desktop
if grep -lx bonsai-catalog /proc/[0-9]*/comm 2>/dev/null; then exit 1; fi
if grep -q ' /desktop ' /proc/mounts; then exit 1; fi
echo AGENTOS_DESKTOP_OK
