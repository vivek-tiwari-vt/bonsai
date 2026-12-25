import assert from "node:assert/strict";
import {guest} from "./guest.mjs";

const {client,transport,call} = guest();
const run = (script,options={}) => call("sys.proc.run",{
  program:"/bin/sh",args:["-ec",script],...options,
});
try {
  await client.connect(transport,{timeout:15000});
  const check = await run(`
    test "$$" = 1
    test "$(id -u)" = 1000
    test "$HOME" = /workspace
    test "/dev/null" = "$(readlink /proc/1/fd/0)"
    test -z "$AGENT_REPORT_PEAK$AGENT_MEMORY_BYTES$AGENT_SHARED_FD$AGENT_CPU_US$AGENT_PIDS"
    test ! -e /run/agentos/mcp.sock
    test ! -e /sys/class/net/eth0
    grep -q '^Seccomp:[[:space:]]*2' /proc/1/status
    grep -q '^NoNewPrivs:[[:space:]]*1' /proc/1/status
    grep -q '^CapEff:[[:space:]]*0*$' /proc/1/status
    grep -q ' /proc proc ro,' /proc/mounts
    group=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
    read -r tasks < "$group/pids.current"
    test "$tasks" = 1
    read -r limit < "$group/pids.max"
    test "$limit" = 12
    touch /tmp/private
    exit 42`,{memory_profile:"launcher",pids_limit:12});
  assert.equal(check.exit_code,42,JSON.stringify(check));
  assert(check.memory_peak_bytes>0);
  // Both streams must drain beyond pipe capacity even if one producer
  // closes its pipe first. Only their independent 8 KiB tails are kept.
  const data = await run(`
    test ! -e /tmp/private
    head -c 1048576 /dev/zero | tr '\\000' A &
    out=$!
    head -c 1048576 /dev/zero | tr '\\000' B >&2
    wait "$out"`);
  assert.equal(data.exit_code,0,data.stderr.slice(-120));
  assert.equal(data.stdout,"A".repeat(8192));
  assert.equal(data.stderr,"B".repeat(8192));
  const missing = await call("sys.proc.run",{program:"/bin/absent"});
  assert.equal(missing.exit_code,1);
  assert.equal((await call("sys.proc.memory")).active_jobs,0);
  console.log("BONSAI_LAUNCHER_OK");
} finally {
  await client.close();
}
