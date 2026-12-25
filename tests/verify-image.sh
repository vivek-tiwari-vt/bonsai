#!/bin/sh
set -eu
case "$1" in
    size)
        check_size() {
            bytes=$(wc -c < "$1")
            printf '%s %s bytes (limit %s)\n' "$1" "$bytes" "$2"
            [ "$bytes" -gt 0 ] && [ "$bytes" -le "$2" ] || exit 1
        }
        case $(uname -m) in
            aarch64) check_size build/rootfs.squashfs 2097151 ;;
            *) check_size build/rootfs.squashfs 25000000 ;;
        esac
        check_size build/agentd 5000000
        ;;
    deps)
        root=$(mktemp -d)
        trap 'rm -rf "$root"' EXIT
        unsquashfs -no-progress -d "$root/image" build/rootfs.squashfs
        cmp "$root/image/sbin/agentd" build/agentd
        find "$root/image" -type f -perm /111 > "$root/files"
        test -s "$root/files"
        while read -r binary; do
            if [ "$binary" = "$root/image/sbin/desktop-mode" ]; then
                grep -qx '#!/bin/sh' "$binary"
                sh -n "$binary"
                continue
            fi
            readelf -h -l -d "$binary" > "$root/elf"
            if grep -Eq 'INTERP|NEEDED' "$root/elf"; then
                echo "Dynamic dependency in $binary" >&2
                exit 1
            fi
            echo "Static: ${binary#"$root/image"}"
        done < "$root/files"
        ;;
    *) exit 2 ;;
esac
