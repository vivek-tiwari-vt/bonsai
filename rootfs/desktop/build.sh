#!/bin/sh
# Run from the repository root in the isolated Alpine builder.
set -eu
export CARGO_HOME=/src/build/desktop-linux/cargo CARGO_TARGET_DIR=/src/build/desktop-linux/target
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
mkdir -p "$CARGO_HOME" "$CARGO_TARGET_DIR"
cargo build -j "${JOBS:-2}" --locked --manifest-path crates/semantic-desktop/Cargo.toml
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/etc/apk"
cp -R /etc/apk/keys /etc/apk/repositories "$stage/etc/apk/"
case "${1:-workstation}" in
    workstation)
        output=build/desktop.squashfs
        apk add --no-cache at-spi2-core-dev pkgconf
        mkdir -p "$stage/usr/bin"
        cc -Os -Wall -Wextra -Werror rootfs/desktop/widget.c -o "$stage/usr/bin/bonsai-widget" \
            $(pkg-config --cflags --libs atspi-2 gobject-2.0)
        set -- dbus at-spi2-core seatd niri mousepad netsurf mesa-egl mesa-gles mesa-dri-gallium pipewire ;;
    virtual)
        output=build/desktop-virtual.squashfs
        set -- ;;
    *) echo 'expected workstation or virtual' >&2; exit 2 ;;
esac
apk add --no-cache libseccomp-dev
apk --root "$stage" --initdb add --no-cache busybox musl libgcc su-exec libseccomp \
    libxkbcommon wayland-libs-client wayland-libs-cursor font-dejavu foot \
    weston weston-backend-headless weston-shell-kiosk "$@"
mkdir -p "$stage/etc/bonsai" "$stage/dev/pts" "$stage/run" "$stage/proc" "$stage/sys" "$stage/tmp"
chmod 755 "$stage"
echo 'desktop:x:1001:1001:Bonsai Desktop:/run/user/home:/bin/sh' >> "$stage/etc/passwd"
echo 'application:x:1002:1000:Bonsai App:/run/user/home:/bin/sh' >> "$stage/etc/passwd"
echo 'desktop:x:1001:' >> "$stage/etc/group"
install -m 755 "$CARGO_TARGET_DIR/debug/semantic-desktop" "$stage/usr/bin/"
install -m 755 rootfs/desktop/session.sh "$stage/usr/bin/bonsai-session"
cc -Os -Wall -Wextra -Werror rootfs/desktop/session-guard.c -lseccomp \
    -o "$stage/usr/bin/bonsai-session-guard"
cc -Os -Wall -Wextra -Werror rootfs/desktop/catalog.c -o "$stage/usr/bin/bonsai-catalog"
ln -s bonsai-catalog "$stage/usr/bin/bonsai-terminal"
sh rootfs/desktop/compat/install.sh "$stage"
install -m 644 rootfs/desktop/apps.json rootfs/desktop/niri.kdl "$stage/etc/bonsai/"
if [ -x "$stage/usr/bin/niri" ]; then
    ln -s bonsai-catalog "$stage/usr/bin/bonsai-editor"
    ln -s bonsai-catalog "$stage/usr/bin/bonsai-browser"
    chroot "$stage" /usr/bin/niri validate --config /etc/bonsai/niri.kdl
else
    echo '[{"name":"Terminal","kind":"native","target":"/usr/bin/bonsai-terminal"}]' > "$stage/etc/bonsai/apps.json"
fi
if [ "$output" = build/desktop.squashfs ] || [ -d "$stage/usr/libexec/glycin-loaders" ] ||
    [ -d "$stage/usr/share/glycin-loaders" ]; then
    # Jobs and desktop sessions cannot create Bubblewrap's namespaces. Require
    # guarded helpers for the entire packaged provider list, including editors.
    apk add --no-cache patchelf
    cc -Os -shared -fPIC -Wall -Wextra -Werror -Wl,-z,relro,-z,now,-z,noexecstack \
        rootfs/desktop/image-guard.c -lseccomp \
        -o "$stage/usr/lib/bonsai-image-guard.so"
    test -f "$stage/usr/lib/libseccomp.so.2"
    sh rootfs/desktop/guard-providers.sh "$stage"
fi
mksquashfs "$stage" "$output.part" -noappend -comp gzip -no-xattrs -no-progress -mem 64M -processors "${JOBS:-2}"
mv "$output.part" "$output"
