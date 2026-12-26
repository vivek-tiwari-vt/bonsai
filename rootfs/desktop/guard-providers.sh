#!/bin/sh
# Refuse provider changes until both the new command and its decoder are tested.
set -eu
stage=$(realpath "${1:?desktop stage required}")
[ "$stage" != / ] && [ -f "$stage/usr/lib/bonsai-image-guard.so" ] || exit 2
configs=/usr/share/glycin-loaders
helpers=/usr/libexec/glycin-loaders
# Glycin already implements XPM. Keep GTK from loading its legacy native
# module in the caller, and fail the build if another module is introduced.
pixbuf=/usr/lib/gdk-pixbuf-2.0/2.10.0
legacy="$stage$pixbuf/loaders/libpixbufloader-xpm.so"
if [ -f "$legacy" ]; then
    unlink "$legacy"
    chroot "$stage" /usr/bin/gdk-pixbuf-query-loaders --update-cache
fi
modules=$(find "$stage/usr/lib/gdk-pixbuf-2.0" -path '*/loaders/*' -print)
test -z "$modules"
awk '/^"/ { exit 1 }' "$stage$pixbuf/loaders.cache"
for tree in "$configs" "$helpers"; do
    files=$(find "$stage$tree" ! -type d -print)
    test "$(printf '%s\n' "$files" | wc -l)" -eq 2
done
for provider in glycin-image-rs glycin-svg; do
    config="$stage$configs/2+/conf.d/$provider.conf"
    path="$helpers/2+/$provider"
    helper="$stage$path"
    test -f "$config" && test ! -L "$config" || exit 1
    test -f "$helper" && test ! -L "$helper" && test -x "$helper" || exit 1
    awk -v expected="Exec=$path" '
        /^[[:space:]]*Exec[[:space:]]*=/ { if ($0 != expected) exit 1; commands++ }
        END { if (!commands) exit 1 }
    ' "$config"
    # Never ask the parent to pass the source directory alongside an SVG.
    sed -i '/^ExposeBaseDir=true$/d' "$config"
    awk '/^[[:space:]]*ExposeBaseDir/ { exit 1 }' "$config"
    patchelf --add-needed /usr/lib/bonsai-image-guard.so "$helper"
    patchelf --print-needed "$helper" | grep -Fxq /usr/lib/bonsai-image-guard.so
done
