// Run against a private Ollama process with only the selected model installed.
import { strict as assert } from "node:assert";
import { connect } from "./client.mjs";

const port = Number(process.env.BONSAI_INFERENCE_PORT ?? 11434);
const {client, generate} = await connect(port, process.env.BONSAI_MODEL);
const round = n => Number(n.toFixed(2));
try {
  let id = 0;
  for (const count of [1,1,1,1,2,2,2]) {
    const start = performance.now();
    const results = await Promise.all(Array.from({length:count}, async () => {
      const prompt = "Task " + (++id) + ". Write a Python function that sums the squares of odd integers in a list. Return only code.";
      const result = await generate({prompt, max_tokens:64});
      assert(!result.isError, result.content[0].text);
      assert(result.content[0].text.trim());
      const row = result.structuredContent;
      assert(row.firstTextMs > 0 && row.totalMs >= row.firstTextMs);
      return row;
    }));
    const wallMs = performance.now() - start;
    const tokens = results.reduce((n, row) => n + row.outputTokens, 0);
    console.log(JSON.stringify({firstRequest:id === 1, count, wallMs:round(wallMs),
      tokensPerSecond:round(1000 * tokens / wallMs), results}));
  }
  const loaded = await fetch("http://127.0.0.1:" + port + "/api/ps", {
    redirect:"error", signal:AbortSignal.timeout(5000),
  }).then(r => r.json());
  assert.equal(loaded.models.length, 1);
  const {model,digest,size,size_vram,details} = loaded.models[0];
  console.log(JSON.stringify({model,digest,size,size_vram,quantization:details.quantization_level}));
} finally {
  await client.close();
}
