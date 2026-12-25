#!/bin/sh
# Exercise a real Wayland connection in a disposable Alpine builder.
set -eu
apk add --no-cache su-exec weston weston-backend-headless weston-shell-kiosk \
    wayland-libs-client wayland-libs-cursor libxkbcommon font-dejavu socat jq libseccomp-dev
cc -Os -Wall -Wextra -Werror rootfs/desktop/session-guard.c -lseccomp \
    -o /usr/bin/bonsai-session-guard
cc -Os -Wall -Wextra -Werror rootfs/desktop/catalog.c -o /usr/bin/bonsai-catalog
export XDG_RUNTIME_DIR=/tmp/bonsai-user HOME=/tmp/bonsai-user/home
mkdir -p "$HOME"
chmod 700 "$XDG_RUNTIME_DIR"
chown -R 1001:1001 "$XDG_RUNTIME_DIR"
install -m 755 build/desktop-linux/target/debug/semantic-desktop /usr/bin/semantic-desktop
install -m 755 rootfs/desktop/session.sh /usr/bin/bonsai-session
mkdir -p /etc/bonsai /run/user
chown 1001:1001 /run/user
chmod 700 /run/user
cp rootfs/desktop/apps.json /etc/bonsai/
DESKTOP_BACKEND=virtual bonsai-session &
session=$!
trap 'kill "$session" 2>/dev/null || true' EXIT
i=0
while [ ! -S /run/user/ui.sock ]; do
    i=$((i+1))
    [ "$i" -lt 120 ] && kill -0 "$session" || exit 1
    sleep 0.1
done
sleep 1
request() { echo "$1" | socat - UNIX-CONNECT:/run/user/ui.sock; }
request '{"name":"sys.ui.act","arguments":{"node_id":"search","action":"set_text","value":"Term"}}' | jq -e .ok
request '{"name":"sys.ui.act","arguments":{"node_id":"tiles","action":"click"}}' | jq -e .ok
request '{"name":"sys.ui.act","arguments":{"node_id":"search","action":"submit"}}' | jq -e '.task_request.task=="Term"'
request '{"name":"sys.ui.get_tree"}' | jq -e '.nodes[0].value=="Term" and .nodes[5].label=="Terminal" and (.nodes|length)==6 and .layout=="tiles"'
kill -0 "$session"
ps -o pid,rss,comm | grep -E 'weston|semantic'
