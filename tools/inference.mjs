// Trusted host stdio only. An operator chooses a preinstalled local model.
import { request } from "node:http";
import { lstatSync, realpathSync } from "node:fs";
import { dirname } from "node:path";
import { createRequire } from "node:module";
import { createHash, randomUUID } from "node:crypto";

const require = createRequire(new URL("../tests/external_mcp/package.json", import.meta.url));
const { McpServer } = require("@modelcontextprotocol/sdk/server/mcp.js");
const { StdioServerTransport } = require("@modelcontextprotocol/sdk/server/stdio.js");
const { z } = require("zod");

const port = Number(process.env.BONSAI_INFERENCE_PORT ?? 11434);
const model = process.env.BONSAI_MODEL ?? "qwen2.5-coder:0.5b";
const ttl = Number(process.env.BONSAI_INFERENCE_CACHE_SECONDS ?? 0);
const socketPath = process.env.BONSAI_KV_SOCKET;
if (!Number.isInteger(ttl) || ttl < 0 || ttl > 300) throw Error("Cache lifetime must be 0–300 seconds");
if (!Number.isInteger(port) || port < 1 || port > 65535 ||
    !/^[a-zA-Z0-9._-]+:[a-zA-Z0-9._-]+$/.test(model) || /cloud/i.test(model)) {
  throw Error("Expected a loopback port and local name:tag");
}

// Engine slots can outlive an MCP client. Require a private project endpoint
// and reject socket replacement even if the replacement advertises the same model.
function socketId() {
  const parent = dirname(socketPath);
  const dir = lstatSync(parent), socket = lstatSync(socketPath,{bigint:true});
  if (!ttl || Buffer.byteLength(socketPath)>103 || realpathSync(parent) !== parent ||
      !dir.isDirectory() || dir.uid !== process.getuid() ||
      (dir.mode & 0o7777) !== 0o700 || !socket.isSocket() || socket.uid !== BigInt(process.getuid())) {
    throw Error("KV requires caching and a private owned socket in a canonical 0700 directory");
  }
  return [socket.dev,socket.ino,socket.birthtimeNs].join(":");
}
const engineId = socketPath && socketId();
const agentId = z.string().regex(/^[A-Za-z0-9_-]{1,64}$/);
const slots = z.number().int().min(1).max(2);
const positive = z.number().int().min(1).max(Number.MAX_SAFE_INTEGER);
const policyText = process.env.BONSAI_INFERENCE_POLICY;
const policy = policyText === undefined ? null : z.strictObject({
  digest:z.string().regex(/^[0-9a-f]{64}$/), slots,
  inputMicros:z.number().int().min(0).max(1e9), outputMicros:positive.max(1e9),
  agents:z.array(z.strictObject({
    id:agentId, slots, priority:z.number().int().min(0).max(100),
    outputTokens:positive, spendMicros:positive, maxVramBytes:positive,
  })).min(1).max(512),
}).parse(JSON.parse(policyText));
const accounts = new Map();
if (policy) {
  if (socketPath) throw Error("Inference budgets require Ollama telemetry");
  for (const agent of policy.agents) {
    if (accounts.has(agent.id) || agent.slots > policy.slots) throw Error("Invalid agent policy");
    accounts.set(agent.id, {...agent, active:0, heldTokens:0, heldMicros:0, usedTokens:0, spentMicros:0});
  }
}

