#!/bin/sh
# Only the detached extension carries the launcher and optional runtime tools.
set -eu
stage=${1:?expected desktop staging directory}
[ -d "$stage/usr/bin" ] && [ "$stage" != / ] || exit 2
if [ -n "${BONSAI_RUNTIMES:-}" ]; then
    [ -x "$stage/usr/bin/niri" ] || { echo 'optional packages require the workstation build' >&2; exit 2; }
    set -f
    # Split only the requested package names and reject apk switches and paths.
    set -- $BONSAI_RUNTIMES
    [ "$#" -gt 0 ] || exit 2
    for kind do
        case "$kind" in
            nix|flatpak|wine) ;;
            *) echo "unsupported workstation package: $kind" >&2; exit 2 ;;
        esac
    done
    apk --root "$stage" add --no-cache "$@"
fi
echo 'agent:x:1000:1000:Bonsai Agent:/workspace:/bin/sh' >> "$stage/etc/passwd"
echo 'agent:x:1000:' >> "$stage/etc/group"
mkdir -p "$stage/workspace"
install -m 755 rootfs/desktop/compat/bonsai-app "$stage/usr/bin/bonsai-app"
