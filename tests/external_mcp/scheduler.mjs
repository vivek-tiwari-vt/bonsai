import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { guest } from "./guest.mjs";

async function until(read, ok) {
  let result;
  for (let i=0; i<150; i++) {
    result = await read();
    if (ok(result)) return result;
    await delay(40);
  }
  assert.fail("scheduler did not converge " + JSON.stringify(result).slice(0,1024));
}

// Read back the actual cgroup file inside a process sharing its budget with
// a busy child. Cached registry values alone cannot satisfy the assertions.
const worker = `
  group=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
  test ! -w "$group/cpu.max"
  while :; do :; done &
  last=""
  while :; do
    read quota period < "$group/cpu.max"
    test "$period" = 100000
    if [ "$last" != "$quota" ]; then echo "$quota"; last=$quota; fi
    sleep .05
  done`;

async function reservations() {
  const {client,transport,call} = guest({VCPUS:"1",GUEST_RAM:"128M"});
  const spawn = args => call("sys.proc.spawn",{program:"/bin/sleep",args:["60"],idle_ms:60000,...args});
  const inspect = id => call("sys.proc.inspect",{id});
  const launch = async args => {
    const {id} = await spawn(args);
    const {pid} = await until(()=>inspect(id),job=>job.running && job.pid>1);
    return {id,pid};
  };
  const observe = (job,cpu) => until(()=>inspect(job.id), row =>
    row.running && row.cpu_effective_millicores===cpu && row.stdout.trim().split("\n").at(-1)===String(cpu*100));
  const wait = (job,wait_ms) => call("sys.proc.wait_model",{...job,wait_ms});
  const pool = pool_millicores => call("sys.proc.rebalance",{pool_millicores});
  const change = (job,args) => call("sys.proc.resources",{...job,...args});
  try {
    await client.connect(transport,{timeout:15000});
    await assert.rejects(spawn({cpu_reserve_millicores:9}),/Invalid tool arguments/);
    await assert.rejects(spawn({cpu_reserve_millicores:501}),/reservation/);
    await assert.rejects(spawn({cpu_reserve_millicores:100,resources_locked:true}),/unlocked/);
    await assert.rejects(pool(1001),/capacity/);
    const busy = {program:"/bin/sh",args:["-ec",worker],cpu_millicores:900};
    const a = await launch({...busy,cpu_reserve_millicores:200});
    await observe(a,900);
    await assert.rejects(spawn({program:"relative",cpu_millicores:800}),/absolute guest path/);
    assert.equal((await inspect(a.id)).cpu_effective_millicores,900);
    const b = await launch({...busy,cpu_reserve_millicores:100,cpu_weight:300});
    const locked = await launch({cpu_millicores:200,resources_locked:true});
    assert.equal((await call("sys.proc.rebalance")).committed_millicores,500);
    await assert.rejects(spawn({cpu_millicores:501}),/insufficient CPU/);
    await assert.rejects(spawn({cpu_reserve_millicores:501,cpu_millicores:800}),/insufficient CPU/);
    await assert.rejects(pool(499),/insufficient CPU/);
    await assert.rejects(change(a,{cpu_millicores:199}),/below reservation/);
    await assert.rejects(change(a,{resources_locked:true}),/cannot lock/);
    await assert.rejects(wait(locked,100),/locked/);
    await assert.rejects(wait({...a,pid:b.pid},100),/PID does not match/);
    await assert.rejects(wait(a,60001),/Invalid tool arguments/);
    await observe(a,325);
    await observe(b,475);
    const sample = async () => [(await inspect(a.id)).cpu_us,(await inspect(b.id)).cpu_us];
    const start = performance.now();
    const before = await sample();
    await delay(1500);
    const after = await sample();
    const elapsedMs = performance.now()-start;
    const used = after.map((v,i)=>Math.round((v-before[i])/elapsedMs));
    assert(used[0]>=150 && used[0]<425 && used[1]>=250 && used[1]<575,JSON.stringify(used));
    assert.equal((await wait(a,10000)).waiting_model,true);
    await assert.rejects(wait(a,1000),/already active/);
    await observe(a,200);
    await observe(b,600);
    await call("sys.proc.freeze",{id:a.id});
    assert.equal((await wait(a,0)).frozen,true);
    await pool(650);
    await observe(b,250);
    assert.equal((await inspect(a.id)).frozen,true);
    await pool(0);
    await call("sys.proc.wake",{id:a.id});
    await observe(a,325);
    await wait(a,250);
    assert.equal((await observe(a,325)).waiting_model,false);
    await change(b,{cpu_millicores:300});
    await observe(b,300);
    await observe(a,500);
    const fixed = await launch({cpu_millicores:100});
    await assert.rejects(wait(fixed,100),/requires a CPU reservation/);
    await assert.rejects(change(fixed,{cpu_millicores:501}),/insufficient CPU/);
    await change(fixed,{cpu_millicores:500});
    await observe(a,200);
    await observe(b,100);
    assert.equal((await inspect(locked.id)).cpu_millicores,200);
    for (const {id} of [fixed,locked,b,a]) await call("sys.proc.stop",{id});
    await assert.rejects(wait(a,0),/exited/);
    assert.equal((await call("sys.proc.rebalance")).committed_millicores,0);
    // An explicit pool charges fixed jobs even before the first reservation.
    await pool(450);
    const regular = await launch({cpu_millicores:350});
    await assert.rejects(call("sys.proc.run",{program:"/bin/true"}),/insufficient CPU/);
    await assert.rejects(pool(349),/insufficient CPU/);
    await assert.rejects(change(regular,{cpu_millicores:451}),/insufficient CPU/);
    const sync = await call("sys.proc.run",{program:"/bin/sleep",args:[".15"],
      idle_ms:50,cpu_millicores:100,cpu_reserve_millicores:100});
    assert.equal(sync.exit_code,0,JSON.stringify(sync));
    assert.equal(sync.running,false);
    assert.equal((await call("sys.proc.rebalance")).committed_millicores,350);
    // Legacy jobs may overcommit again when the cap and reservations clear.
    await pool(0);
    const peer = await launch({cpu_millicores:900});
    await assert.rejects(pool(1000),/insufficient CPU/);
    await assert.rejects(spawn({cpu_reserve_millicores:10}),/insufficient CPU/);
    for (const {id} of [regular,peer]) await call("sys.proc.stop",{id});
    console.log(JSON.stringify({kind:"reservations",vcpus:1,floors:[200,100],
      effective:[325,475],elapsedMs,used,ok:true}));
  } finally {
    await client.close();
  }
}

