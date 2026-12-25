// Host-only helpers. One trusted operator owns the VM for each workflow.
import {createHash, randomUUID} from "node:crypto";
import {constants, closeSync, fstatSync, fsyncSync, linkSync, lstatSync, openSync, readFileSync,
  unlinkSync, writeFileSync} from "node:fs";
import {dirname,join} from "node:path";
import {setTimeout as delay} from "node:timers/promises";

const digest = data => createHash("sha256").update(data).digest("hex");
const hash = value => typeof value === "string" && /^[0-9a-f]{64}$/.test(value);
const name = value => typeof value === "string" && /^[a-zA-Z0-9_-]{1,64}$/.test(value);
const text = value => typeof value === "string" && value.length > 0 &&
  value.length <= 2048 && value.isWellFormed() && !value.includes("\0");

function plan(steps, maximum, timeoutMs) {
  if (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 30000 ||
      !Array.isArray(steps) || !steps.length || steps.length > maximum ||
      steps.some(step => !name(step?.id) || typeof step.program !== "string" ||
        !/^\/(usr\/)?bin\/[a-zA-Z0-9_][a-zA-Z0-9_.+-]*$/.test(step.program) ||
        !Array.isArray(step.args ?? []) || !(step.args ?? []).every(a => typeof a === "string" &&
          a.isWellFormed() && !a.includes("\0")) || Object.hasOwn(step, "egress")) ||
      new Set(steps.map(s => s.id)).size !== steps.length) throw Error("Invalid workflow plan");
  return steps.map(({id,program,args}) => ({id,program,args:args ?? []}));
}

// Stop every job before the bus needs the exclusive lease to retire branches.
async function execute(call, branch, {program,args}, timeoutMs) {
  const start = performance.now();
  let job = await call("sys.proc.spawn", {program,args,branch,idle_ms:60000});
  const ref = {id:job.id};
  try {
    while (job.running && performance.now() - start < timeoutMs) {
      await delay(2);
      job = await call("sys.proc.inspect",ref);
    }
    const timedOut = performance.now() - start >= timeoutMs;
    return {exit:job.exit_code,timedOut,passed:!timedOut && job.exit_code === 0,stdout:job.stdout};
  } finally {
    if (job.running) {
      // An exit between the last poll and stop is harmless.
      try { await call("sys.proc.stop",ref); }
      catch (error) { if ((await call("sys.proc.inspect",ref)).running) throw error; }
    }
  }
}

async function disposable(call, snapshot, count, run) {
  const {branches} = await call("sys.state.branch",{snapshot,count});
  const pending = new Set(branches);
  try {
    return await run(branches,pending);
  } finally {
    const cleanup = await Promise.allSettled([...pending].map(branch => call("sys.state.discard",{branch})));
    const failed = cleanup.find(r => r.status === "rejected");
    if (failed) throw failed.reason;
  }
}

