import assert from "node:assert/strict";
import {setTimeout as delay} from "node:timers/promises";
import {guest} from "./guest.mjs";

const {client,transport,call} = guest();
const rounds = Number(process.env.BREAKER_ROUNDS || 1);
assert(Number.isSafeInteger(rounds) && rounds > 0 && rounds <= 100);
const cases = [
  ["wall_ms",100,"while :; do :; done"],
  ["output_bytes",10,"printf hello; printf world >&2; sleep 30"],
  ["repeat_lines",3,"printf 'loop\\nloop\\nloop\\n' >&2; sleep 30"],
];
try {
  await client.connect(transport,{timeout:15000});
  for (const invalid of [{wall_ms:24},{wall_ms:86400001},{repeat_lines:1},{output_bytes:0}]) {
    await assert.rejects(call("sys.proc.spawn",{program:"/bin/true",...invalid}),/Invalid tool arguments/);
  }
  for (let round=1; round<=rounds; round++) {
    for (const [reason,limit,script] of cases) {
      const start=performance.now();
      const job=await call("sys.proc.run",{program:"/bin/sh",args:["-ec",script],idle_ms:60000,[reason]:limit});
      const trippedMs=performance.now()-start;
      assert.equal(job.breaker,reason);
      assert.equal(job.frozen,true);
      const ref={id:job.id};
      const denied=await client.callTool({name:"sys.proc.wake",arguments:ref});
      assert.equal(denied.isError,true);
      assert.match(denied.content[0].text,/acknowledge/);
      await delay(50);
      const after=await call("sys.proc.inspect",ref);
      assert.equal(after.cpu_us,job.cpu_us);
      assert.equal(after.frozen,true);
      const wake=await call("sys.proc.wake",{...ref,acknowledge:true});
      assert.equal(wake.frozen,false);
      assert.equal(wake.breaker,undefined);
      if (reason==="wall_ms") {
        await delay(175);
        assert.equal((await call("sys.proc.inspect",ref)).breaker,reason);
      }
      assert.equal((await call("sys.proc.stop",ref)).running,false);
      console.log(JSON.stringify({kind:"breaker",name:reason,round,trippedMs,ok:true}));
    }
    const parallel=await Promise.all(Array.from({length:8},()=>call("sys.proc.spawn",{
      program:"/bin/sh",args:["-ec","yes tick"],repeat_lines:10,idle_ms:60000,
    })));
    for (const {id} of parallel) {
      let state;
      for(let n=0;n<100;n++) {
        state=await call("sys.proc.inspect",{id});
        if(state.frozen) break;
        await delay(10);
      }
      assert.equal(state.breaker,"repeat_lines");
      assert.equal(state.frozen,true);
      assert(state.stdout.length<=8192);
      await call("sys.proc.stop",{id});
    }
    assert.equal((await call("sys.proc.memory")).reserved_bytes,0);
    console.log(JSON.stringify({kind:"breaker",name:"parallel",round,count:parallel.length,ok:true}));
  }
} finally {
  await client.close();
}