async function bulk() {
  const {client,transport,call} = guest({VCPUS:"4",GUEST_RAM:"512M",MAX_JOBS:"128"});
  try {
    await client.connect(transport,{timeout:15000});
    for (let i=0; i<128; i++) {
      await call("sys.proc.spawn",{program:"/bin/sh",args:["-ec","while :; do :; done"],
        idle_ms:60000,cpu_reserve_millicores:10,cpu_millicores:20,memory_request_bytes:2*1024**2});
    }
    const ready = (await until(()=>call("sys.proc.list"),({jobs})=>
      jobs.length===128 && jobs.every(j=>j.pid>1 && j.cpu_effective_millicores===20))).jobs;
    assert.equal(new Set(ready.map(j=>j.pid)).size,128);
    // Linux unthrottles a cgroup on bandwidth changes. Compare a burst
    // against one quota period of breathing room between updates.
    for (const pauseMs of [0,100]) {
      const rows = [];
      for (let i=0; i<50; i++) {
        if (pauseMs) await delay(pauseMs);
        const pool_millicores = i%2 ? 2560 : 1280;
        const start = performance.now();
        const result = await call("sys.proc.rebalance",{pool_millicores});
        const roundtripMs = performance.now()-start;
        assert.equal(result.committed_millicores,1280);
        assert.equal(result.pool_millicores,pool_millicores);
        rows.push({roundtripMs,guestUs:result.elapsed_us,changed:result.changed_jobs});
      }
      const distribution = field => {
        const times = rows.map(r=>r[field]).sort((a,b)=>a-b);
        return {p50:times[24],p95:times[47],max:times[49]};
      };
      const full = rows.filter(r=>r.changed===128).length;
      console.log(JSON.stringify({kind:"bulk",vcpus:4,jobs:128,pauseMs,passes:rows.length,full,
        guestUs:distribution("guestUs"),roundtripMs:distribution("roundtripMs"),
        under5ms:rows.filter(r=>r.changed===128 && r.roundtripMs<5).length,rows}));
      assert.equal(full,rows.length,"incomplete policy sweep");
      const {jobs} = await call("sys.proc.list");
      assert.equal(jobs.length,128);
      assert(jobs.every((j,i)=>j.pid===ready[i].pid && j.cpu_effective_millicores===20 && !j.frozen));
    }
  } finally {
    await client.close();
  }
}

await reservations();
await bulk();
