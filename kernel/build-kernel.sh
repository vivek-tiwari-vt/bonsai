#!/bin/sh
set -eu
case ${1:-microvm} in
    microvm|ram)
        version=6.12.123
        digest=392e4f76ff9c70efabf4dc6d35ed340934b8b8c58e1c02fe8e19c53d842d37d5
        target=build/kernel
        profile=/src/kernel/virtio.config
        if [ "${1:-}" = ram ]; then
            target=build/ram-kernel
            profile=/src/kernel/ram.config
        fi ;;
    workstation)
        version=6.18.71
        digest=d11c81147c62c5e79497a5b21c53e157cc76ffca768b677f52d8433664896536
        target=build/workstation-kernel
        profile="/src/kernel/virtio.config /src/kernel/workstation.config" ;;
    *) echo "unknown profile" >&2; exit 2 ;;
esac
archive=linux-$version.tar.xz
cache=${CACHE_DIR:-/cache}
src="$cache/linux-$version"
case $(uname -m) in
    aarch64) arch=arm64; image=Image ;;
    x86_64)
        [ "$target" != build/ram-kernel ] || { echo "RAM profile requires ARM64" >&2; exit 1; }
        arch=x86; image=bzImage ;;
    *) echo "Unsupported builder architecture" >&2; exit 1 ;;
esac
if [ "$arch" = x86 ] && [ "$target" = build/kernel ]; then
    profile="$profile /src/kernel/x86-headless.config"
fi
mkdir -p build "$cache"
if [ ! -f "$src/.extracted" ]; then
    if [ ! -f "build/$archive" ]; then
        curl -fL --retry 3 -o "build/$archive.part" "https://cdn.kernel.org/pub/linux/kernel/v6.x/$archive"
        mv "build/$archive.part" "build/$archive"
    fi
    echo "$digest  build/$archive" | sha256sum -c -
    tar -xJf "build/$archive" -C "$cache"
    touch "$src/.extracted"
fi
out="$cache/obj-$version-$arch"
if [ "$target" = build/ram-kernel ]; then out="$out-ram"; fi
export KBUILD_BUILD_TIMESTAMP='1970-01-01 00:00:00 UTC' KBUILD_BUILD_USER=agentos KBUILD_BUILD_HOST=builder KBUILD_BUILD_VERSION=1
make -s -C "$src" O="$out" tinyconfig
cat kernel/microvm.config "kernel/$arch.config" $profile > "$out/required.config"
(cd "$out" && "$src/scripts/kconfig/merge_config.sh" -m .config required.config)
make -s -C "$src" O="$out" olddefconfig
cp "$out/.config" "$target.config"
missing=0
while read -r flag; do
    case "$flag" in
        CONFIG_*=*) grep -qxF "$flag" "$out/.config" || { echo "Missing $flag" >&2; missing=1; } ;;
    esac
done < "$out/required.config"
[ "$missing" = 0 ] || exit 1
# MicroVM boot waits for trace_eval_sync to finish formatting tracepoint
# metadata. Optimize that object for speed and leave the rest optimized for size.
set -- "$image"
if [ "$target" != build/workstation-kernel ]; then
    set -- CFLAGS_trace_events.o=-O3 "$@"
fi
if [ "$arch" = x86 ] && [ "$target" = build/kernel ]; then
    # Call-depth tracking decodes and patches call sites during early boot.
    # Use the kernel's speed setting for that path without changing mitigation policy.
    set -- CFLAGS_callthunks.o=-O2 CFLAGS_alternative.o=-O2 CFLAGS_insn.o=-O2 "$@"
    # Ftrace walks the syscall metadata and resolves each symbol at boot.
    set -- CFLAGS_trace_syscalls.o=-O2 CFLAGS_kallsyms.o=-O2 "$@"
fi
make -s -C "$src" -j"${JOBS:-4}" O="$out" "$@"
# Preserve bzImage for QEMU and expose the uncompressed ELF to Firecracker.
if [ "$arch" = x86 ] && [ "$target" = build/kernel ]; then
    # Keep link symbols in the cache for diagnostics, outside the deployed image.
    objcopy --strip-unneeded "$out/vmlinux" build/vmlinux.tmp
    layout() {
        LC_ALL=C readelf -lW "$1" | awk '
            /^Entry point/ { print }
            $1 == "LOAD" || $1 == "NOTE" { print }
            $1 == "LOAD" { loaded++ }
            END { if (!loaded) exit 1 }'
    }
    original=$(layout "$out/vmlinux")
    stripped=$(layout build/vmlinux.tmp)
    [ "$original" = "$stripped" ] || { echo 'Changed kernel ELF layout' >&2; exit 1; }
    wc -c "$out/vmlinux" build/vmlinux.tmp
    mv build/vmlinux.tmp build/vmlinux
fi
cp "$out/arch/$arch/boot/$image" "$target.tmp"
mv "$target.tmp" "$target"
