import assert from "node:assert/strict";
import {setTimeout as delay} from "node:timers/promises";
import {guest} from "./guest.mjs";

const {client,transport,call} = guest();
try {
  await client.connect(transport,{timeout:15000});
  const publish = content => call("sys.mem.publish",{content});
  await assert.rejects(publish("€".repeat(11000)), /Invalid tool arguments|limit/);
  const text = "data".repeat(8192);
  const grant = await publish(text);
  assert.equal(grant.bytes,32768);
  const others = [];
  for (let i=1;i<8;i++) others.push((await publish("other")).shared_id);
  await assert.rejects(publish("overflow"),/limit/);
  for (const shared_id of others) await call("sys.mem.release",{shared_id});
  const probe = `
    test -z "$AGENT_SHARED_FD"
    test -r "$BONSAI_SHARED_PATH"
    if (echo changed > "$BONSAI_SHARED_PATH") 2>/dev/null; then exit 1; fi
    test "$(wc -c < "$BONSAI_SHARED_PATH")" = 32768
    echo ready
    while test ! -e go; do sleep .05; done
    head -c 4 "$BONSAI_SHARED_PATH"`;
  const args = {program:"/bin/sh",args:["-ec",probe],idle_ms:60000,
    memory_limit_bytes:8*1024**2,memory_profile:"reader",shared_id:grant.shared_id};
  const readers = [];
  for(let i=0;i<4;i++) readers.push((await call("sys.proc.spawn",args)).id);
  async function check(id, ready) {
    for(let i=0;i<100;i++) {
      const job = await call("sys.proc.inspect",{id});
      if (ready && job.running && job.stdout === "ready\n") return;
      if (!job.running) {
        assert(!ready && job.exit_code===0,JSON.stringify(job));
        assert.equal(job.stdout,"ready\ndata");
        assert(job.memory_peak_bytes>0);
        return;
      }
      await delay(10);
    }
    assert.fail("Reader timed out");
  }
  for (const id of readers) await check(id,true);
  const isolated = await call("sys.proc.run",{program:"/bin/sh",
    args:["-ec",'test -z "$BONSAI_SHARED_PATH"; if ls -l /proc/self/fd | grep bonsai-context; then exit 1; fi']});
  assert.equal(isolated.exit_code,0,isolated.stderr);
  await call("sys.mem.release",{shared_id:grant.shared_id});
  await assert.rejects(call("sys.proc.spawn",args),/no such shared/);
  await call("sys.fs.write",{path:"go",content:"go"});
  for (const id of readers) await check(id,false);
  console.log("BONSAI_SHARED_OK");
} finally {
  await client.close();
}
