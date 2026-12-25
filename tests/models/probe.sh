set -eu
grep -q ' /models squashfs ro,nosuid,nodev,noexec' /proc/mounts
# The reader is a test-only binary from the fixture. Production model images contain data only.
for i in $(seq 1 50); do
    agentd run /bin/sh -ec 'test ! -w /models/weights; cp /models/reader /tmp/reader; chmod 700 /tmp/reader; exec /tmp/reader' &
done
for i in $(seq 1 60); do
    readers=$(pidof reader || true)
    set -- $readers
    if [ "$#" = 50 ]; then
        sleep 0.1
        break
    fi
    sleep 0.05
done
test "$#" = 50
set --
for pid in $readers; do set -- "$@" "/proc/$pid/smaps"; done
awk '
/^[[:xdigit:]]+-/ {weights=($NF=="/models/weights" && $2=="r--s")}
weights && /^Rss:/ {rss+=$2; readers++}
weights && /^Pss:/ {pss+=$2}
END {
    print "model_readers=" readers, "mapped_kib=" rss, "proportional_kib=" pss
    if (readers!=50 || rss!=50*4096 || pss<4000 || pss>4096) exit 1
}' "$@"
wait
echo AGENTOS_MODELS_OK
