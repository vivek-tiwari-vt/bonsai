// Start the strict series only once every competing worker is busy.
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import {setTimeout as delay} from "node:timers/promises";
import {guest} from "../external_mcp/guest.mjs";

const cpus = process.env.WORKER_CPUS || "4";
const qos = process.env.BULK_QOS || "";
const runs = Number(process.env.BOOT_RUNS || 100);
assert(Number.isInteger(runs) && runs > 0 && runs <= 100);
assert(["1","2","4"].includes(cpus));
assert(["","utility","background"].includes(qos));
const {client,transport,call} = guest({
  MAX_JOBS:"128", GUEST_RAM:"2048M", VCPUS:cpus, ...(qos?{BULK_QOS:qos}:{}),
});
const jobs = [];
async function sample(starting=false) {
  const rows = [];
  const deadline = performance.now() + 5000;
  for (const id of jobs) {
    // Under contention the supervisor can exist before its cgroup and stdout.
    // Wait only before starting the boot timer. Never retry an actual attempt.
    let row;
    do {
      row = await call("sys.proc.inspect",{id});
      assert(row.running && row.frozen!==true, "Worker "+id+" stopped or froze");
      if (row.frozen===false && row.cgroup && row.cpu_us>0 && row.stdout==="ready\n") break;
      assert(starting && performance.now()<deadline, "Worker "+id+" not ready");
      await delay(10);
    } while (true);
    rows.push(row);
  }
  assert.equal(new Set(rows.map(r => r.cgroup)).size,128);
  return rows;
}
try {
  await client.connect(transport,{timeout:15000});
  const {snapshot} = await call("sys.state.checkpoint",{label:"before"});
  const {branches} = await call("sys.state.branch",{snapshot,count:128});
  for (const branch of branches) {
    const {id} = await call("sys.proc.spawn",{branch,program:"/bin/sh",idle_ms:60000,
      args:["-ec","echo ready; while :; do :; done"]});
    jobs.push(id);
  }
  await delay(500);
  const before = await sample(true);
  const started = performance.now();
  const proc = spawn(process.execPath,["tests/benchmarks/boot.mjs"],{
    stdio:"inherit",env:{...process.env,GUEST_RAM:"128M",VCPUS:"1",BOOT_INTERVAL_MS:"0",BOOT_RUNS:String(runs)},
  });
  const [code] = await once(proc,"close");
  const elapsedMs = performance.now()-started;
  const after = await sample();
  assert.deepEqual(after.map(j=>j.cgroup),before.map(j=>j.cgroup));
  const delta = after.map((job,i) => job.cpu_us-before[i].cpu_us);
  assert(delta.every(n => n > 0));
  console.log(JSON.stringify({kind:"sustained",cpus,qos:qos||"default",runs,
    count:jobs.length,elapsedMs,minCpuUs:Math.min(...delta),totalCpuUs:delta.reduce((a,b)=>a+b),ok:true}));
  if (code !== 0) process.exitCode = 1;
} finally {
  // Closing the dedicated disposable VM ends all of its CPU loops.
  await client.close();
}
