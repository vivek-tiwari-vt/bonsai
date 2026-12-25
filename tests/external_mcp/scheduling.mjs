// A reservation is deliberately larger than half of available RAM. No memory
// pressure generator or OOM is needed to test rejection and reclamation.
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { guest } from "./guest.mjs";

const mib = 1024 * 1024;
const {client, transport, call} = guest({GUEST_RAM:"128M", MAX_JOBS:"8"});
const memory = () => call("sys.proc.memory");
async function denied(name, args, reason) {
  const result = await client.callTool({name, arguments:{program:"/bin/true", ...args}});
  assert.equal(result.isError, true, JSON.stringify(result));
  assert.match(result.content[0].text, reason);
}

try {
  await client.connect(transport, {timeout:15000});
  const before = await memory();
  assert.equal(before.active_jobs, 0);
  assert.equal(before.default_jobs_available, 8);
  assert.equal(before.headroom_bytes, 16*mib);
  assert.equal(before.admissible_bytes, before.available_bytes - before.headroom_bytes);
  const reservation = Math.floor(before.admissible_bytes * 0.7 / mib) * mib;
  const budget = {memory_limit_bytes:reservation};
  await denied("sys.proc.spawn", {memory_request_bytes:16*mib, memory_limit_bytes:8*mib}, /memory_request_bytes/);
  await denied("sys.proc.run", {memory_limit_bytes:before.total_bytes}, /guest budget/);
  let job = await call("sys.proc.spawn", {
    program:"/bin/sh", args:["-ec",
      'cat "/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)/memory.max"; exec sleep 60'],
    idle_ms:30000, ...budget,
  });
  const id = {id:job.id};
  for (let n=0; n<100 && !job.stdout; n++) {
    await delay(20);
    job = await call("sys.proc.inspect", id);
  }
  assert.equal(job.stdout.trim(), String(reservation));
  assert.equal(job.memory_request_bytes, reservation);
  assert.equal((await call("sys.proc.freeze", id)).frozen, true);
  const frozen = await memory();
  assert.equal(frozen.active_jobs, 1);
  assert.equal(frozen.reserved_bytes, reservation);
  assert(frozen.admissible_bytes < reservation);
  assert(frozen.outstanding_bytes > 0);
  for (const name of ["sys.proc.spawn", "sys.proc.run"]) {
    await denied(name, budget, /insufficient guest memory/);
  }
  assert.equal((await call("sys.proc.wake", id)).frozen, false);
  assert.equal((await call("sys.proc.stop", id)).running, false);
  assert.equal((await memory()).reserved_bytes, 0);
  const completed = await call("sys.proc.run", {program:"/bin/true", ...budget});
  assert.equal(completed.exit_code, 0);
  const after = await memory();
  assert.equal(after.reserved_bytes, 0);
  assert.equal(after.default_jobs_available, 8);
  console.log(JSON.stringify({reservation, frozenAvailable:frozen.admissible_bytes,
    deniedWhileFrozen:2, reclaimed:after.reserved_bytes === 0}));
} finally {
  await client.close();
}
