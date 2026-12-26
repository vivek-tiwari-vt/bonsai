import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import * as codec from "@modelcontextprotocol/sdk/shared/stdio.js";
import {directTransport} from "../../tools/direct-mcp.mjs";

export function guest(options = {}, stderr = options.AUDIT_LOG ? "pipe" : "inherit") {
  const client = new Client({ name: "bonsai-verifier", version: "1" });
  const env = { ...Object.fromEntries(["PATH", "QEMU", "ACCEL", "KERNEL", "BONSAI_TRUSTED_FIXTURE", "QEMU_ARCH"]
    .filter(key => process.env[key]).map(key => [key, process.env[key]])), ...options };
  const transport = process.env.DIRECT_SDK === "1" ? directTransport(codec, env, stderr==="pipe") : new StdioClientTransport({
    stderr,
    command: process.execPath,
    args: [fileURLToPath(new URL("../../tools/mcp-vm.mjs", import.meta.url))],
    env,
  });
  async function call(name, args = {}) {
    const result = await client.callTool({ name, arguments: args, _meta:{"bonsai.dev/structuredOnly":true} });
    if (result.isError !== false) assert.fail(name + " " + JSON.stringify(result.content));
    return result.structuredContent;
  }
  return { client, transport, call };
}
