#!/bin/sh
set -eu
version=6.12.123
digest=392e4f76ff9c70efabf4dc6d35ed340934b8b8c58e1c02fe8e19c53d842d37d5
archive=linux-$version.tar.xz
cache=${CACHE_DIR:-/cache}
src="$cache/linux-$version"
case $(uname -m) in
    aarch64) arch=arm64; image=Image ;;
    x86_64) arch=x86; image=bzImage ;;
    *) echo "Unsupported builder architecture" >&2; exit 1 ;;
esac
mkdir -p build "$cache"
if [ ! -f "$src/.extracted" ]; then
    if [ -f "build/$archive" ]; then
        cp "build/$archive" "$cache/$archive"
    else
        curl -fL --retry 3 -o "$cache/$archive" "https://cdn.kernel.org/pub/linux/kernel/v6.x/$archive"
    fi
    echo "$digest  $cache/$archive" | sha256sum -c -
    tar -xJf "$cache/$archive" -C "$cache"
    touch "$src/.extracted"
fi
out="$cache/obj-$version-$arch"
export KBUILD_BUILD_TIMESTAMP='1970-01-01 00:00:00 UTC' KBUILD_BUILD_USER=agentos KBUILD_BUILD_HOST=builder KBUILD_BUILD_VERSION=1
make -s -C "$src" O="$out" tinyconfig
(cd "$out" && "$src/scripts/kconfig/merge_config.sh" -m .config /src/kernel/microvm.config "/src/kernel/$arch.config")
make -s -C "$src" O="$out" olddefconfig
cat kernel/microvm.config "kernel/$arch.config" > "$out/required.config"
while read -r flag; do
    case "$flag" in
        CONFIG_*=y) grep -qx "$flag" "$out/.config" || { echo "Missing $flag" >&2; exit 1; } ;;
    esac
done < "$out/required.config"
make -s -C "$src" -j"${JOBS:-4}" O="$out" "$image"
cp "$out/arch/$arch/boot/$image" build/kernel
cp "$out/.config" build/kernel.config
