set -eu
test "$(cat /proc/1/comm)" = agentd
cd /
app=/desktop/usr/bin/bonsai-app
if [ ! -x "$app" ]; then
    DESKTOP_BACKEND=virtual agentctl mode set headful || { cat /run/agentos/desktop.log; exit 1; }
    trap 'agentctl mode set headless' EXIT
fi
test -x "$app"
test -s /desktop/usr/lib/bonsai-image-guard.so
test -z "$(find /desktop/usr/lib/gdk-pixbuf-2.0 -path '*/loaders/*' -print)"
if grep -q ExposeBaseDir /desktop/usr/share/glycin-loaders/*/conf.d/*.conf; then exit 1; fi
for loader in /desktop/usr/libexec/glycin-loaders/*/*; do
    grep -aFq /usr/lib/bonsai-image-guard.so "$loader"
done
"$app" doctor
checkpoint=$(agentctl checkpoint create before-apps)
branch=$(agentctl branch spawn "$checkpoint" --count 1)
check_decoders() {
    agentd run --branch "$branch" --desktop /bin/sh -ec '
        test "$(id -u)" = 1000
        test ! -e /run/user/ui.sock
        test ! -e /run/user/wayland-0
        printf "%s\n" "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\"/></svg>" >/tmp/icon.svg
        printf "%s\n" "/* XPM */" "static char *icon[] = {" "\"1 1 1 1\"," "\"a c #123456\"," "\"a\"};" >/tmp/icon.xpm
        for image in /usr/share/icons/hicolor/16x16/apps/org.xfce.mousepad.png /tmp/icon.svg /tmp/icon.xpm; do
            out=/tmp/${image##*.}.pix
            if [ "$1" = missing ]; then
                if gdk-pixbuf-pixdata "$image" "$out" 2>/tmp/error; then exit 1; fi
                grep -Eq "Loader process exited early with status .127." /tmp/error || { cat /tmp/error; exit 1; }
                grep -Fq /usr/libexec/glycin-loaders/ /tmp/error
                test ! -s "$out"
            else
                gdk-pixbuf-pixdata "$image" "$out"
                test -s "$out"
            fi
        done
    ' sh "$1"
}
# In this disposable guest, temporarily hide the required ELF dependency.
# Every format must fail instead of choosing an unguarded decoder.
(
    guard=/desktop/usr/lib/bonsai-image-guard.so
    mount -o bind /dev/null "$guard"
    trap 'umount "$guard"' EXIT
    check_decoders missing
)
echo BONSAI_MISSING_GUARD_REJECTED
check_decoders present
agentd run --branch "$branch" --desktop /bin/sh -ec '
    for loader in /usr/libexec/glycin-loaders/*/*; do
        # A correctly linked helper refuses to start without a local RPC peer.
        code=0
        "$loader" --dbus-fd 3 3</etc/passwd || code=$?
        test "$code" = 125
    done
    echo BONSAI_DECODER_NO_PEER_REJECTED
    echo "<svg" >/tmp/bad.svg
    if gdk-pixbuf-pixdata /tmp/bad.svg /tmp/bad.pix 2>/tmp/error; then exit 1; fi
    test ! -s /tmp/bad.pix
    echo BONSAI_IMAGE_GUARD_OK
    cp /bin/busybox busybox
    cp /usr/bin/foot foot
    cp /usr/bin/mousepad mousepad
    cp /usr/bin/netsurf-gtk3 netsurf-gtk3
    echo "<!doctype html><title>Bonsai Preview</title><p>Offline test</p>" > preview.html
    ln -s /bin/busybox alias
'
if "$app" --branch "$branch" install ../escape native busybox 2>/dev/null; then exit 1; fi
if "$app" --branch "$branch" install BadLink native alias 2>/dev/null; then exit 1; fi
"$app" --branch "$branch" install org.bonsai.Tools native busybox
"$app" --branch "$branch" install org.bonsai.Terminal native foot
"$app" --branch "$branch" install org.bonsai.Editor native mousepad
"$app" --branch "$branch" install org.bonsai.Browser native netsurf-gtk3
if "$app" --branch "$branch" install org.bonsai.Tools native foot 2>/dev/null; then exit 1; fi
"$app" --branch "$branch" run org.bonsai.Tools sh -ec '
    test "$HOME" = /workspace/.bonsai-apps/org.bonsai.Tools/home
    test "$WINEPREFIX" = /workspace/.bonsai-apps/org.bonsai.Tools/wine
    test "$1" = "name with spaces"
    echo saved > "$HOME/preference"
' sh 'name with spaces'
"$app" --branch "$branch" run org.bonsai.Terminal --version
"$app" --branch "$branch" --wayland run org.bonsai.Terminal -T Branch /bin/sh -ec '
    test -S /run/user/wayland-0
    test ! -e /run/user/ui.sock
    echo launched > "$HOME/terminal"
    sleep 0.3
'
# The trusted console checks the compositor title and closes each unmodified
# document. The branch apps themselves receive only a display socket.
set -- /desktop/run/user/niri.wayland-*.sock
test "$#" -eq 1 && test -S "$1"
socket=${1#/desktop}
compositor() { NIRI_SOCKET="$socket" chroot /desktop /usr/bin/niri msg "$@"; }
check_window() {
    "$app" --branch "$branch" --wayland run "$1" "$2" &
    pid=$!
    tries=0
    while :; do
        focused=$(compositor --json focused-window)
        if echo "$focused" | grep -Fq "$3"; then break; fi
        tries=$((tries+1))
        if [ "$tries" -ge 40 ] || ! kill -0 "$pid" 2>/dev/null; then
            echo "Failed to display $2. Focused window $focused" >&2
            exit 1
        fi
        sleep 0.1
    done
    compositor action close-window
    wait "$pid"
    echo "Verified $1 with $3"
}
check_window org.bonsai.Editor /workspace/preview.html preview.html
check_window org.bonsai.Browser file:///workspace/preview.html 'Bonsai Preview'
test ! -e /workspace/.bonsai-apps
test ! -e /workspace/preview.html
agentctl branch commit "$branch"
"$app" run org.bonsai.Tools cat /workspace/.bonsai-apps/org.bonsai.Tools/home/preference | grep -qx saved
"$app" run org.bonsai.Tools cat /workspace/.bonsai-apps/org.bonsai.Terminal/home/terminal | grep -qx launched
"$app" run org.bonsai.Terminal --version
test -x /workspace/.bonsai-apps/org.bonsai.Editor/bin/mousepad
test -x /workspace/.bonsai-apps/org.bonsai.Browser/bin/netsurf-gtk3
test -f /workspace/preview.html
agentctl branch rollback "$checkpoint"
test ! -e /workspace/.bonsai-apps
test ! -e /workspace/preview.html
if "$app" run org.bonsai.Tools true 2>/dev/null; then exit 1; fi
agentctl mode set headless
trap - EXIT
test ! -e /desktop/usr/bin/bonsai-app
printf "AGENTOS_%s\n" COMPAT_OK
