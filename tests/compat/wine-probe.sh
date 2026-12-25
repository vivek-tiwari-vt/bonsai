set -eu
test "$(cat /proc/1/comm)" = agentd
test "$(cat /sys/block/vdb/serial)" = bonsai-desktop
test -c /dev/ntsync
# Wine's initial drive lookup fails with wall time at the Unix epoch.
test "$(date +%s)" -gt 1700000000
cd /
# No display server is needed for Wine's bundled command interpreter.
mount -t squashfs -o ro,nodev,nosuid /dev/vdb /desktop
trap 'umount /desktop/dev/pts /desktop/dev /desktop' EXIT
for dir in dev dev/pts; do mount -o bind "/$dir" "/desktop/$dir"; done
app=/desktop/usr/bin/bonsai-app
"$app" doctor wine
snapshot=$(agentctl checkpoint create before-wine)
branch=$(agentctl branch spawn "$snapshot" --count 1)
view=/run/agentos/views/$branch
base64 -d > "$view/wincheck.exe" <<'PE'
WINCHECK_PAYLOAD
PE
chown 1000:1000 "$view/wincheck.exe"
agentd run --branch "$branch" --desktop wine --version
agentd run --branch "$branch" --desktop cp /usr/lib/wine/aarch64-windows/cmd.exe cmd.exe
"$app" --branch "$branch" install org.bonsai.Cmd wine cmd.exe
reply=$(AGENT_MEMORY_BYTES=1073741824 "$app" --branch "$branch" run org.bonsai.Cmd /c 'echo BonsaiWindows&&wincheck.exe')
printf '%s\n' "$reply" | tr -d '\r' | grep -x BonsaiWindows
test "$(cat "$view/wincheck.txt")" = "Written by Windows ARM64"
test ! -e /workspace/wincheck.txt
agentd run --branch "$branch" --desktop du -sh .bonsai-apps/org.bonsai.Cmd/wine
test ! -e /workspace/.bonsai-apps
agentctl branch commit "$branch"
cat /workspace/wincheck.txt
echo
test "$(cat /workspace/wincheck.txt)" = "Written by Windows ARM64"
test -f /workspace/.bonsai-apps/org.bonsai.Cmd/wine/drive_c/windows/system32/kernel32.dll
agentctl branch rollback "$snapshot"
test ! -e /workspace/wincheck.txt
test ! -e /workspace/.bonsai-apps
printf 'AGENTOS_%s\n' WINE_OK
