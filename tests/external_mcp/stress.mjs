import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { guest } from "./guest.mjs";

const ram = process.env.GUEST_RAM || "2048M";
const cpus = process.env.VCPUS || "4";
const levels = (process.env.LEVELS || "8,16,32,64,96,128").split(",").map(Number);
const rounds = Number(process.env.ROUNDS || 3);
const python = `import sys, time, os
from pathlib import Path
worker = int(sys.argv[1])
assert not Path("result").exists()
Path("solution.py").write_text("def total(q, p): return q*p + " + str(worker))
print("ready", flush=True)
while not os.path.exists("go"): time.sleep(0.05)
from solution import total
for i in range(20000):
    assert total(i, 42) == 42*i + worker
Path("result").write_text(str(worker))
assert int(Path("result").read_text()) == worker
print(worker)`;
const node = `const fs = require("fs");
const worker = Number(process.argv[1]);
if (fs.existsSync("result")) throw Error("shared workspace");
fs.writeFileSync("solution.js", "module.exports = (q,p) => q*p+" + worker);
console.log("ready");
const timer = setInterval(() => {
  if (!fs.existsSync("go")) return;
  clearInterval(timer);
  const total = require("./solution");
  for (let i=0; i<20000; i++) if (total(i,42)!==i*42+worker) throw Error("test failed");
  fs.writeFileSync("result", String(worker));
  console.log(fs.readFileSync("result","utf8"));
},50)`;
const shell = `test ! -e result
echo ready
while [ ! -f go ]; do sleep 0.1; done
echo "$1" > result
test "$(cat result)" = "$1"
cat result`;
const codex = [
  "{ cat <<'END'",
  '{"id":1,"method":"initialize","params":{"clientInfo":{"name":"bonsai","version":"1.0"}}}',
  '{"method":"initialized","params":{}}',
  '{"id":2,"method":"thread/list","params":{}}',
  "END",
  "sleep 60; } | /bin/codex app-server",
].join("\n");
function initialized(job) {
  const messages = job.stdout.split("\n").slice(0, -1).map(line => JSON.parse(line));
  const init = messages.find(m => m.id === 1);
  const list = messages.find(m => m.id === 2);
  if (!init || !list) return false;
  assert.equal(init.result?.platformOs, "linux");
  assert.equal(init.result.codexHome, "/workspace/.codex");
  assert.deepEqual(list.result?.data, []);
  return true;
}
const workloads = {
  codex: () => ({program: "/bin/sh", args: ["-ec", codex]}),
  shell: i => ({program: "/bin/sh", args: ["-ec", shell, "sh", String(i)]}),
  node: i => ({program: "/usr/bin/node", args: ["-e", node, String(i)]}),
  python: i => ({program: "/usr/bin/python3", args: ["-c", python, String(i)]}),
};
async function batch(kind, count, round) {
  assert(Number.isInteger(count) && count >= 1 && count <= 512);
  const capacity = Math.max(128,count);
  const {client, transport, call} = guest({
    GUEST_RAM: ram, VCPUS: cpus, MAX_JOBS: String(capacity),
    ROOTFS_IMAGE: kind === "codex" ? "build/harness/codex.squashfs" : kind === "shell" ? "build/rootfs.squashfs" : "build/developer.squashfs",
  });
  const row = {kind, count, round, ram, cpus};
  try {
    await client.connect(transport, {timeout: 15000});
    const used = async () => (await call("sys.proc.memory")).used_bytes;
    row.idleBytes = await used();
    const {snapshot} = await call("sys.state.checkpoint", {label:"stress"});
    if (process.env.PRESSURE_TIMING) row.startedAt = Date.now();
    const start = performance.now();
    const branches = [];
    while (branches.length < count) {
      branches.push(...(await call("sys.state.branch", {snapshot,count:Math.min(count-branches.length,128)})).branches);
    }
    row.branchMs = performance.now() - start;
    assert.equal(new Set(branches).size, count);
    const jobs = [];
    for (const [i, branch] of branches.entries()) {
      const worker = workloads[kind](i);
      if (kind === "shell" && count > 128) {
        worker.memory_request_bytes = 2*1024**2;
        worker.memory_limit_bytes = 8*1024**2;
      }
      const {id} = await call("sys.proc.spawn", {branch, idle_ms:60000, ...worker});
      jobs.push({id});
    }
    async function barrier(done) {
      const pending = new Set(jobs.keys());
      const observed = [];
      while (pending.size && performance.now() - start < 45000) {
        for (const i of pending) {
          const job = await call("sys.proc.inspect", jobs[i]);
          if (!job.running) assert.equal(job.exit_code, 0, JSON.stringify(job));
          if (done ? !job.running : job.running && (kind === "codex" ? initialized(job) : job.stdout === "ready\n")) {
            observed[i] = job;
            pending.delete(i);
          }
        }
        if (pending.size) await delay(20);
      }
      assert.equal(pending.size, 0, "Timed out waiting for agents");
      return observed;
    }
    const active = await barrier(false);
    row.readyMs = performance.now() - start;
    assert(active.every(j => Number.isInteger(j.cgroup) && j.frozen === false));
    assert.equal(new Set(active.map(j => j.cgroup)).size, count);
    row.readyBytes = await used();
    if (count === capacity) {
      const extra = await client.callTool({name:"sys.proc.spawn", arguments:{program:"/bin/true"}});
      assert(extra.isError && extra.content[0].text.includes("too many active"));
      row["job"+(count+1)+"Rejected"] = true;
      const listStart = performance.now();
      const {jobs:live} = await call("sys.proc.list");
      row.listMs = performance.now() - listStart;
      assert.equal(new Set(live.map(j=>j.pid)).size, count);
      assert(live.every(({id,pid},i)=>pid > 1 && active[i]?.id === id && active[i].pid === pid));
      assert.equal(live.length,count);
      // A different policy for every job. Confirm no update reached a sibling.
      const base = Number(cpus)>1 ? 1000 : 500;
      const changeStart = performance.now();
      for (const [i,{id,pid}] of live.entries()) {
        await call("sys.proc.resources",{id,pid,cpu_millicores:base+i,resources_locked:true});
      }
      row.rebudgetMs = performance.now() - changeStart;
      const updated = (await call("sys.proc.list")).jobs;
      assert.equal(updated.length,count);
      assert(updated.every((j,i)=>j.id===live[i].id && j.cpu_millicores===base+i && j.resources_locked));
    }
    if (kind === "codex") {
      // All app servers completed local JSON-RPC requests. No model turn was submitted.
      for (const job of jobs) {
        assert.equal((await call("sys.proc.stop", job)).running, false);
      }
      row.stoppedMs = performance.now() - start;
    } else {
      // File tools run as the same unprivileged UID in each private view.
      for (const branch of branches) await call("sys.fs.write", {branch, path:"go", content:"1"});
      const finished = await barrier(true);
      row.completedMs = performance.now() - start;
      finished.forEach((job,i) => assert.equal(job.stdout, "ready\n" + i + "\n"));
    }
    const probe = await call("sys.proc.run", {program:"/bin/sh", args:["-ec","test ! -e result"]});
    assert.equal(probe.exit_code, 0);
    for (const branch of branches) await call("sys.state.discard", {branch});
    row.cleanedBytes = await used();
    row.droppedEvents = (await call("sys.flight.logs", {limit:1})).guest_dropped_events;
    assert(Number.isSafeInteger(row.droppedEvents) && row.droppedEvents >= 0);
    row.ok = true;
  } catch (error) {
    row.ok = false;
    row.error = error.message.slice(0, 300);
    process.exitCode = 1;
  } finally {
    console.log(JSON.stringify(row));
    await client.close();
  }
}
for (const kind of (process.env.WORKLOADS || "shell,python,node").split(",")) {
  for (const count of levels) {
    for (let round=1; round<=rounds; round++) await batch(kind, count, round);
    if (process.exitCode) break;
  }
}
