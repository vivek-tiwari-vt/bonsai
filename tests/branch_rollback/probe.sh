set -eu
test "$(cat /proc/1/comm)" = agentd
test "$(readlink /workspace)" = /run/agentos/current
cd /
export AGENTOS_TIMING=1
i=0
while [ "$i" -lt 500 ]; do
    echo "original-$i" > "/workspace/file-$i"
    i=$((i+1))
done
chown 1000:1000 /workspace/file-*
manifest() {
    (cd /workspace && sha256sum ./* > /tmp/files && sha256sum /tmp/files)
}
expected=$(manifest)
snap=$(agentctl checkpoint create baseline)
if agentctl checkpoint create baseline 2>/dev/null; then exit 1; fi
if agentctl branch rollback ../layers 2>/dev/null; then exit 1; fi
rm -rf /workspace/*
i=0
while [ "$i" -lt 500 ]; do
    echo "corrupt" > "/workspace/file-$i"
    i=$((i+1))
done
test "$(manifest)" != "$expected"
echo BEGIN_RESTORE
agentctl branch rollback "$snap"
actual=$(manifest)
test "$actual" = "$expected"
echo END_RESTORE
echo "restored_sha256=$actual"
branches=$(agentctl branch spawn "$snap" --count 10)
set -- $branches
test "$#" = 10
winner=$1
jobs=
for id in "$@"; do
    agentd run --branch "$id" /bin/sh -ec '
        test ! -e /run/agentos/views
        test ! -e /workspace/winner
        echo "$1" > /workspace/winner
        printf "edit\000!" > file-0
        rm file-1
    ' sh "$id" &
    jobs="$jobs $!"
done
for pid in $jobs; do wait "$pid"; done
for id in "$@"; do
    test "$(cat "/run/agentos/views/$id/winner")" = "$id"
done
test "$(manifest)" = "$expected"
agentctl branch diff "$winner" > /tmp/diff
cat /tmp/diff
for word in created modified deleted; do
    grep -q "\"change\":\"$word\"" /tmp/diff
done
grep -Fq '"inserted":[101,100,105,116,0,33]' /tmp/diff
shift
for id in "$@"; do agentctl branch discard "$id"; done
agentctl branch commit "$winner"
test "$(cat /workspace/winner)" = "$winner"
test ! -f /workspace/file-1
agentctl checkpoint create next
rm /workspace/winner
agentctl branch rollback next
test "$(cat /workspace/winner)" = "$winner"
test ! -f /workspace/file-1
printf "AGENTOS_%s\n" BRANCH_OK
