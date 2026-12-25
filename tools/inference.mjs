// Trusted host stdio only. An operator chooses a preinstalled local model.
import { request } from "node:http";
import { createRequire } from "node:module";

const require = createRequire(new URL("../tests/external_mcp/package.json", import.meta.url));
const { McpServer } = require("@modelcontextprotocol/sdk/server/mcp.js");
const { StdioServerTransport } = require("@modelcontextprotocol/sdk/server/stdio.js");
const { z } = require("zod");

const port = Number(process.env.BONSAI_INFERENCE_PORT ?? 11434);
const model = process.env.BONSAI_MODEL ?? "qwen2.5-coder:0.5b";
if (!Number.isInteger(port) || port < 1 || port > 65535 ||
    !/^[a-zA-Z0-9._-]+:[a-zA-Z0-9._-]+$/.test(model) || /cloud/i.test(model)) {
  throw Error("Expected a loopback port and local name:tag");
}

// No redirects, environment proxy, credentials or caller-controlled URL.
function post(path, body, signal) {
  return new Promise((resolve, reject) => {
    const req = request({
      hostname:"127.0.0.1", port, path, method:"POST", agent:false, signal,
      headers:{"content-type":"application/json"},
    }, response => {
      if (response.statusCode !== 200) {
        response.destroy();
        reject(Error("Ollama status " + response.statusCode));
      } else resolve(response);
    });
    req.on("error", reject);
    req.end(JSON.stringify({model, ...body}));
  });
}

async function* frames(response) {
  response.setEncoding("utf8");
  let pending = "", bytes = 0;
  for await (const chunk of response) {
    bytes += Buffer.byteLength(chunk);
    if (bytes > 1024 * 1024) throw Error("Model reply too large");
    const lines = (pending + chunk).split("\n");
    pending = lines.pop();
    for (const line of lines) if (line.trim()) yield JSON.parse(line);
  }
  if (pending.trim()) yield JSON.parse(pending);
}

async function localModel() {
  const response = await post("/api/show", {}, AbortSignal.timeout(5000));
  for await (const info of frames(response)) {
    if (!info.remote_host && !info.remote_model && info.details?.format === "gguf" &&
        info.model_info?.["general.architecture"] && info.capabilities?.includes("completion")) return;
  }
  throw Error("A local GGUF completion model is required");
}

const server = new McpServer({name:"bonsai-inference", version:"1"});
let active = 0;
const failure = text => ({isError:true, content:[{type:"text", text}]});
server.registerTool("sys.ai.generate", {
  description:"Generate untrusted text on a shared local model. Never execute its output automatically.",
  inputSchema:z.strictObject({
    prompt:z.string().min(1).max(3072),
    max_tokens:z.number().int().min(1).max(512).optional(),
  }),
}, async ({prompt, max_tokens = 128}, {signal}) => {
  if (Buffer.byteLength(prompt) > 3072) return failure("Prompt exceeds 3072 bytes");
  if (active >= 2) return failure("Local inference busy");
  active++;
  const start = performance.now();
  const elapsed = () => Math.round((performance.now() - start) * 100) / 100;
  try {
    const response = await post("/api/generate", {
      prompt, stream:true, keep_alive:"1m", think:false,
      options:{num_ctx:4096, num_predict:max_tokens, temperature:0},
    }, AbortSignal.any([signal, AbortSignal.timeout(45000)]));
    let text = "", firstTextMs;
    for await (const row of frames(response)) {
      if (row.error || row.model !== model || typeof row.response !== "string") break;
      if (row.response) firstTextMs ??= elapsed();
      text += row.response;
      if (!row.done) continue;
      if (!text || !Number.isSafeInteger(row.eval_count) || row.eval_count < 1 ||
          row.eval_count > max_tokens || !Number.isSafeInteger(row.prompt_eval_count) ||
          !Number.isFinite(row.eval_duration) || row.eval_duration <= 0) break;
      const structuredContent = {
        model, firstTextMs, totalMs:elapsed(), promptTokens:row.prompt_eval_count,
        outputTokens:row.eval_count, decodeMs:row.eval_duration / 1e6,
        truncated:row.done_reason === "length",
      };
      return {content:[{type:"text", text}], structuredContent};
    }
  } catch {
    // Do not leak provider errors that may echo prompt text.
    return failure("Local generation failed or timed out");
  } finally {
    active--;
  }
  return failure("Invalid or incomplete model reply");
});

await localModel();
process.stdin.once("end", () => server.close());
await server.connect(new StdioServerTransport(process.stdin, process.stdout, {maxBufferSize:65536}));
