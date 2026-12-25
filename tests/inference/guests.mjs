// A trusted controller mediates two disconnected Bonsai VMs and one local model.
import assert from "node:assert/strict";
import { guest } from "../external_mcp/guest.mjs";
import { connect } from "./client.mjs";

const {client, generate} = await connect(process.env.BONSAI_INFERENCE_PORT ?? 11434, process.env.BONSAI_MODEL);
const vms = ["sum", "product"].map(operation => ({
  operation, ...guest({ROOTFS_IMAGE: process.env.ROOTFS_IMAGE || "build/rootfs.squashfs"}),
}));
try {
  await Promise.all(vms.map(async ({client, transport, call, operation}) => {
    await client.connect(transport, {timeout:15000});
    const job = await call("sys.proc.run", {
      program:"/bin/sh", args:["-ec", 'test ! -e /sys/class/net/eth0 && echo "$1" > operation', "sh", operation],
    });
    assert.equal(job.exit_code, 0);
  }));
  const results = await Promise.all(vms.map(async ({call, operation}) => {
    const op = (await call("sys.fs.read", {path:"operation"})).content.trim();
    assert.equal(op, operation);
    const reply = await generate({prompt:"Describe the " + op + " of two numbers in one sentence.",max_tokens:48});
    assert(!reply.isError, reply.content[0].text);
    const content = reply.content[0].text;
    assert(content.trim());
    await call("sys.fs.write", {path:"response.txt", content});
    return {content, metrics:reply.structuredContent};
  }));
  for (const [i, {call}] of vms.entries()) {
    const saved = await call("sys.fs.read", {path:"response.txt"});
    assert.equal(saved.content, results[i].content);
  }
  console.log(JSON.stringify({vms:2, roundTrips:2, results:results.map(r => r.metrics)}));
} finally {
  await Promise.allSettled(vms.map(vm => vm.client.close()));
  await client.close();
}
