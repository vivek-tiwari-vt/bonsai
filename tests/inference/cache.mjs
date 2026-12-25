// Measure actual MCP wall time. Only the first generation counts as model work.
import assert from "node:assert/strict";
import {connect} from "./client.mjs";

const {client,generate} = await connect(process.env.BONSAI_INFERENCE_PORT ?? 11434,
  process.env.BONSAI_MODEL,60);
try {
  const context = await client.callTool({name:"sys.ai.context",
    arguments:{text:"Project math demo. The total is the product of price and quantity."}});
  assert(!context.isError);
  const args = {context_id:context.structuredContent.context_id,
    prompt:"What is the total for 3 items at 14 credits each? Reply with only the number.",max_tokens:64,reuse:true};
  const begin = performance.now();
  const first = await Promise.all([generate(args),generate(args)]);
  const firstPairMs = performance.now()-begin;
  assert.deepEqual(first.map(r=>r.structuredContent?.cache).sort(),["joined","miss"]);
  assert.equal(first[0].content[0].text,first[1].content[0].text);
  const times = [];
  for (let i=0;i<100;i++) {
    const start = performance.now();
    const hit = await generate(args);
    times.push(performance.now()-start);
    assert.equal(hit.structuredContent.cache,"hit");
    assert.equal(hit.structuredContent.outputTokens,0);
    assert.equal(hit.content[0].text,first[0].content[0].text);
  }
  times.sort((a,b)=>a-b);
  console.log(JSON.stringify({model:first[0].structuredContent.model,firstPairMs,
    generations:1,joined:1,hits:times.length,medianMs:(times[49]+times[50])/2,p95Ms:times[94],maxMs:times[99]}));
} finally {
  await client.close();
}
