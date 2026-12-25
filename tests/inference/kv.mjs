// Run against a dedicated llama.cpp socket. Never reuse controller replies.
import assert from "node:assert/strict";
import {connect} from "./client.mjs";

const socket = process.env.BONSAI_KV_SOCKET;
assert(socket,"Set BONSAI_KV_SOCKET to a project-private llama.cpp socket");
const {client,generate} = await connect(11434,process.env.BONSAI_MODEL,300,socket);
try {
  const text = Array.from({length:64},(_,i)=>`item_${i} = ${i*3} # credits per item`).join("\n");
  const {structuredContent:{context_id}} = await client.callTool({name:"sys.ai.context",arguments:{text}});
  async function run(item, shared) {
    const prompt = `item_${item} costs how many credits? Answer only the number.`;
    const args = shared ? {context_id,prompt} : {prompt:text+"\n\n"+prompt};
    const result = await generate({...args,reuse:false,max_tokens:12});
    assert(!result.isError,result.content[0].text);
    const row = result.structuredContent;
    assert.equal(row.cache,undefined);
    assert(row.outputTokens > 0);
    if (shared) assert(row.kvReusedTokens > row.promptTokens/2);
    else assert.equal(row.kvReusedTokens,0);
    console.log(JSON.stringify({item,shared,...row}));
  }
  await run(63,false); // Report initial kernel compilation separately.
  // Rotate suffixes. Each item is measured once in each mode, with a
  // different immediately preceding request. Every call performs new decoding.
  for (let item=0;item<12;item++) {
    await run(item,false);
    await run((item+6)%12,true);
  }
} finally {
  await client.close();
}
