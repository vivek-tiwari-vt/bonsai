// Offline MCP contract, including denied input, overload, provider failure and recovery.
import { strict as assert } from "node:assert";
import { createServer } from "node:http";
import { chmodSync, mkdtempSync, realpathSync, renameSync, rmSync } from "node:fs";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";
import { connect } from "./client.mjs";

const model = "fixture:tiny";
const requests = [];
const stalled = [];
const full = Promise.withResolvers();
const release = Promise.withResolvers();
const server = createServer(async (req, res) => {
  let body = "";
  for await (const chunk of req) body += chunk;
  const input = JSON.parse(body);
  assert.equal(input.model, model);
  assert.equal(req.method, "POST");
  assert.equal(req.headers.authorization, undefined);
  if (req.url === "/api/show") {
    res.end(JSON.stringify({details:{format:"gguf"},model_info:{"general.architecture":"fixture"},capabilities:["completion"]}));
    return;
  }
  assert.equal(req.url, "/api/generate");
  requests.push(input);
  const start = JSON.stringify({model,response:"one",done:false});
  const end = JSON.stringify({model,response:" two",done:true,prompt_eval_count:8,eval_count:2,eval_duration:1234,
    done_reason:input.prompt==="truncated"?"length":"stop"});
  if (input.prompt === "redirect") {
    res.writeHead(302, {location:"/unexpected"});
    return res.end();
  }
  if (input.prompt === "stalled") {
    stalled.push(res);
    if (stalled.length === 2) full.resolve();
    return;
  }
  if (input.prompt === "partial") return res.end(start);
  if (input.prompt === "error") return res.end(JSON.stringify({error:"private text"}));
  if (input.prompt === "public project\n\nshared") await release.promise;
  if (input.prompt === "cancel shared") await delay(100);
  res.write(start.slice(0,5));
  res.end(start.slice(5) + "\n" + end + "\n");
});
server.listen(0, "127.0.0.1");
await once(server, "listening");
try {
  const {client, generate} = await connect(server.address().port, model);
  try {
    assert.deepEqual((await client.listTools()).tools.map(t => t.name), ["sys.ai.generate"]);
    for (const invalid of [{prompt:""}, {prompt:"é".repeat(1600)}, {prompt:"x",max_tokens:513},
      {prompt:"x",model:"other"}, {prompt:"x",url:"https://example.invalid"}, {prompt:"x",reuse:true}]) {
      assert((await generate(invalid)).isError);
    }
    assert.equal(requests.length, 0);
    const active = Promise.all([generate({prompt:"stalled"}),generate({prompt:"stalled"})]);
    const timeout = setTimeout(() => full.reject(Error("Waiting for concurrent calls")), 3000);
    try { await full.promise; } finally { clearTimeout(timeout); }
    const burst = await Promise.all(Array.from({length:126}, () => generate({prompt:"burst"})));
    assert(burst.every(r => r.isError && r.content[0].text.includes("busy")));
    assert.equal(requests.length, 2);
    stalled.forEach(res => res.end());
    assert((await active).every(r => r.isError));
    for (const prompt of ["redirect","partial","error"]) {
      const denied = await generate({prompt});
      assert(denied.isError);
      assert(!JSON.stringify(denied).includes("private text"));
    }
    const ok = await generate({prompt:"allowed",max_tokens:16});
    assert.equal(ok.content[0].text, "one two");
    assert.equal(ok.structuredContent.outputTokens, 2);
    assert.deepEqual(requests.at(-1).options, {num_ctx:4096,num_predict:16,temperature:0});
  } finally {
    await client.close();
  }

  const first = await connect(server.address().port,model,60);
  const second = await connect(server.address().port,model,1);
  const share = (session,text) => session.client.callTool({name:"sys.ai.context",arguments:{text}});
  try {
    const {context_id} = (await share(first,"public project")).structuredContent;
    const pair = {prompt:"shared",context_id,reuse:true};
    const before = requests.length;
    // Hold the provider until the 33rd call gets its busy response.
    const safety = setTimeout(()=>release.resolve(),5000);
    const results = await Promise.all(Array.from({length:33},async () => {
      const result = await first.generate(pair);
      if (result.isError) release.resolve();
      return result;
    }));
    clearTimeout(safety);
    assert.equal(requests.length,before+1);
    assert.equal(requests.at(-1).prompt,"public project\n\nshared");
    assert.equal(results.filter(r=>r.structuredContent?.cache==="joined").length,31);
    assert.equal(results.filter(r=>r.isError && r.content[0].text==="Local inference busy").length,1);
    assert.equal((await first.generate(pair)).structuredContent.cache,"hit");
    assert((await second.generate(pair)).isError);
    assert.equal(requests.length,before+1);
    assert.equal((await first.generate({...pair,max_tokens:24})).structuredContent.cache,"miss");
    assert.equal((await first.generate({...pair,prompt:"different"})).structuredContent.cache,"miss");
    assert.equal((await first.generate({...pair,reuse:false})).structuredContent.cache,undefined);
    assert.equal(requests.length,before+4);
    for (const prompt of ["partial","error","redirect","truncated"]) {
      const n = requests.length;
      for(let i=0;i<2;i++) {
        const r = await first.generate({prompt,reuse:true});
        assert(prompt==="truncated" ? r.structuredContent.truncated : r.isError);
      }
      assert.equal(requests.length,n+2);
    }
    const stop = new AbortController();
    const args = {prompt:"cancel shared",reuse:true};
    const n = requests.length;
    const cancelled = first.generate(args,{signal:stop.signal});
    const survivor = first.generate(args);
    const rejected = assert.rejects(cancelled);
    await delay(20);
    stop.abort();
    await rejected;
    assert.equal((await survivor).content[0].text,"one two");
    assert.equal(requests.length,n+1);
    assert.equal((await first.generate(args)).structuredContent.cache,"hit");
    // Replacing all cache slots evicts both content and reply references.
    for(let i=0;i<16;i++) {
      await share(first,"prefix"+i);
      assert.equal((await first.generate({prompt:String(i),reuse:true})).structuredContent.cache,"miss");
    }
    assert((await first.generate(pair)).isError);
    assert.equal((await first.generate(args)).structuredContent.cache,"miss");
    const brief = (await share(second,"public")).structuredContent.context_id;
    assert.equal((await second.generate(args)).structuredContent.cache,"miss");
    assert.equal((await second.generate(args)).structuredContent.cache,"hit");
    await delay(1050);
    assert((await second.generate({...args,context_id:brief})).isError);
    assert.equal((await second.generate(args)).structuredContent.cache,"miss");
  } finally {
    release.resolve();
    await Promise.all([first.client.close(),second.client.close()]);
  }
} finally {
  server.closeAllConnections();
  server.close();
}

