// Exercise overload separately so rejection latency cannot inflate throughput.
import assert from "node:assert/strict";
import { connect } from "./client.mjs";

const {client, generate} = await connect(process.env.BONSAI_INFERENCE_PORT ?? 11434, process.env.BONSAI_MODEL);
try {
  const start = performance.now();
  const results = await Promise.all(Array.from({length:128}, async (_, i) => {
    const result = await generate({prompt:"Function " + i + ". Write Python to compute factorial.", max_tokens:64});
    if (result.isError) assert.equal(result.content[0].text, "Local inference busy");
    return {busy:!!result.isError, elapsed:performance.now()-start};
  }));
  const rejected = results.filter(r => r.busy);
  const completed = results.length - rejected.length;
  assert(completed >= 2 && rejected.length > 0);
  const recovery = await generate({prompt:"What is 2 + 2?", max_tokens:16});
  assert(!recovery.isError && recovery.content[0].text.trim());
  console.log(JSON.stringify({
    requests:results.length, completed, busy:rejected.length, recovered:true,
    lastBusyMs:Math.ceil(Math.max(...rejected.map(r => r.elapsed))),
    lastReplyMs:Math.ceil(Math.max(...results.map(r => r.elapsed))),
  }));
} finally {
  await client.close();
}
