// Disposable direct channel. Run with the same QEMU settings as verify-external-mcp.
import assert from "node:assert/strict";
import * as codec from "@modelcontextprotocol/sdk/shared/stdio.js";
import {directTransport} from "../../tools/direct-mcp.mjs";
import {guest} from "./guest.mjs";

for (const key of ["WORKSPACE_IMAGE","AUDIT_LOG","EGRESS_SOCKET","NODE_OPTIONS","LD_PRELOAD"]) {
  assert.throws(()=>directTransport(codec,{[key]:"unsupported"}),/Unsupported/);
}
const failed=directTransport(codec,{QEMU:"/nonexistent/bonsai-qemu"});
await assert.rejects(failed.start(), /closed before MCP readiness/);
await failed.close();
process.env.DIRECT_SDK="1";
const cancelling=guest().transport;
const startup=assert.rejects(cancelling.start(), /closed before MCP readiness/);
await cancelling.close();
await startup;
const {client,transport,call}=guest();
let closed=0;
client.onclose=()=>{closed++};
try {
  await assert.rejects(transport.send({}), /closed/);
  await client.connect(transport,{timeout:15000});
  await assert.rejects(transport.start(),/already started/);
  await assert.rejects(transport.send({payload:"€".repeat(22000)}),/64 KiB/);
  const result=await call("sys.proc.run",{program:"/bin/sh",args:["-ec","id -u"]});
  assert.equal(result.exit_code,0);
  assert.equal(result.stdout,"1000\n");
  await Promise.all(Array.from({length:16},()=>call("sys.proc.list")));
} finally {
  await client.close();
}
assert.equal(closed,1);
await assert.rejects(transport.send({}), /closed/);
await transport.close();
assert.equal(closed,1);
console.log("BONSAI_DIRECT_SDK_OK");
