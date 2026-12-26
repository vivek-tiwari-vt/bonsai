// Validate the release samples before checking deadlines. Missing or mislabeled
// attempts invalidate the comparison, even if the other samples look fast.
import assert from "node:assert/strict";
import {existsSync,readFileSync} from "node:fs";
import {join} from "node:path";
import {checkGuest,requireDedicated,requireMitigations} from "../firecracker/host.mjs";

const directory = process.argv[2];
assert(directory, "Usage: node tests/benchmarks/targets.mjs DIRECTORY [KVM_DIRECTORY | --fixture-boots]");
const fixtures=process.argv[3]==="--fixture-boots";
if (fixtures) {
  assert.equal(process.argv.length,4);
  console.log("Trusted fixture timings only. No CPU or release qualification.");
}
const rows = (name, dir=directory) => readFileSync(join(dir,name+".jsonl"),"utf8")
  .trim().split("\n").map(line=>JSON.parse(line));
const positive = n=>Number.isFinite(n) && n>0;
function rounds(samples,count) {
  assert.equal(samples.length,count);
  assert(samples.every((r,i)=>r.round===i+1),"Missing, reordered or repeated attempt");
  return samples;
}
function median(samples,key) {
  const data = samples.map(r=>r[key]).sort((a,b)=>a-b);
  assert(data.length && data.every(positive), key);
  return (data[Math.floor((data.length-1)/2)]+data[Math.floor(data.length/2)])/2;
}
function check(name,pass,value) {
  console.log(pass?"PASS":"MISS",name,value);
  if (!pass) process.exitCode=1;
}
function boots(name,samples,fresh,count=100) {
  rounds(samples,count);
  assert(samples.every(r=>r.freshInstall===fresh),name);
  const ready = r=>r.ok===true && positive(r.shellMs) && r.shellMs<100 && positive(r.mcpMs) &&
    r.shellMs>=r.mcpMs && (r.kind==="strict"
      ? positive(r.initMs) && r.initMs<15 && positive(r.usedBytes) && r.usedBytes<=30_000_000
      : positive(r.commandMs) && r.commandMs>=r.shellMs);
  const hits = samples.filter(ready).length;
  check(name+" <100ms",hits===count,hits+"/"+count);
  if (samples[0].kind==="strict" && samples.some(r=>Object.hasOwn(r,"endToEndMs"))) {
    assert(samples.every(r=>positive(r.endToEndMs)),name+" incomplete endToEndMs");
    const total = samples.filter(r=>ready(r) && r.endToEndMs>=r.shellMs && r.endToEndMs<100).length;
    check(name+" end to end <100ms",total===count,total+"/"+count);
  }
}
const nativeStage=fixtures || existsSync(join(directory,"ordinary.jsonl")) ||
  existsSync(join(directory,"ordinary2.jsonl")) || rows("fresh").some(r=>Object.hasOwn(r,"stagedFiles"));
