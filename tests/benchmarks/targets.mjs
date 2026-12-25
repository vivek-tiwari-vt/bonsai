// Validate the release samples before checking deadlines. Missing or mislabeled
// attempts invalidate the comparison, even if the other samples look fast.
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {join} from "node:path";

const directory = process.argv[2];
assert(directory, "Usage: node tests/benchmarks/targets.mjs DIRECTORY [KVM_DIRECTORY]");
const rows = (name, dir=directory) => readFileSync(join(dir,name+".jsonl"),"utf8")
  .trim().split("\n").map(line=>JSON.parse(line));
function rounds(samples,count) {
  assert.equal(samples.length,count);
  assert(samples.every((r,i)=>r.round===i+1),"Missing, reordered or repeated attempt");
  return samples;
}
function median(samples,key) {
  const data = samples.map(r=>r[key]).sort((a,b)=>a-b);
  assert(data.length && data.every(n=>Number.isFinite(n) && n>0), key);
  return (data[Math.floor((data.length-1)/2)]+data[Math.floor(data.length/2)])/2;
}
function check(name,pass,value) {
  console.log(pass?"PASS":"MISS",name,value);
  if (!pass) process.exitCode=1;
}
function boots(name,samples,fresh) {
  rounds(samples,100);
  assert(samples.every(r=>r.freshInstall===fresh),name);
  const hits = samples.filter(r=>r.ok && r.shellMs<100 && r.mcpMs<100 && r.mcpMs>0 &&
    r.shellMs>=r.mcpMs && (r.kind==="strict"
      ? r.initMs<15 && r.usedBytes>0 && r.usedBytes<=30_000_000
      : r.commandMs>=r.shellMs)).length;
  check(name+" <100ms",hits===100,hits+"/100");
}
for (const name of ["qemu","qloaded","installed","fresh","loaded","repeat","utility","root"]) {
  const series = rows(name);
  const loaded = ["qloaded","loaded","repeat","utility","root"].includes(name);
  if (loaded) {
    const pressure = series.pop();
    assert(pressure.kind==="sustained" && pressure.count===128 && pressure.minCpuUs>0 &&
      pressure.ok && pressure.runs===100 && pressure.cpus==="4" &&
      pressure.qos===(name==="utility"?"utility":"default"),name);
  }
  const qemu = name==="qemu" || name==="qloaded";
  assert(series.every(r=>r.kind==="strict" && r.vmm===(qemu?undefined:"fixed-hvf")),name);
  boots(name,series,name==="root"?"guest":loaded||name==="fresh"?true:undefined);
  if (name==="qemu") {
    const p50 = median(series,"shellMs");
    check("QEMU shell median <30ms",p50<30,p50.toFixed(3));
  }
}
const base = rounds(rows("latency").filter(r=>r.kind==="rootfs"),30);
check("base <2MiB",base.every(r=>r.imageBytes>0 && r.imageBytes<2**21),base[0].imageBytes);
const command = median(rounds(rows("warm").filter(r=>r.kind==="warm" && r.name==="true"),100),"commandMs");
check("isolated true median <0.5ms",command<0.5,command.toFixed(3));
for (const pause of [0,100]) {
  const group = rows("scheduler").find(r=>r.kind==="bulk" && r.pauseMs===pause);
  assert(group?.jobs===128 && group.rows.length===50 && group.rows.every(r=>r.changed===128));
  // Use the scheduler's nearest-rank definition and cross-check the summary.
  const p50 = group.rows.map(r=>r.roundtripMs).sort((a,b)=>a-b)[24];
  assert.equal(p50,group.roundtripMs.p50);
  assert(p50>0 && Number.isFinite(p50));
  check("128 quotas median <5ms, pause "+pause+"ms",p50<5,p50.toFixed(3));
}
for (const action of ["write","read"]) {
  const small = rounds(rows("reuse").filter(r=>r.name==="batch-"+action),256);
  assert(small.every(r=>r.reusable && r.bytes===32768));
  const large = rounds(rows("transfer"),100);
  assert(large.every(r=>r.bytes===122880));
  for (const [size,p50] of [["32 KiB",median(small,"MiBps")],["120 KiB",median(large,action+"MiBps")]]) {
    check(size+" "+action+" median >100 MiB/s",p50>100,p50.toFixed(2));
  }
}
if (process.argv[3]) {
  for (const name of ["boots","fresh","pressure"]) {
    const series = rows(name,process.argv[3]);
    if (name==="pressure") {
      const load = series.pop();
      assert(load.kind==="firecracker-pressure" && load.ok && load.count===128 && load.minCpuMs>0);
    }
    assert.equal(series.length,120);
    boots("KVM "+name,series.filter(r=>r.kind==="firecracker-cold"),name==="boots"?undefined:true);
    assert(rounds(series.filter(r=>r.kind==="firecracker-restore"),20).every(r=>r.ok && r.commandMs>0));
  }
}
