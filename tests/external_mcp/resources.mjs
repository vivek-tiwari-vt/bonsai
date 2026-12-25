import assert from "node:assert/strict";
import {setTimeout as delay} from "node:timers/promises";
import {guest} from "./guest.mjs";

const {client,transport,call} = guest({VCPUS:"1",GUEST_RAM:"128M"});
const change = "sys.proc.resources";
const inspect = id => call("sys.proc.inspect",{id});
// The busy child consumes the budget. Its parent reports kernel values, so
// changing only the registry's cached fields cannot satisfy this check.
const worker = `
  group=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
  test ! -w "$group/cpu.max"
  while :; do :; done &
  last=""
  while :; do
    read quota period < "$group/cpu.max"
    read weight < "$group/cpu.weight"
    read tasks < "$group/pids.max"
    current="$quota $period $weight $tasks"
    if [ "$last" != "$current" ]; then echo "$current"; last=$current; fi
    sleep .1
  done`;

async function observed(id, cpu, weight, tasks, locked) {
  const expected = `${cpu*100} 100000 ${weight} ${tasks}\n`;
  let job;
  for (let n=0; n<100; n++) {
    job = await inspect(id);
    assert(job.running, JSON.stringify(job));
    if (job.pid && job.stdout.endsWith(expected)) break;
    await delay(25);
  }
  assert(job.pid > 1 && job.stdout.endsWith(expected), JSON.stringify(job));
  assert.deepEqual([job.cpu_millicores,job.cpu_weight,job.pids_limit,job.resources_locked],
    [cpu,weight,tasks,locked]);
  return {id,pid:job.pid};
}

async function measure(low, high) {
  const sample = async () => {
    const {cpu_us} = await inspect(low.id);
    return [cpu_us,(await inspect(high.id)).cpu_us];
  };
  const start = performance.now();
  const before = await sample();
  await delay(1500);
  const after = await sample();
  const elapsedMs = performance.now()-start;
  const [lowUsed,highUsed] = after.map((v,i)=>Math.round((v-before[i])/elapsedMs));
  const result = {lowPid:low.pid,highPid:high.pid,elapsedMs,lowUsed,highUsed};
  assert(lowUsed > 0 && highUsed > 2*lowUsed, JSON.stringify(result));
  return result;
}

try {
  await client.connect(transport,{timeout:15000});
  for (const args of [{cpu_millicores:9},{cpu_millicores:1001},{cpu_weight:0},
    {cpu_weight:10001},{pids_limit:1},{pids_limit:513},{resources_locked:"true"}]) {
    await assert.rejects(call("sys.proc.run",{program:"/bin/true",...args}),/Invalid tool arguments|cpu_millicores/);
  }
  const launch = args => call("sys.proc.spawn",{program:"/bin/sh",args:["-ec",worker],idle_ms:60000,...args});
  const a = await observed((await launch({cpu_millicores:150,cpu_weight:80,pids_limit:12})).id,150,80,12,false);
  const b = await observed((await launch({cpu_millicores:650})).id,650,100,64,false);
  assert.notEqual(a.pid,b.pid);
  const listing = await call("sys.proc.list");
  assert.deepEqual(listing.jobs.map(({id,pid})=>({id,pid})), [a,b]);
  assert(listing.jobs.every(job=>!("stdout" in job || "stderr" in job)));
  for (const args of [{id:a.id,cpu_weight:42},{...a,pid:b.pid,cpu_weight:42},{...a,cpu_millicores:1001},
    {...a,cpu_millicores:500,cpu_weight:99},{...a,resources_locked:false},a]) {
    await assert.rejects(call(change,args),/Invalid tool arguments|sys.proc.resources/);
  }
  const before = await measure(a,b);
  await call(change,{...b,cpu_millicores:150,resources_locked:true});
  await call("sys.proc.freeze",{id:a.id});
  await call(change,{...a,cpu_weight:120});
  await call(change,{...a,cpu_millicores:650});
  assert.equal((await inspect(a.id)).frozen,true);
  assert.equal((await call("sys.proc.list")).jobs[0].frozen,true);
  await call("sys.proc.wake",{id:a.id});
  await call(change,{...a,resources_locked:true});
  await observed(a.id,650,120,12,true);
  await observed(b.id,150,100,64,true);
  for (const ref of [a,b]) {
    await assert.rejects(call(change,{...ref,cpu_weight:300}),/locked/);
  }
  const after = await measure(b,a);
  // Allow for the 100 ms quota period straddling each sampling boundary.
  for (const sample of [before,after]) {
    assert(sample.lowUsed <= 250 && sample.highUsed <= 800, JSON.stringify(sample));
  }
  for (const ref of [a,b]) {
    await call("sys.proc.stop",{id:ref.id});
    await assert.rejects(call(change,{...ref,cpu_millicores:500}),/exited/);
  }
  const fixed = await observed((await launch({resources_locked:true})).id,500,100,64,true);
  await assert.rejects(call(change,{...fixed,cpu_millicores:1000}),/locked/);
  await call("sys.proc.stop",{id:fixed.id});
  // With both ceilings at one vCPU, only the weight differentiates these jobs.
  const weighted = async weight => await observed((await launch({
    cpu_millicores:1000,cpu_weight:weight,
  })).id,1000,weight,64,false);
  const light = await weighted(100);
  const heavy = await weighted(400);
  const weights = await measure(light,heavy);
  for (const {id} of [light,heavy]) await call("sys.proc.stop",{id});
  assert.equal((await call("sys.proc.memory")).active_jobs,0);
  assert.deepEqual(await call("sys.proc.list"),{jobs:[]});
  const capped = await call("sys.proc.run",{program:"/bin/sh",args:["-ec",
    'test -z "$AGENT_CPU_WEIGHT$AGENT_PIDS$AGENT_CPU_US"; echo ok'],
    pids_limit:2,cpu_millicores:10,cpu_weight:10000});
  assert.equal(capped.stdout,"ok\n",capped.stderr);
  assert.equal(capped.exit_code,0);
  console.log(JSON.stringify({kind:"resources",unit:"millicores",low:150,high:650,before,after,weights,ok:true}));
} finally {
  await client.close();
}
