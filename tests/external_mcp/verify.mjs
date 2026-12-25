import { workstation } from "./workstation.mjs";
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { guest } from "./guest.mjs";

const integrated = process.argv.includes("--integrated");
const {client, transport, call} = guest(integrated ? {
  GUEST_RAM: process.env.GUEST_RAM, DESKTOP_IMAGE: process.env.DESKTOP_IMAGE,
  EGRESS_SOCKET: process.env.EGRESS_SOCKET,
} : {}, "pipe");
let consoleLog = "";
transport.stderr.on("data", chunk => {
  process.stderr.write(chunk);
  consoleLog += chunk.toString();
});
try {
  await client.connect(transport, { timeout: 10000 });
  const { tools } = await client.listTools();
  assert(!tools.some(t => t.name.startsWith("sys.ui.")));
  if (integrated) await workstation(client, call);
  const { snapshot } = await call("sys.state.checkpoint", { label: "start" });
  const start = performance.now();
  const { branches } = await call("sys.state.branch", { snapshot, count: 5 });
  const spawnMs = performance.now() - start;
  assert.equal(new Set(branches).size, 5);
  await Promise.all(branches.map(async (branch, index) => {
    const path = "test.sh";
    await call("sys.fs.write", { branch, path, content: "echo " + index + " > result" });
    const job = await call("sys.proc.run", { branch, program: "/bin/sh", args: [path] });
    assert.equal(job.exit_code, 0);
    assert.equal((await call("sys.fs.read", { branch, path: "result" })).content, index + "\n");
  }));
  const { changes } = await call("sys.state.diff", { branch: branches[0] });
  assert.deepEqual(changes.map(c => c.path).sort(), ["result", "test.sh"]);
  for (const branch of branches.slice(1)) await call("sys.state.discard", { branch });
  await call("sys.state.commit", { branch: branches[0] });
  assert.equal((await call("sys.fs.read", { path: "result" })).content, "0\n");
  await call("sys.state.rollback", { snapshot });
  const service = await call("sys.proc.spawn", {
    program: "/bin/sh", args: ["-c", "while :; do :; done"], idle_ms: 200,
  });
  const job = { id: service.id };
  await delay(600);
  const before = await call("sys.proc.inspect", job);
  assert.equal(before.frozen, true);
  assert.equal(typeof before.cpu_us, "number");
  await delay(500);
  const after = await call("sys.proc.inspect", job);
  assert.equal(after.cpu_us, before.cpu_us);
  const wake = await call("sys.proc.wake", job);
  assert.equal(wake.frozen, false);
  assert(wake.transition_us < 25000);
  await call("sys.proc.stop", job);
  const { events } = await call("sys.flight.logs");
  assert(events.some(e => e.op === "exec"));
  assert.match(consoleLog, /AGENTOS_MCP_READY\s+BONSAI_BRIDGE_READY/);
  assert.doesNotMatch(consoleLog, /agentos# /);
  console.log(JSON.stringify({ tools: tools.length, branches: branches.length, spawnMs,
    frozenCpuDeltaUs: after.cpu_us - before.cpu_us, wakeUs: wake.transition_us }));
} finally {
  await client.close();
}
