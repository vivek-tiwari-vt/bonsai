set -eu
test "$(cat /proc/1/comm)" = agentd
test -S /run/agentos/mcp.sock
test "$(stat -c %a /run/agentos/mcp.sock)" = 600
cd /
call() {
    reply=$({
        echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"probe","version":"1"}}}'
        echo '{"jsonrpc":"2.0","method":"notifications/initialized"}'
        printf '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$1" "$2"
    } | /bin/mcp-sysbus --stdio | tail -1)
    case "$reply" in
        *'"isError":false'*) ;;
        *) echo "failed $1 $reply" >&2; exit 1 ;;
    esac
}
call sys.proc.memory '{}'
echo "$reply" | grep -Eq '"used_bytes":[1-9][0-9]*'
call sys.state.checkpoint '{"label":"mcp-test"}'
call sys.state.branch '{"snapshot":"mcp-test","count":5}'
ids=$(echo "$reply" | sed -n 's/.*"branches":\[\([^]]*\)\].*/\1/p' | tr -d '"' | tr , ' ')
set -- $ids
test "$#" = 5
pids=
for id in "$@"; do
    (
        call sys.proc.run "{\"branch\":\"$id\",\"program\":\"/bin/sh\",\"args\":[\"-c\",\"echo $id > result.txt && sleep 1\"]}"
        echo "$reply" | grep -q '"exit_code":0'
    ) &
    pids="$pids $!"
done
overlap=0
for tick in $(seq 1 100); do
    overlap=$(grep -l 'populated 1' /sys/fs/cgroup/session-*/cgroup.events 2>/dev/null | wc -l)
    test "$overlap" -ge 5 && break
    sleep 0.01
done
for pid in $pids; do wait "$pid"; done
test "$overlap" -ge 5
for id in "$@"; do
    call sys.fs.read "{\"branch\":\"$id\",\"path\":\"result.txt\"}"
    echo "$reply" | grep -q "$id"
done
call sys.fs.write "{\"branch\":\"$1\",\"path\":\"example.json\",\"content\":\"{\\\"items\\\":[{\\\"name\\\":null}]}\"}"
call sys.fs.patch "{\"branch\":\"$1\",\"path\":\"example.json\",\"pointer\":\"/items/0/name\",\"value\":\"updated\"}"
call sys.fs.index "{\"branch\":\"$1\",\"paths\":[\"example.json\",\"result.txt\"]}"
call sys.fs.search "{\"branch\":\"$1\",\"query\":\"updated\"}"
echo "$reply" | grep -Fq '"path":"example.json"'
test ! -e /workspace/example.json
agentd run --branch "$1" /bin/sh -ec '
    mkdir -p tools/demo/bin
    printf "#!/bin/sh\necho BONSAI_TOOL_OK\n" > tools/demo/bin/bonsai-demo
    chmod 755 tools/demo/bin/bonsai-demo
'
call sys.pkg.attach "{\"branch\":\"$1\",\"name\":\"demo\"}"
call sys.pkg.list "{\"branch\":\"$2\"}"
echo "$reply" | grep -Fq '"packages":[]'
call sys.proc.run "{\"branch\":\"$1\",\"program\":\"/bin/sh\",\"args\":[\"-c\",\"bonsai-demo\"]}"
echo "$reply" | grep -q BONSAI_TOOL_OK
call sys.state.diff "{\"branch\":\"$1\"}"
echo "$reply" | grep -q result.txt
for id in "$2" "$3" "$4" "$5"; do
    call sys.state.discard "{\"branch\":\"$id\"}"
done
call sys.state.commit "{\"branch\":\"$1\"}"
test "$(cat /workspace/result.txt)" = "$1"
call sys.pkg.list '{}'
echo "$reply" | grep -Fq '"packages":["demo"]'
call sys.pkg.detach '{"name":"demo"}'
agentd run /bin/sh -c '! command -v bonsai-demo'
call sys.state.rollback '{"snapshot":"mcp-test"}'
test ! -e /workspace/example.json
test ! -e /workspace/.bonsai-packages.json
call sys.flight.logs '{"limit":8}'
echo "$reply" | grep -q '"op":'
call sys.proc.spawn '{"program":"/bin/sh","args":["-c","while :; do :; done"],"idle_ms":200}'
job=$(echo "$reply" | sed -n 's/.*"structuredContent":{.*"id":\([0-9]*\).*/\1/p')
test -n "$job"
params="{\"id\":$job}"
sleep 1
sample() {
    call sys.proc.inspect "$params"
    echo "$reply" | grep -q '"frozen":true'
    cpu=$(echo "$reply" | sed -n 's/.*"cpu_us":\([0-9]*\).*/\1/p')
    test -n "$cpu"
}
sample
before=$cpu
sleep 1
sample
test "$before" = "$cpu"
call sys.proc.wake "$params"
echo "$reply" | grep -q '"frozen":false'
wake=$(echo "$reply" | sed -n 's/.*"transition_us":\([0-9]*\).*/\1/p')
call sys.proc.stop "$params"
call sys.proc.inspect "$params"
echo "$reply" | grep -q '"running":false'
call sys.state.checkpoint '{"label":"mcp-after-stop"}'
echo "frozen_cpu_delta_us=$((cpu-before)) wake_us=$wake"
test "$wake" -lt 25000
echo AGENTOS_MCP_OK
