// Real isolated branches and a private volume. Never use the operator's workspace.
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {existsSync,mkdtempSync,readFileSync,rmSync,statSync,symlinkSync,writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {guest} from "./guest.mjs";
import {runTests,saveTask,resumeTask,speculate} from "../../tools/workflows.mjs";

const dir = mkdtempSync(resolve("build/workflows-"));
const disk = dir+"/state.img";
const file = dir+"/task";
const runtime = "1".repeat(64);
const shell = (id,code) => ({id,program:"/bin/sh",args:["-ec",code]});
const tests = [shell("first","test \"$(cat alpha)\" = one"),shell("second","test \"$(cat /workspace/beta)\" = two")];
async function session(exercise) {
  const {client,transport,call} = guest({WORKSPACE_IMAGE:disk});
  try {
    await client.connect(transport,{timeout:15000});
    return await exercise(call);
  } finally { await client.close(); }
}
try {
  execFileSync("tools/workspace-create.sh",[disk,"64"]);
  const receipt = await session(async call => {
    await call("sys.fs.transfer",{paths:["alpha","beta"],contents:["one","two"]});
    const {snapshot} = await call("sys.state.checkpoint",{label:"baseline"});
    const history = await runTests(call,{snapshot,runtime,tests});
    assert(history.passed);
    assert.deepEqual(history.results.map(t => t.files),[["alpha"],["beta"]]);
    const operations = [shell("wrong","echo waste > extra"),shell("edit","echo three > beta"),
      shell("fail","exit 5")];
    let diff;
    const selected = await speculate(call,{label:"edits",operations},async rows => {
      assert.equal(rows[2].exit,5);
      assert.equal((await call("sys.fs.read",{path:"beta"})).content,"two");
      diff = rows[1];
      return "edit";
    });
    assert.equal(selected.winner,"edit");
    assert.deepEqual((await call("sys.fs.context",{path_contains:"extra"})).matches,[]);
    const {snapshot:edited} = await call("sys.state.checkpoint",{label:"edited"});
    const plan = {snapshot:edited,runtime,tests,history,diff};
    const rerun = await runTests(call,plan);
    assert.deepEqual(rerun.priority,["second"]);
    assert.deepEqual(rerun.results.map(t=>[t.id,t.passed]),[["second",false],["first",true]]);
    assert(!rerun.passed);
    for (const change of [{runtime:"2".repeat(64)},{diff:{...diff,truncated:true}},
      {diff:{changes:[{path:"new"}],truncated:false}}]) {
      const fallback = await runTests(call,{...plan,...change});
      assert.deepEqual(fallback.results.map(t=>t.id),["first","second"]);
    }
    const lost = await runTests(async (name,args)=>{
      const info = await call(name,args);
      return name === "sys.flight.logs" ? {...info,guest_dropped_events:1} : info;
    },plan);
    assert(lost.results.every(t=>t.files===null));
    assert.deepEqual((await runTests(call,{...plan,history:lost})).priority,[]);
    const data = {runtime,goal:"Fix totals",decisions:["Use integer cents"],next:"Check rounding",
      tests:rerun.results.map(t=>({...t,stdout:"omit this"}))};
    await assert.rejects(saveTask(async (tool,args)=>{
      if (tool==="sys.state.sync") throw Error("sync unavailable");
      return call(tool,args);
    },file,data),/sync unavailable/);
    assert(!existsSync(file));
    const receipt = await saveTask(call,file,data);
    assert.equal(statSync(file).mode & 0o777,0o600);
    assert(!readFileSync(file,"utf8").includes("omit this"));
    await assert.rejects(saveTask(call,file,data),{code:"EEXIST"});
    await call("sys.fs.write",{path:"beta",content:"new work"});
    await call("sys.state.sync");
    console.log(JSON.stringify({learned:history.results.map(t=>t.files),priority:rerun.priority,
      fullSuite:rerun.results.length,winner:selected.winner,fallbacks:4}));
    return receipt;
  });
  await session(async call => {
    const args = {runtime,digest:receipt.digest};
    const task = await resumeTask(call,file,args);
    assert.equal(task.next,"Check rounding");
    assert.deepEqual(task.decisions,["Use integer cents"]);
    assert.deepEqual(task.tests,[{id:"second",passed:false},{id:"first",passed:true}]);
    const {branches:[branch]} = await call("sys.state.branch",{snapshot:task.snapshot,count:1});
    assert.equal((await call("sys.fs.read",{branch,path:"beta"})).content,"three\n");
    await call("sys.state.discard",{branch});
    assert.equal((await call("sys.fs.read",{path:"beta"})).content,"new work");
    await assert.rejects(resumeTask(call,file,{...args,runtime:"3".repeat(64)}),/mismatch/);
    symlinkSync(file,file+"-link");
    await assert.rejects(resumeTask(call,file+"-link",args),{code:"ELOOP"});
    writeFileSync(file,"tamper");
    await assert.rejects(resumeTask(call,file,args),/digest mismatch/);
    const operations = [shell("edit","echo unwanted > beta"),shell("bad","exit 1")];
    await assert.rejects(speculate(call,{label:"egress",operations:[{...operations[0],egress:true}]}),
      /Invalid workflow/);
    const discarded = await speculate(call,{label:"unused",operations});
    assert.equal(discarded.winner,null);
    await assert.rejects(speculate(call,{label:"bad",operations},()=>"bad"),/Ineligible/);
    await assert.rejects(speculate(call,{label:"stale",operations},async () => {
      await call("sys.fs.write",{path:"beta",content:"operator"});
      return "edit";
    }),/Stale/);
    await assert.rejects(speculate(call,{label:"changed",operations},async ([{branch}]) => {
      await call("sys.fs.write",{branch,path:"beta",content:"late change"});
      return "edit";
    }),/Stale/);
    const canceled = await speculate(call,{label:"timeout",timeoutMs:100,operations:[shell("slow","sleep 5")]});
    assert(canceled.results[0].timedOut);
    assert.equal((await call("sys.fs.read",{path:"beta"})).content,"operator");
    assert.deepEqual((await call("sys.state.list")).branches,[]);
    assert.equal((await call("sys.proc.memory")).active_jobs,0);
    console.log(JSON.stringify({resumed:true,staleDenied:true,tamperDenied:true,
      timeout:true,branchesRemaining:0,jobsRemaining:0}));
  });
} finally { rmSync(dir,{recursive:true,force:true}); }
