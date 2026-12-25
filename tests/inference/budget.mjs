import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { connect } from "./client.mjs";
import { generateForJob } from "../../tools/inference-job.mjs";

const model = "fixture:tiny";
const digest = "a".repeat(64);
const defaults = {slots:1,priority:1,outputTokens:1000,spendMicros:1e6,maxVramBytes:800};
const policy = {digest,slots:2,inputMicros:1,outputMicros:2,agents:[
  {...defaults,id:"low"}, {...defaults,id:"high",priority:20}, {...defaults,id:"mid",priority:10},
  {...defaults,id:"tokens",slots:2,outputTokens:6}, {...defaults,id:"cash",spendMicros:4104},
]};
const loaded = {model,digest,size_vram:800,context_length:4096};
let models;
const requests = [], held = new Map();
const server = createServer(async (req,res) => {
  if (req.url === "/api/ps") {
    assert.equal(req.method,"GET");
    if (models === null) return res.end(JSON.stringify({models:[loaded]})+"\n{}");
    return res.end(JSON.stringify({models}));
  }
  if (req.url === "/api/show") {
    return res.end(JSON.stringify({details:{format:"gguf"},model_info:{"general.architecture":"fixture"},capabilities:["completion"]}));
  }
  assert.equal(req.url,"/api/generate");
  let body = "";
  for await (const chunk of req) body += chunk;
  const {prompt} = JSON.parse(body);
  requests.push(prompt);
  const reply = () => res.end(JSON.stringify({model,response:"ok",done:true,done_reason:"stop",
    prompt_eval_count:prompt === "bad" ? 4097 : 8,eval_count:2,eval_duration:1234}));
  if (!prompt.startsWith("hold")) return reply();
  held.set(prompt,reply);
  res.once("close",()=>held.delete(prompt));
});

async function until(condition) {
  const start = performance.now();
  while (!await condition()) {
    assert(performance.now()-start < 5000,"timed out awaiting fixture");
    await delay(10);
  }
}