// A short test can exit before its cgroup appears in inspect. A unique open in
// the job's private tmpfs identifies that group even after the job is gone.
async function observe(call, marker) {
  const {events,guest_dropped_events} = await call("sys.flight.logs",{limit:100});
  const start = events.findIndex(e => e.op === "open" && e.target === marker);
  if (guest_dropped_events !== 0 || start < 0) return null;
  const files = new Set();
  for (const e of events.slice(start+1)) {
    if (e.cgroup !== events[start].cgroup || e.op !== "open" || (e.flags & 3) === 1) continue;
    if (Buffer.byteLength(e.target) >= 127) return null;
    const path = e.target.replace(/^\/workspace\//,"").replace(/^(\.\/)+/,"");
    if (path.startsWith("/")) continue;
    if (!path || path.split("/").includes("..")) return null;
    files.add(path);
  }
  return files.size ? [...files] : null;
}

/** Prioritize observed consumers of changed files. Always execute the entire suite. */
export async function runTests(call,{snapshot,runtime,tests,history,diff,timeoutMs=30000}) {
  if (!name(snapshot) || !hash(runtime)) throw Error("Expected a snapshot and runtime digest");
  const suite = plan(tests,32,timeoutMs);
  const key = digest(JSON.stringify([runtime,suite]));
  let priority = [];
  if (history?.key === key && Array.isArray(history.results) && history.results.length === suite.length &&
      diff?.truncated === false && Array.isArray(diff.changes) && diff.changes.length &&
      history.results.every(row => Array.isArray(row?.files) && row.files.every(text))) {
    const paths = diff.changes.map(c => c.path);
    const owners = new Map(history.results.map(r => [r.id,r.files]));
    if (suite.every(t => owners.has(t.id)) && paths.every(p => [...owners.values()].some(files => files.includes(p)))) {
      priority = suite.filter(t => owners.get(t.id).some(p => paths.includes(p))).map(t => t.id);
    }
  }
  suite.sort((a,b) => Number(priority.includes(b.id))-Number(priority.includes(a.id)));
  return disposable(call,snapshot,suite.length,async branches => {
    const results = [];
    for (const [index,test] of suite.entries()) {
      const marker = "/tmp/test-" + randomUUID();
      const {exit,passed,timedOut} = await execute(call,branches[index],{
        program:"/bin/sh",args:["-ec",': > "$1"; shift; exec "$@"',"test",marker,test.program,...test.args],
      },timeoutMs);
      const files = timedOut ? null : await observe(call,marker);
      results.push({id:test.id,exit,passed,timedOut,files});
    }
    return {key,priority,results,passed:results.every(r => r.passed)};
  });
}

// Keep workspace data inside the guest. Reject a failed tar even if the hash succeeded.
async function fingerprint(call,branch) {
  const result = await execute(call,branch,{program:"/bin/sh",
    args:["-ec","set -o pipefail; /bin/tar -cf - . | /bin/sha256sum"]},30000);
  const value = result.stdout.split(" ")[0];
  if (!result.passed || !hash(value)) throw Error("Cannot fingerprint workspace");
  return value;
}

/** Run likely next steps concurrently. Only a trusted callback can pick a winner. */
export async function speculate(call,{label,operations,timeoutMs=30000},choose=()=>null) {
  const steps = plan(operations,8,timeoutMs);
  if (!name(label) || typeof choose !== "function") throw Error("Invalid speculative request");
  const {snapshot} = await call("sys.state.checkpoint",{label});
  const {active} = await call("sys.state.list");
  const original = await fingerprint(call);
  return disposable(call,snapshot,steps.length,async (branches,pending) => {
    const settled = await Promise.allSettled(steps.map((s,i) => execute(call,branches[i],s,timeoutMs)));
    const failed = settled.find(r => r.status === "rejected");
    if (failed) throw failed.reason;
    const results = [];
    for (const [index,{value}] of settled.entries()) {
      const {passed,timedOut,exit} = value;
      const branch = branches[index];
      const info = {id:steps[index].id,branch,passed,timedOut,exit};
      if (passed) {
        Object.assign(info,await call("sys.state.diff",{branch,summary:true}));
        info.digest = await fingerprint(call,branch);
      }
      results.push(info);
    }
    const winner = await choose(structuredClone(results));
    if (winner == null) return {snapshot,results,winner:null};
    const selected = results.find(r => r.id === winner);
    if (!selected?.passed || selected.truncated) throw Error("Ineligible speculative result");
    if ((await call("sys.state.list")).active !== active || original !== await fingerprint(call) ||
        selected.digest !== await fingerprint(call,selected.branch)) throw Error("Stale speculative result");
    // On transport failure publication may already have succeeded. Do not retry.
    pending.delete(selected.branch);
    await call("sys.state.commit",{branch:selected.branch});
    return {snapshot,results,winner};
  });
}

/** Pin a sealed persistent view and publish a private handoff without replacing an earlier record. */
export async function saveTask(call,path,{runtime,goal,decisions=[],next,tests=[]}) {
  if (!hash(runtime) || !text(goal) || !text(next) || !Array.isArray(decisions) ||
      decisions.length > 32 || !decisions.every(text) || !Array.isArray(tests) || tests.length > 32 ||
      tests.some(t => !name(t?.id) || typeof t.passed !== "boolean")) throw Error("Invalid task");
  const state = await call("sys.state.list");
  if (!state.persistent) throw Error("Persistent workspace required");
  const snapshot = "task-" + randomUUID();
  const data = JSON.stringify({version:1,snapshot,view:state.active,runtime,goal,decisions,next,
    tests:tests.map(({id,passed}) => ({id,passed}))});
  if (Buffer.byteLength(data) > 65536) throw Error("Task too large");
  if (lstatSync(path,{throwIfNoEntry:false})) throw Object.assign(Error("Task exists"),{code:"EEXIST"});
  const staging = join(dirname(path),"."+snapshot);
  const fd = openSync(staging,"wx",0o600);
  try {
    // Publish only a complete file after both the record and guest edits are flushed.
    try {
      writeFileSync(fd,data);
      fsyncSync(fd);
    } finally { closeSync(fd); }
    await call("sys.state.checkpoint",{label:snapshot});
    await call("sys.state.sync");
    linkSync(staging,path);
  } finally { unlinkSync(staging); }
  return {snapshot,digest:digest(data)};
}

/** Restore task context without mutating the current workspace or executing stored text. */
export async function resumeTask(call,path,{runtime,digest:expected}) {
  const fd = openSync(path,constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  let data;
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile() || stat.size > 65536 || stat.nlink !== 1 || (stat.mode & 0o077) ||
        stat.uid !== process.getuid()) throw Error("Expected private task file");
    data = readFileSync(fd);
  } finally { closeSync(fd); }
  if (!hash(expected) || digest(data) !== expected) throw Error("Task digest mismatch");
  const task = JSON.parse(data);
  const state = await call("sys.state.list");
  if (task.version !== 1 || !hash(runtime) || task.runtime !== runtime || !state.persistent ||
      !name(task.snapshot) || !name(task.view) || state.snapshots[task.snapshot] !== task.view)
    throw Error("Task runtime or checkpoint mismatch");
  return task;
}
