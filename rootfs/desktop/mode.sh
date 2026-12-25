#!/bin/sh
# Invoked by trusted guest root via agentctl mode set headful|headless.
set -eu
state=/run/bonsai-desktop
group=/sys/fs/cgroup/bonsai-desktop
socket=/run/agentos/ui.sock
[ "$(id -u)" = 0 ] && [ "$(cat /proc/1/comm)" = agentd ] || {
    echo "desktop mode requires the Bonsai supervisor" >&2
    exit 1
}
exec 9>/run/agentos/desktop.lock
flock -n 9 || { echo "desktop switch in progress" >&2; exit 1; }

mounted() { grep -q " $1 " /proc/mounts; }
detach() {
    if [ -d "$group" ]; then
        echo 1 > "$group/cgroup.kill"
        i=0
        while grep -q '^populated 1' "$group/cgroup.events"; do
            i=$((i+1))
            [ "$i" -lt 50 ] || { echo "desktop is still busy" >&2; return 1; }
            sleep 0.1
        done
        rmdir "$group"
    fi
    if mounted "$socket"; then umount "$socket"; fi
    if [ -f "$socket" ]; then unlink "$socket"; fi
    for mount in /desktop/dev/pts /desktop/dev /desktop/proc /desktop/sys /desktop/tmp /desktop/run /desktop "$state"; do
        if mounted "$mount"; then umount "$mount"; fi
    done
    rmdir "$state"
}

case "${1:-}" in
    headless)
        if [ -d "$state" ]; then detach; fi
        exit 0 ;;
    headful)
        if [ -d "$state" ]; then
            [ -S "$socket" ] && exit 0
            echo "detach incomplete desktop before retrying" >&2
            exit 1
        fi ;;
    *) echo "usage: desktop-mode headful|headless" >&2; exit 2 ;;
esac
device=${DESKTOP_DEVICE:-/dev/vdb}
[ -b "$device" ] || { echo "missing desktop extension device $device" >&2; exit 1; }
if [ -z "${DESKTOP_DEVICE:-}" ] && [ "$(cat /sys/block/vdb/serial)" != bonsai-desktop ]; then
    echo "expected a bonsai-desktop disk at $device" >&2
    exit 1
fi
[ ! -e "$socket" ] && [ ! -L "$socket" ] && ! mounted /desktop || {
    echo "desktop mount or socket already in use" >&2; exit 1;
}
mkdir "$state"
trap 'detach' EXIT
mount -t squashfs -o ro,nodev,nosuid "$device" /desktop
mount -t tmpfs -o mode=755,nodev,nosuid tmpfs "$state"
mkdir "$state/user"
chmod 700 "$state/user"
chown 1001:1001 "$state/user"
mount -o bind "$state" /desktop/run
mount -t tmpfs -o mode=1777,nodev,nosuid tmpfs /desktop/tmp
for dir in dev dev/pts proc sys; do mount -o bind "/$dir" "/desktop/$dir"; done
mkdir "$group"
(
    exec 9>&-
    echo 0 > "$group/cgroup.procs"
    exec env -i PATH=/bin:/usr/bin:/sbin:/usr/sbin DESKTOP_BACKEND="${DESKTOP_BACKEND:-niri}" \
        chroot /desktop /usr/bin/bonsai-session
) </dev/null > /run/agentos/desktop.log 2>&1 &
session=$!
i=0
while [ ! -S "$state/user/ui.sock" ]; do
    i=$((i+1))
    if [ "$i" -ge 200 ] || ! kill -0 "$session" 2>/dev/null; then
        echo "desktop did not attach, see /run/agentos/desktop.log" >&2
        exit 1
    fi
    sleep 0.1
done
# Pin the listening inode before accepting requests. A desktop process can
# replace its own runtime path, but cannot redirect the operator's connection.
: > "$socket"
mount -o bind "$state/user/ui.sock" "$socket"
test -S "$socket"
trap - EXIT
