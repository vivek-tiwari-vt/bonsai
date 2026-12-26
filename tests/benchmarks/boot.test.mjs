// Protocol fixture only. Model a fast guest after a slow launcher without a VM.
import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdirSync,mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {test} from "node:test";
import {fileURLToPath} from "node:url";

test("a late readiness notification fails both the launcher and report", t=>{
  const cwd=mkdtempSync(join(tmpdir(),"bonsai-readiness-"));
  t.after(()=>rmSync(cwd,{recursive:true,force:true}));
  mkdirSync(join(cwd,"build"));
  writeFileSync(join(cwd,"build/bench"),`#!/bin/sh
sleep 0.15
echo BONSAI_BENCH_READY
echo shell_ready_ms=30 mcp_ready_ms=29 launch_to_init_done_ms=28 init_us=250 guest_used_bytes=12000000 host_rss_kib=40000
`,{mode:0o700});
  const run=(script,...args)=>spawnSync(process.execPath,[fileURLToPath(new URL(script,import.meta.url)),...args],
    {cwd,env:{PATH:process.env.PATH,BOOT_RUNS:"1",BONSAI_TRUSTED_FIXTURE:"1"},encoding:"utf8",timeout:5000});
  const launch=run("boot.mjs");
  assert.equal(launch.status,1,launch.stderr);
  const sample=JSON.parse(launch.stdout);
  assert(sample.ok && sample.shellMs===30 && sample.endToEndMs>=100);
  assert.equal(sample.trustedFixture,true);
  // Identical timings from a normal run must stay in a separate group.
  writeFileSync(join(cwd,"trial.jsonl"),launch.stdout+JSON.stringify({...sample,trustedFixture:undefined}));
  const report=run("report.mjs","trial.jsonl");
  assert.equal(report.status,1,report.stderr);
  const rows=report.stdout.trim().split("\n").map(line=>JSON.parse(line));
  assert.deepEqual(rows.map(r=>[r.test,r.passed,r.endToEndPassed]),[
    ["strict trusted-fixture",1,0],["strict",1,0],
  ]);
});

test("release and trusted fixture checks reject each other's samples", t=>{
  const dir=mkdtempSync(join(tmpdir(),"bonsai-fixture-mode-"));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  writeFileSync(join(dir,"ordinary.jsonl"),"");
  for (const fixture of [true,false]) {
    const row={kind:"strict",vmm:"fixed-hvf",trustedFixture:fixture||undefined};
    writeFileSync(join(dir,"first.jsonl"),JSON.stringify(row));
    const gate=fileURLToPath(new URL("targets.mjs",import.meta.url));
    const result=spawnSync(process.execPath,[gate,dir,...(fixture?[]:["--fixture-boots"])],
      {encoding:"utf8",timeout:5000});
    assert.equal(result.status,1);
    assert.match(result.stderr,/first fixture mode/);
  }
});