// A local fixture verifies the engine contract without a real model or GPU.
const dir = mkdtempSync(realpathSync("/tmp")+"/bonsai-kv-");
const socket = dir+"/model.sock";
let calls = 0;
const engine = createServer(async (req,res) => {
  if (req.url === "/v1/models") {
    assert.equal(req.method,"GET");
    return res.end(JSON.stringify({data:[{id:model,owned_by:"llamacpp",meta:{n_ctx:4096}}],
      models:[{details:{format:"gguf"}}]}));
  }
  calls++;
  assert.equal(req.url,"/v1/chat/completions");
  let body = "";
  for await (const chunk of req) body += chunk;
  const input = JSON.parse(body);
  const prompt = input.messages[0].content;
  assert.equal(input.model,model);
  assert.equal(input.cache_prompt,prompt.startsWith("test project\n\n"));
  assert.equal(input.stream,false);
  const cache_n = input.cache_prompt ? 96 : 0;
  res.end(JSON.stringify({model,choices:[{message:{content:"out"},finish_reason:"stop"}],
    usage:{prompt_tokens:100,completion_tokens:2},
    timings:{cache_n,prompt_n:prompt.endsWith("invalid")?100:100-cache_n,
      predicted_n:2,prompt_ms:1.5,predicted_ms:1}}));
});
try {
  engine.listen(socket);
  await once(engine,"listening");
  const {client,generate} = await connect(11434,model,60,socket);
  try {
    const {context_id} = (await client.callTool({name:"sys.ai.context",
      arguments:{text:"test project"}})).structuredContent;
    assert.equal((await generate({prompt:"single"})).structuredContent.kvReusedTokens,0);
    const args = {context_id,prompt:"first",reuse:true};
    assert.equal((await generate(args)).structuredContent.kvReusedTokens,96);
    assert.equal((await generate({...args,prompt:"second"})).structuredContent.evaluatedTokens,4);
    assert.equal((await generate(args)).structuredContent.cache,"hit");
    assert((await generate({...args,prompt:"invalid"})).isError);
    assert((await generate({...args,cache_prompt:true})).isError);
    chmodSync(dir,0o500);
    assert((await generate(args)).isError);
    chmodSync(dir,0o700);
    renameSync(socket,dir+"/old.sock");
    const replacement = createServer();
    replacement.listen(socket);
    try {
      await once(replacement,"listening");
      assert((await generate(args)).isError);
      assert.equal(calls,4);
    } finally { replacement.close(); }
  } finally { await client.close(); }
} finally {
  engine.closeAllConnections();
  engine.close();
  rmSync(dir,{recursive:true,force:true});
}
await import("./budget.mjs");
console.log("BONSAI_INFERENCE_OK");
