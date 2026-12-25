// Offline MCP contract, including denied input, overload, provider failure and recovery.
import { strict as assert } from "node:assert";
import { createServer } from "node:http";
import { once } from "node:events";
import { connect } from "./client.mjs";

const model = "fixture:tiny";
const requests = [];
const stalled = [];
const full = Promise.withResolvers();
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
  const end = JSON.stringify({model,response:" two",done:true,prompt_eval_count:8,eval_count:2,eval_duration:1234});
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
      {prompt:"x",model:"other"}, {prompt:"x",url:"https://example.invalid"}]) {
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
    console.log("BONSAI_INFERENCE_OK");
  } finally {
    await client.close();
  }
} finally {
  server.closeAllConnections();
  server.close();
}
