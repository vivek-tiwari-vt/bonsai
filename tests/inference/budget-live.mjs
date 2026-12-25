// Requires a dedicated, preloaded, offline Qwen Ollama daemon (docs/inference.md).
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { generateForJob } from "../../tools/inference-job.mjs";
import { connect } from "./client.mjs";
import { guest } from "../external_mcp/guest.mjs";

const port = Number(process.env.BONSAI_INFERENCE_PORT);
assert(Number.isInteger(port) && port > 0, "Set the dedicated BONSAI_INFERENCE_PORT");
const defaults = {slots:1,priority:1,outputTokens:192,spendMicros:100000,maxVramBytes:1024**3};
const policy = {
  digest:"4ff64a7f502a08b7616edb8ca0a79eb1853fc363d842b7df4b46915d11a3fb09",
  slots:2,inputMicros:1,outputMicros:2,
  agents:[{...defaults,id:"blocked",maxVramBytes:1},
    {...defaults,id:"a"}, {...defaults,id:"b",priority:2}, {...defaults,id:"helper"}],
};
const {client,generate} = await connect(port,undefined,0,undefined,policy);
try {
  const denied = await generate({agent:"blocked",prompt:"test",max_tokens:12});
  assert(denied.isError && denied.content[0].text.includes("GPU memory"),JSON.stringify(denied));
  const start = performance.now();
  const results = await Promise.all(Array.from({length:32},async (_,i)=>{
    const reply = await generate({agent:i%2?"a":"b",prompt:"Write a recursive factorial function named f"+i,max_tokens:12});
    assert(!reply.isError,reply.content[0].text);
    return reply.structuredContent;
  }));
  const wallMs = performance.now()-start;
  const usage = await Promise.all(["a","b"].map(async (agent,i)=>{
    const {structuredContent:account} = await client.callTool({name:"sys.ai.budget",arguments:{agent}});
    const rows = results.filter((_,j)=>j%2!==i);
    assert.equal(account.usedTokens,rows.reduce((s,r)=>s+r.outputTokens,0));
    assert.equal(account.spentMicros,rows.reduce((s,r)=>s+r.promptTokens+2*r.outputTokens,0));
    assert.equal(account.active+account.heldMicros+account.heldTokens+account.queued,0);
    return account.usedTokens;
  }));
  const tokens = usage[0]+usage[1];
  console.log(JSON.stringify({requests:results.length,slots:2,vramRefusals:1,usage,wallMs,
    vramBytes:Math.max(...results.map(r=>r.vramBytes)),tokensPerSecond:1000*tokens/wallMs}));
  if (process.env.BONSAI_TEST_GUEST === "1") {
    const vm = guest({VCPUS:"1",GUEST_RAM:"128M"});
    try {
      await vm.client.connect(vm.transport,{timeout:15000});
      const {id} = await vm.call("sys.proc.spawn",{program:"/bin/sleep",args:["60"],
        idle_ms:60000,cpu_millicores:500,cpu_reserve_millicores:20});
      const inspect = () => vm.call("sys.proc.inspect",{id});
      let job = await inspect();
      for (let n=0;!job.pid && n<50;n++) {
        await delay(20);
        job = await inspect();
      }
      assert(job.pid > 1);
      const result = await generateForJob(vm.client,job,{callTool:async (...args)=>{
        const state = await inspect();
        assert(state.waiting_model && state.cpu_effective_millicores === 20);
        return client.callTool(...args);
      }},{agent:"helper",prompt:"Name a primary color",max_tokens:12});
      assert(!result.isError,result.content[0].text);
      assert.equal((await inspect()).waiting_model,false);
      await vm.call("sys.proc.stop",{id});
      console.log(JSON.stringify({kind:"wait_model",floor:20,restored:true,tokens:result.structuredContent.outputTokens}));
    } finally { await vm.client.close(); }
  }
} finally {
  await client.close();
}