server.listen(0,"127.0.0.1");
await once(server,"listening");
try {
  for (const invalid of [{...policy,slots:3},{...policy,agents:[...policy.agents,policy.agents[0]]},
    {...policy,outputMicros:0},{...policy,agents:[]},{...policy,unexpected:true}]) {
    const startup = spawnSync(process.execPath,[fileURLToPath(new URL("../../tools/inference.mjs",import.meta.url))],{
      env:{BONSAI_INFERENCE_PORT:String(server.address().port),BONSAI_INFERENCE_POLICY:JSON.stringify(invalid)},
      encoding:"utf8",timeout:5000,
    });
    assert.equal(startup.status,1);
    assert.match(startup.stderr,/ZodError|Invalid agent policy/);
  }
  const {client,generate} = await connect(server.address().port,model,30,undefined,policy);
  const run = (agent,prompt,signal) => generate({agent,prompt,max_tokens:4},{signal});
  const budget = async agent => (await client.callTool({name:"sys.ai.budget",arguments:{agent}})).structuredContent;
  const denied = (result,reason) => assert(result.isError && result.content[0].text.includes(reason),JSON.stringify(result));
  try {
    assert((await generate({prompt:"x"})).isError);
    assert((await generate({agent:"low",prompt:"x",priority:99})).isError);
    denied(await run("unknown","x"),"Unknown agent");
    for (models of [null,[],[loaded,loaded],[{}],[{...loaded,size_vram:0}],[{...loaded,digest:"x"}],
      [{...loaded,model:"other"}],[{...loaded,context_length:1024}]]) {
      denied(await run("low","x"),"telemetry");
    }
    models = [{...loaded,size_vram:801}];
    denied(await run("low","x"),"GPU memory");
    assert.equal((await budget("low")).spentMicros,0);
    assert.equal(requests.length,0);
    models = [loaded];

    // Reserve before the provider replies. A second slot cannot overspend.
    const first = run("tokens","hold-token");
    await until(()=>held.has("hold-token"));
    assert.equal((await budget("tokens")).heldTokens,4);
    denied(await run("tokens","second"),"budget");
    held.get("hold-token")();
    assert.equal((await first).structuredContent.chargedMicros,12);
    assert.equal((await run("tokens","second")).structuredContent.outputTokens,2);
    denied(await run("tokens","third"),"budget");
    assert.equal((await run("cash","first")).structuredContent.vramBytes,800);
    denied(await run("cash","second"),"budget");
    denied(await run("low","bad"),"Invalid");
    assert.equal((await budget("low")).spentMicros,4104);

    const active = new AbortController();
    const stopped = assert.rejects(run("mid","hold-aborted",active.signal));
    await until(()=>held.has("hold-aborted"));
    active.abort();
    await stopped;
    await until(async ()=>(await budget("mid")).active===0);
    assert.equal((await budget("mid")).spentMicros,4104);

    const left = run("low","hold-left");
    await until(()=>held.has("hold-left"));
    const same = run("low","same");
    const right = run("high","hold-right");
    await until(()=>held.has("hold-right"));
    assert.equal((await budget("low")).queued,1);
    const cancelled = new AbortController();
    const removed = assert.rejects(run("mid","cancelled",cancelled.signal));
    const pending = [run("mid","one"),run("mid","two"),run("high","urgent")];
    await until(async ()=>(await budget("mid")).queued===3);
    cancelled.abort();
    await removed;
    await until(async ()=>(await budget("mid")).queued===2);
    assert.equal((await budget("mid")).heldMicros,8208);
    held.get("hold-right")();
    assert((await Promise.all([right,...pending])).every(r=>!r.isError));
    assert.deepEqual(requests.slice(-3),["urgent","one","two"]);
    held.get("hold-left")();
    await Promise.all([left,same]);
    assert.equal((await budget("mid")).spentMicros,4104+24);

    const blocker = run("low","hold-burst");
    await until(()=>held.has("hold-burst"));
    const burst = Promise.all(Array.from({length:128},(_,i)=>run("low","burst"+i)));
    await until(async ()=>(await budget("low")).queued===32);
    // A full queue belonging to one saturated account must not strand a free slot.
    assert(!(await run("high","urgent")).isError);
    held.get("hold-burst")();
    await blocker;
    const responses = await burst;
    assert.equal(responses.filter(r=>!r.isError).length,32);
    responses.filter(r=>r.isError).forEach(r=>denied(r,"busy"));
    assert.equal((await budget("low")).heldTokens,0);

    const reuse = agent => generate({agent,prompt:"shared",max_tokens:4,reuse:true});
    const before = (await budget("low")).usedTokens;
    assert.equal((await reuse("low")).structuredContent.cache,"miss");
    assert.equal((await reuse("low")).structuredContent.cache,"hit");
    assert.equal((await budget("low")).usedTokens,before+2);
    assert.equal((await reuse("high")).structuredContent.cache,"miss");

    const calls = [];
    const guest = {callTool:async ({name,arguments:{id,pid,wait_ms}})=>{
      assert.equal(name,"sys.proc.wait_model");
      assert.deepEqual({id,pid},{id:1,pid:10});
      calls.push(wait_ms);
      return {structuredContent:{waiting_model:wait_ms>0}};
    }};
    const ask = (engine=client) => generateForJob(guest,{id:1,pid:10},engine,
      {agent:"low",prompt:"test",max_tokens:4});
    assert(!(await ask()).isError);
    await assert.rejects(ask({callTool:async ()=>{ throw Error("disconnected"); }}), /disconnected/);
    assert.deepEqual(calls,[60000,0,60000,0]);
    guest.callTool = async ()=>({isError:true});
    await assert.rejects(ask(),/enter model wait/);
    console.log(JSON.stringify({kind:"inference-fixture",burst:128,queued:32,busy:96,ok:true}));
  } finally { await client.close(); }
} finally {
  server.closeAllConnections();
  server.close();
}