const background=["background","background2","ordinary-background","ordinary-background2"];
const extended=fixtures || ["first",...background].some(n=>existsSync(join(directory,n+".jsonl")));
for (const [name,fresh,loaded] of fixtures ? [
  ["first",true],["installed",undefined,true],["images","images",true],
  ["loaded",true,true],["repeat",true,true],["ordinary",true,true],["utility",true,true],
] : [
  ...(extended ? [["first",true],...background.map(n=>[n,true,true])] : []),
  ["qemu"],["qloaded",true,true],["installed"],["fresh",true],
  ...(nativeStage ? [["ordinary",true,true],["ordinary2",true,true]] : []),
  ["loaded",true,true],["repeat",true,true],["utility",true,true],
  ["root","guest",true],["images","images",true],
  ...(extended ? [["images2","images",true],["images3","images",true]] : []),
]) {
  if (!fixtures && name==="images" && !existsSync(join(directory,"images.jsonl")) &&
      !rows("qemu").some(r=>Object.hasOwn(r,"endToEndMs"))) continue;
  const series = rows(name);
  if (loaded) {
    const pressure = series.pop();
    assert(pressure.kind==="sustained" && pressure.count===128 && positive(pressure.minCpuUs) &&
      pressure.ok===true && pressure.runs===100 && pressure.cpus==="4" &&
      pressure.qos===(background.includes(name)?"background":name==="utility"?"utility":"default"),name);
    if (extended) assert(positive(pressure.elapsedMs) && positive(pressure.totalCpuUs) &&
      pressure.totalCpuUs>=pressure.minCpuUs*pressure.count,name+" CPU progress");
  }
  const qemu = name==="qemu" || name==="qloaded";
  assert(series.every(r=>r.trustedFixture===(fixtures?true:undefined)),name+" fixture mode");
  assert(series.every(r=>r.kind==="strict" && r.vmm===(qemu?undefined:"fixed-hvf")),name);
  if (nativeStage) {
    const copies=fresh===true ? 3 : fresh==="images" ? 2 : fresh==="guest" ? 1 : 0;
    for (const r of series) {
      assert(positive(r.endToEndMs) && r.endToEndMs>=r.shellMs,name+" incomplete endToEndMs");
      assert.equal(r.vmmCopy,name.startsWith("ordinary") ? true : undefined,name+" copy mode");
      assert.equal(r.stagedFiles,copies||undefined,name+" staged files");
      if (copies) assert(positive(r.stageMs) && r.endToEndMs+0.002>=r.stageMs+r.shellMs,name+" staging time");
      if (!qemu) assert(positive(r.entryMs) && positive(r.entryCpuMs) &&
        r.entryMs<=r.vmmMainMs+0.002 && r.vmmMainMs<=r.vmmInitMs &&
        r.vmmInitMs<=r.shellMs,name+" VMM entry timing");
    }
  }
  boots(name,series,fresh,name==="first"?5:100);
  if (name==="qemu") {
    const p50 = median(series,"shellMs");
    check("QEMU shell median <30ms",p50<30,p50.toFixed(3));
  }
}
if (fixtures) process.exit(process.exitCode ?? 0);
const base = rounds(rows("latency").filter(r=>r.kind==="rootfs"),30);
check("base <2MiB",base.every(r=>r.imageBytes>0 && r.imageBytes<2**21),base[0].imageBytes);
function schedule(name) {
  const scheduler = rows(name);
  assert(scheduler.length===3 && scheduler.some(r=>r.kind==="reservations" && r.ok===true));
  for (const pause of [0,100]) {
    const group = scheduler.find(r=>r.kind==="bulk" && r.pauseMs===pause);
    assert(group?.vcpus===4 && group.jobs===128 && group.passes===50 && group.full===50 &&
      group.rows.length===50 && group.rows.every(r=>r.changed===128));
    // Match the scheduler's nearest-rank summaries, but gate on every call.
    for (const key of ["roundtripMs","guestUs"]) {
      const times = group.rows.map(r=>r[key]).sort((a,b)=>a-b);
      assert(times.every(positive),"Invalid scheduler "+key);
      assert.deepEqual(group[key],{p50:times[24],p95:times[47],max:times[49]});
    }
    const hits = group.rows.filter(r=>r.roundtripMs<5).length;
    assert.equal(group.under5ms,hits);
    const {p50,max} = group.roundtripMs;
    check(name+" 128 quotas <5ms, pause "+pause+"ms",hits===50 && group.guestUs.max<5000,
      hits+"/50, median "+p50.toFixed(3)+"ms, max "+max.toFixed(3)+"ms");
  }
}
for (const [name,kinds,levels] of [
  ["stress",["shell","python","node","codex"],[8,16,32,64,96,128]],
  ["capacity",["shell"],[512]],
]) {
  const batches = rows(name);
  assert.equal(batches.length,kinds.length*levels.length*3,name);
  for (const kind of kinds) for (const count of levels) {
    rounds(batches.filter(r=>r.kind===kind && r.count===count),3);
  }
  const passed = batches.filter(r=>{
    const end = r.kind==="codex"?r.stoppedMs:r.completedMs;
    return r.ok===true && !r.error && r.cpus==="4" && r.ram==="2048M" &&
      r.droppedEvents===0 && positive(r.readyMs) && positive(end) && end>=r.readyMs &&
      (r.count<128 || r["job"+(r.count+1)+"Rejected"]===true);
  }).length;
  check(name+" batches",passed===batches.length,passed+"/"+batches.length);
}
function sdk(prefix) {
  const command = median(rounds(rows(prefix+"warm").filter(r=>r.kind==="warm" && r.name==="true"),100),"commandMs");
  check(prefix+"isolated true median <0.5ms",command<0.5,command.toFixed(3));
  schedule(prefix+"scheduler");
  for (const action of ["write","read"]) {
    const small = rounds(rows(prefix+"reuse").filter(r=>r.name==="batch-"+action),256);
    assert(small.every(r=>r.reusable && r.bytes===32768));
    const large = rounds(rows(prefix+"transfer"),100);
    assert(large.every(r=>r.bytes===122880));
    for (const [size,p50] of [["32 KiB",median(small,"MiBps")],["120 KiB",median(large,action+"MiBps")]]) {
      check(prefix+size+" "+action+" median >100 MiB/s",p50>100,p50.toFixed(2));
    }
  }
}
sdk("");
if (["warm","scheduler","repeat","reuse","transfer"].some(n=>existsSync(join(directory,"direct-"+n+".jsonl")))) {
  sdk("direct-");
  schedule("direct-repeat");
}
if (nativeStage) {
  const [a,b]=rows("paired").map(r=>r.image);
  assert.notEqual(a,b);
  assert.match(a,/^[a-f0-9]{64}$/);
  assert.match(b,/^[a-f0-9]{64}$/);
  for (const name of ["paired","reverse","paired2","reverse2"]) {
    const paired=rows(name);
    assert.equal(paired.length,4);
    const order=name.startsWith("reverse") ? [b,a,a,b] : [a,b,b,a];
    for (const [i,r] of paired.entries()) {
      assert(r.kind==="paired" && r.trial===i+1 && r.direct===true && r.image===order[i]);
      assert.equal(r.samples.length,768);
      for (const action of ["true","write","read"]) {
        const series=rounds(r.samples.filter(s=>s.name===action),256);
        assert(series.every(s=>positive(s.elapsedMs)),"invalid paired timing");
      }
    }
  }
  const stops=rows("stop");
  assert.equal(stops.length,12);
  for (const count of [96,128]) rounds(stops.filter(r=>r.count===count),6);
  check("Codex shutdown stress",stops.every(r=>r.ok===true && r.kind==="codex" &&
    r.droppedEvents===0 && positive(r.readyMs) && r.stoppedMs>=r.readyMs &&
    (r.count!==128 || r.job129Rejected===true)),stops.length+" batches");
}
if (process.argv[3]) {
  const path = join(process.argv[3],"host.json");
  const names = ["boots","fresh","pressure"];
  if (existsSync(path)) {
    const host=JSON.parse(readFileSync(path,"utf8"));
    const {arch,mode,states}=host;
    assert(["x64","arm64"].includes(arch) && ["hardware-kvm","no-virtualization-detected"].includes(mode));
    const dedicated=mode==="no-virtualization-detected";
    requireMitigations(arch,states,dedicated);
    const containerPath=join(process.argv[3],"container.json");
    if (dedicated) {
      assert(!existsSync(containerPath),"Mixed dedicated and hosted KVM evidence");
      requireDedicated(arch,host.evidence);
      assert.deepEqual(JSON.parse(readFileSync(join(process.argv[3],"host-final.json"),"utf8")),host,
        "Dedicated KVM host evidence changed during the suite");
    }
    console.log("PASS KVM host CPU mitigations",arch,mode);
    if (nativeStage && !dedicated) {
      const container=JSON.parse(readFileSync(containerPath,"utf8"));
      assert(container.arch===arch && container.mode===mode,"KVM container mismatch");
      requireMitigations(arch,container.states,false,"container");
      console.log("PASS KVM container CPU mitigations",arch);
    }
    const log=readFileSync(join(process.argv[3],"verification.txt"),"utf8");
    if (nativeStage || dedicated) {
      assert(/^BONSAI_TIMELINE_OK$/m.test(log) && /^BONSAI_FIRECRACKER_OK$/m.test(log),"missing isolation checks");
    }
    if (arch==="x64") {
      if ((extended && mode==="hardware-kvm") || existsSync(join(process.argv[3],"ram-pressure.jsonl"))) {
        names.push("ram-pressure");
      }
      // The independent controller log records each completed pressure series.
      if ((log.match(/"test":"firecracker-pressure /g)||[]).length>=3 ||
          existsSync(join(process.argv[3],"core-pressure.jsonl"))) names.push("core-pressure");
    }
    if (nativeStage || dedicated || /^GUEST_CPU /m.test(log) || existsSync(containerPath)) {
      checkGuest(log,arch,dedicated);
      check("KVM guest CPU verification",/^BONSAI_GUEST_CPU_OK$/m.test(log),arch);
    } else console.log("UNVERIFIED full KVM guest CPU report");
  } else {
    assert(!nativeStage,"Missing KVM host evidence");
    console.log("UNVERIFIED KVM host CPU mitigations (no host.json)");
  }
  for (const name of names) {
    const series = rows(name,process.argv[3]);
    if (name.endsWith("pressure")) {
      const load = series.pop();
      assert(load.kind==="firecracker-pressure" && load.ok===true && load.count===128 && positive(load.minCpuMs));
      if (name==="core-pressure") {
        const cpus = value => {
          assert.match(value,/^\d+(,\d+)*$/);
          return value.split(",").map(Number);
        };
        const reserved=cpus(load.reservedCore), workers=cpus(load.workers);
        const all=[...reserved,...workers];
        assert(reserved[0]===load.foreground && all.length===load.cpus &&
          new Set(all).size===all.length,"invalid reserved CPU placement");
      } else assert.equal(load.reservedCore,undefined,"unexpected CPU reservation");
    }
    assert.equal(series.length,120);
    const ram = name==="ram-pressure" ? true : undefined;
    assert(series.every(r=>r.ramRoot===ram && r.ramRootVerified===ram),"invalid KVM root evidence");
    const cold=series.filter(r=>r.kind==="firecracker-cold");
    if (nativeStage) assert(cold.every(r=>positive(r.diskMs) &&
      (name==="boots" ? r.stagedMs===undefined : r.stagedMs>=r.diskMs && r.apiMs>=r.stagedMs) &&
      r.apiMs>=r.diskMs && r.startAckMs>=r.apiMs && r.initMarkerMs>=r.startAckMs &&
      r.mcpMs>=r.initMarkerMs && r.commandMs>=r.shellMs),"invalid KVM timing");
    boots("KVM "+name,cold,name==="boots"?undefined:true);
    assert(rounds(series.filter(r=>r.kind==="firecracker-restore"),20).every(r=>r.ok===true && positive(r.commandMs)));
  }
}
