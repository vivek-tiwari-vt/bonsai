import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(new URL("../external_mcp/package.json", import.meta.url));
const { Client } = require("@modelcontextprotocol/sdk/client/index.js");
const { StdioClientTransport } = require("@modelcontextprotocol/sdk/client/stdio.js");

export async function connect(port, model = "qwen2.5-coder:0.5b", cacheSeconds = 0, socketPath, policy) {
  const client = new Client({name:"bonsai-inference-check", version:"1"});
  const transport = new StdioClientTransport({
    command:process.execPath,
    args:[fileURLToPath(new URL("../../tools/inference.mjs", import.meta.url))],
    env:{BONSAI_INFERENCE_PORT:String(port), BONSAI_MODEL:model,
      ...(socketPath ? {BONSAI_KV_SOCKET:socketPath} : {}),
      ...(policy ? {BONSAI_INFERENCE_POLICY:JSON.stringify(policy)} : {}),
      BONSAI_INFERENCE_CACHE_SECONDS:String(cacheSeconds)},
  });
  await client.connect(transport, {timeout:10000});
  const generate = (args, options) => client.callTool({
    name:"sys.ai.generate", arguments:args,
  }, undefined, options);
  return {client, generate};
}