// No redirects, environment proxy, credentials or caller-controlled URL.
function send(path, body, signal) {
  return new Promise((resolve, reject) => {
    const req = request({
      ...(socketPath ? {socketPath} : {hostname:"127.0.0.1",port}),
      path, method:body ? "POST" : "GET", agent:false, signal,
      headers:{"content-type":"application/json"},
    }, response => {
      if (response.statusCode !== 200) {
        response.destroy();
        reject(Error("Inference status " + response.statusCode));
      } else resolve(response);
    });
    req.on("error", reject);
    req.end(body && JSON.stringify({model, ...body}));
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
  const response = await send(socketPath ? "/v1/models" : "/api/show", socketPath ? undefined : {}, AbortSignal.timeout(5000));
  for await (const info of frames(response)) {
    if (socketPath) {
      const entry = info.data?.[0];
      if (info.data?.length === 1 && entry.id === model && entry.owned_by === "llamacpp" &&
          entry.meta?.n_ctx >= 4096 && info.models?.[0]?.details?.format === "gguf") return;
      break;
    }
    if (!info.remote_host && !info.remote_model && info.details?.format === "gguf" &&
        info.model_info?.["general.architecture"] && info.capabilities?.includes("completion")) return;
  }
  throw Error("A local GGUF completion model is required");
}

const server = new McpServer({name:"bonsai-inference", version:"1"});
let active = 0;
const failure = text => ({isError:true, content:[{type:"text", text}]});
async function generate(prompt, max_tokens, abort, context_id) {
  const start = performance.now();
  const elapsed = () => Math.round((performance.now() - start) * 100) / 100;
  try {
    if (socketPath) {
      const response = await send("/v1/chat/completions", {
        messages:[{role:"user",content:prompt}], stream:false, max_tokens, temperature:0,
        cache_prompt:!!context_id,
      }, abort);
      for await (const row of frames(response)) {
        const choice = row.choices?.[0], text = choice?.message?.content;
        const {cache_n, prompt_n, prompt_ms, predicted_n, predicted_ms} = row.timings ?? {};
        if (row.error || row.model !== model || row.choices?.length !== 1 ||
            !["stop","length"].includes(choice.finish_reason) || typeof text !== "string" || !text ||
            ![cache_n,prompt_n,predicted_n].every(Number.isSafeInteger) || cache_n < 0 || prompt_n < 1 ||
            cache_n+prompt_n > 4096 || (!context_id && cache_n !== 0) ||
            predicted_n < 1 || predicted_n > max_tokens || !Number.isFinite(predicted_ms) || predicted_ms < 0 ||
            !Number.isFinite(prompt_ms) || prompt_ms < 0 || row.usage?.prompt_tokens !== cache_n+prompt_n ||
            row.usage?.completion_tokens !== predicted_n) break;
        return {content:[{type:"text",text}],structuredContent:{
          model, firstTextMs:null, totalMs:elapsed(), promptTokens:cache_n+prompt_n,
          kvReusedTokens:cache_n, evaluatedTokens:prompt_n, prefillMs:prompt_ms,
          outputTokens:predicted_n, decodeMs:predicted_ms, truncated:choice.finish_reason === "length",
        }};
      }
      return failure("Invalid or incomplete model reply");
    }
    const response = await send("/api/generate", {
      prompt, stream:true, keep_alive:"1m", think:false,
      options:{num_ctx:4096, num_predict:max_tokens, temperature:0},
    }, abort);
    let text = "", firstTextMs;
    for await (const row of frames(response)) {
      if (row.error || row.model !== model || typeof row.response !== "string") break;
      if (row.response) firstTextMs ??= elapsed();
      text += row.response;
      if (row.done === false) continue;
      if (row.done !== true || !["stop","length"].includes(row.done_reason) ||
          row.prompt_eval_count < 1 || row.prompt_eval_count > 4096) break;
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
  }
  return failure("Invalid or incomplete model reply");
}

async function vram(signal) {
  const response = await send("/api/ps",undefined,AbortSignal.any([signal,AbortSignal.timeout(2000)]));
  let entry;
  for await (const {models} of frames(response)) {
    if (entry || !Array.isArray(models) || models.length !== 1 || !models[0]) throw Error("Invalid GPU telemetry");
    entry = models[0];
  }
  if (entry?.model === model && entry.digest === policy.digest && entry.context_length === 4096 &&
      Number.isSafeInteger(entry.size_vram) && entry.size_vram > 0) return entry.size_vram;
  throw Error("Missing GPU telemetry");
}

// Stable sort gives FIFO within each priority. Skip saturated accounts.
const queue = [];
function dispatch() {
  while (active < policy.slots) {
    const i = queue.findIndex(({account}) => account.active < account.slots);
    if (i < 0) break;
    const [next] = queue.splice(i,1);
    active++;
    next.account.active++;
    next.resolve(true);
  }
}

async function schedule(account,prompt,limit,signal,context) {
  const abort = AbortSignal.any([signal,AbortSignal.timeout(45000)]);
  if (!policy) {
    if (active >= 2) return failure("Local inference busy");
    active++;
    try { return await generate(prompt,limit,abort,context); }
    finally { active--; }
  }
  if (queue.length >= 32 && (active >= policy.slots || account.active >= account.slots)) {
    return failure("Local inference busy");
  }
  // A template can expand the prompt. Reserve the full context before queuing.
  const cost = (input,output) => input*policy.inputMicros + output*policy.outputMicros;
  const reserved = cost(4096,limit);
  if (limit > account.outputTokens - account.usedTokens - account.heldTokens ||
      reserved > account.spendMicros - account.spentMicros - account.heldMicros) {
    return failure("Inference budget exhausted");
  }
  if (abort.aborted) return failure("Cancelled");
  account.heldTokens += limit;
  account.heldMicros += reserved;
  const start = performance.now();
  const entry = {account,...Promise.withResolvers()};
  queue.push(entry);
  queue.sort((a,b) => b.account.priority-a.account.priority);
  const cancel = () => {
    const i = queue.indexOf(entry);
    if (i >= 0) queue.splice(i,1);
    entry.resolve(false);
  };
  abort.addEventListener("abort",cancel,{once:true});
  dispatch();
  const admitted = await entry.promise;
  abort.removeEventListener("abort",cancel);
  let sent = false, usage;
  try {
    if (!admitted || abort.aborted) return failure("Cancelled");
    const queueMs = performance.now()-start;
    const vramBytes = await vram(abort);
    if (vramBytes > account.maxVramBytes) return failure("GPU memory budget exceeded");
    if (abort.aborted) return failure("Cancelled");
    sent = true;
    const result = await generate(prompt,limit,abort,context);
    usage = result.structuredContent;
    if (usage) Object.assign(usage,{queueMs,vramBytes,chargedMicros:cost(usage.promptTokens,usage.outputTokens)});
    return result;
  } catch {
    return failure("GPU telemetry unavailable");
  } finally {
    account.heldTokens -= limit;
    account.heldMicros -= reserved;
    // A lost reply does not establish how much the engine actually decoded.
    if (sent) {
      account.usedTokens += usage?.outputTokens ?? limit;
      account.spentMicros += usage?.chargedMicros ?? reserved;
    }
    if (admitted) {
      active--;
      account.active--;
      dispatch();
    }
  }
}

if (policy) server.registerTool("sys.ai.budget", {
  description:"Read an agent's generation budget and outstanding reservations.",
  inputSchema:z.strictObject({agent:agentId}),
}, async ({agent}) => {
  const account = accounts.get(agent);
  if (!account) return failure("Unknown agent");
  const queued = queue.filter(e=>e.account===account).length;
  return {content:[],structuredContent:{...account,queued}};
});

// A trusted controller process is the sharing boundary. Nothing is persisted.
const contexts = new Map(), replies = new Map(), running = new Map();
function remember(store, key, value) {
  if (store.size >= 16) store.delete(store.keys().next().value);
  store.set(key, {value, expires:performance.now()+ttl*1000});
}
function lookup(store, key) {
  const entry = store.get(key);
  if (entry?.expires > performance.now()) return entry.value;
  store.delete(key);
}
if (ttl) {
  setInterval(() => {
    for (const store of [contexts,replies]) for (const key of store.keys()) lookup(store,key);
  }, 1000).unref();
  server.registerTool("sys.ai.context", {
    description:"Share a non-sensitive text prefix within this trusted controller.",
    inputSchema:z.strictObject({text:z.string().min(1).max(3072)}),
  }, async ({text}) => {
    if (Buffer.byteLength(text) > 3072) return failure("Context exceeds 3072 bytes");
    const context_id = randomUUID();
    remember(contexts, context_id, text);
    return {content:[{type:"text", text:context_id}], structuredContent:{context_id,ttlSeconds:ttl}};
  });
}

server.registerTool("sys.ai.generate", {
  description:"Generate untrusted text on a shared local model. Never execute its output automatically.",
  inputSchema:z.strictObject({
    prompt:z.string().min(1).max(3072),
    ...(policy ? {agent:agentId} : {}),
    max_tokens:z.number().int().min(1).max(512).optional(),
    ...(ttl ? {context_id:z.string().uuid().optional(), reuse:z.boolean().optional()} : {}),
  }),
}, async ({agent, prompt, max_tokens = 128, context_id, reuse}, {signal}) => {
  const account = accounts.get(agent);
  if (policy && !account) return failure("Unknown agent");
  if (socketPath) {
    try {
      if (socketId() !== engineId) return failure("KV endpoint changed");
    } catch { return failure("KV endpoint unavailable"); }
  }
  if (context_id) {
    const prefix = lookup(contexts,context_id);
    if (!prefix) return failure("Unknown or expired context");
    prompt = prefix+"\n\n"+prompt;
  }
  if (Buffer.byteLength(prompt) > 3072) return failure("Prompt exceeds 3072 bytes");
  if (!reuse) return schedule(account,prompt,max_tokens,signal,context_id);
  const start = performance.now();
  // Bind reuse to the complete rendered input, model, token limit and context handle.
  const key = createHash("sha256").update(JSON.stringify([agent,model,context_id,prompt,max_tokens])).digest("hex");
  const replay = (result,cache) => ({
    content:result.content,
    structuredContent:{model,cache,totalMs:performance.now()-start,firstTextMs:null,decodeMs:0,
      promptTokens:0,outputTokens:0,reusedTokens:result.structuredContent.outputTokens,
      truncated:result.structuredContent.truncated},
  });
  const saved = lookup(replies,key);
  if (saved) return replay(saved,"hit");
  let job = running.get(key);
  const joined = !!job;
  if (!job) {
    if (!policy && active >= 2) return failure("Local inference busy");
    job = {abort:new AbortController(), users:0, admitted:0};
    running.set(key,job);
    job.result = schedule(account,prompt,max_tokens,job.abort.signal,context_id).then(result => {
      if (!job.abort.signal.aborted && !result.isError && !result.structuredContent.truncated &&
          Buffer.byteLength(result.content[0].text) <= 16384) remember(replies,key,result);
      return result;
    }).finally(() => { if (running.get(key) === job) running.delete(key); });
  }
  // Even cancelled Promise.race callbacks can live until the generation settles.
  if (job.admitted >= 32) return failure("Local inference busy");
  job.admitted++;
  job.users++;
  // A cancelled caller must not cancel a generation still needed by another agent.
  const cancelled = Promise.withResolvers();
  const stop = () => cancelled.resolve(failure("Cancelled"));
  signal.addEventListener("abort",stop,{once:true});
  try {
    if (signal.aborted) stop();
    const result = await Promise.race([job.result,cancelled.promise]);
    if (result.isError) return result;
    if (joined) return replay(result,"joined");
    return {...result,structuredContent:{...result.structuredContent,cache:"miss"}};
  } finally {
    signal.removeEventListener("abort",stop);
    if (!--job.users && running.get(key) === job) {
      running.delete(key);
      job.abort.abort();
    }
  }
});

await localModel();
process.stdin.once("end", () => server.close());
await server.connect(new StdioServerTransport(process.stdin, process.stdout, {maxBufferSize:65536}));
