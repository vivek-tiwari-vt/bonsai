#!/bin/sh
# Only seatd and the fixed-choice namespace supervisor retain guest root.
set -eu
export XDG_RUNTIME_DIR=/run/user HOME=/run/user/home
mkdir -p "$HOME"
chown 1001:1001 "$HOME"
/usr/bin/bonsai-catalog &
case "${DESKTOP_BACKEND:-niri}" in
    niri)
        seatd -g desktop &
        export LIBSEAT_BACKEND=seatd
        exec su-exec 1001:1001 bonsai-session-guard dbus-run-session -- niri --config /etc/bonsai/niri.kdl ;;
    virtual)
        # A real Wayland server for software rendering in a VM without DRM.
        exec su-exec 1001:1001 bonsai-session-guard /bin/sh -ec '
            weston --backend=headless --renderer=pixman --shell=kiosk-shell.so --socket=bonsai --idle-time=0 &
            server=$!
            trap "kill $server || true" EXIT
            tries=0
            while [ ! -S "$XDG_RUNTIME_DIR/bonsai" ]; do
                tries=$((tries+1))
                [ "$tries" -lt 60 ] && kill -0 "$server" || exit 1
                sleep 0.1
            done
            export WAYLAND_DISPLAY=bonsai
            if [ -x /usr/bin/niri ]; then
                # Nested Niri gives the VM real toplevels and focus without a hardware seat.
                LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- niri --config /etc/bonsai/niri.kdl
            else
                /usr/bin/semantic-desktop --operator-only --socket /run/user/ui.sock --catalog /etc/bonsai/apps.json
            fi
        ' ;;
    *) echo 'expected DESKTOP_BACKEND=niri or virtual' >&2; exit 2 ;;
esac
