import assert from "node:assert/strict";
import {guest} from "./guest.mjs";
import {select} from "../../tools/select.mjs";

const {client, transport, call} = guest();
const plan = {
  label:"preselect",
  allowed:["solution.sh"],
  tests:[
    {program:"/bin/sh", args:["solution.sh","3","14"], stdout:"42\n"},
    {program:"/bin/sh", args:["solution.sh","0","9"], stdout:"0\n"},
  ],
};
const read = async path => (await call("sys.fs.read", {path})).content;
try {
  await client.connect(transport, {timeout:15000});
  await call("sys.fs.write", {path:"solution.sh",content:"original"});
  await call("sys.fs.write", {path:"test.sh",content:"trusted"});
  const winner = 'test "$(cat test.sh)" = trusted || exit 2; echo polluted > test.sh; echo "$(($1 * $2))"';
  const start = performance.now();
  const selection = await select(call, plan, [
    {"test.sh":"changed"},
    {"solution.sh":"exit 0"},
    {"solution.sh":"echo 42"},
    {"solution.sh":winner},
    {"solution.sh":'echo "$(($2 * $1))"'},
  ]);
  const elapsedMs = performance.now() - start;
  assert.equal(selection.winner, 3);
  assert.deepEqual(selection.results.map(r => r.checks.length), [0,1,2,2,2]);
  assert.equal(selection.results[0].accepted, false);
  assert.equal(selection.results[4].checks[1].passed, true);
  assert.equal(await read("solution.sh"), winner);
  assert.equal(await read("test.sh"), "trusted");
  assert.deepEqual((await call("sys.state.list")).branches, []);
  await call("sys.state.rollback", {snapshot:selection.snapshot});
  const rejected = await select(call, {...plan,label:"timeout", timeoutMs:150}, [
    {"solution.sh":"sleep 5"}, {"solution.sh":"exit 3"},
  ]);
  assert.equal(rejected.winner, null);
  assert.equal(rejected.results[0].checks[0].timedOut, true);
  assert.equal(await read("solution.sh"), "original");
  assert.deepEqual((await call("sys.state.list")).branches, []);
  const fix = {...plan, label:"fix", requireRegression:true};
  await call("sys.fs.write", {path:"solution.sh", content:"echo 42"});
  const corrected = await select(call, fix, [{"solution.sh":winner}]);
  assert.equal(corrected.winner, 0);
  assert.deepEqual(corrected.baseline.map(row => row.map(r => r.passed)), [[true],[false,false]]);
  const skipped = await select(call, {...fix,label:"unneeded"}, [{"solution.sh":"exit 1"}]);
  assert.equal(skipped.reason, "already-passing");
  assert.equal(skipped.winner, null);
  assert.deepEqual(skipped.results[0].checks, []);
  assert.equal(await read("solution.sh"), winner);
  assert.equal(await read("test.sh"), "trusted");
  const slow = await select(call, {...fix,label:"slow",timeoutMs:150,
    tests:[{program:"/bin/sh",args:["-c","sleep 5"],stdout:""}]}, [{"solution.sh":"exit 0"}]);
  assert.equal(slow.reason, "baseline-timeout");
  // Inject a changed exit status into the second result without relying on timing.
  let completed = 0;
  const unstable = await select(async (name,args) => {
    const row = await call(name,args);
    if (name.startsWith("sys.proc.") && !row.running && ++completed === 2)
      return {...row, exit_code:2};
    return row;
  }, {...fix,label:"unstable",tests:[{program:"/bin/false",stdout:""}]}, [{"solution.sh":"exit 0"}]);
  assert.equal(unstable.reason, "unstable-baseline");
  assert.equal(unstable.winner, null);
  assert.equal(await read("solution.sh"), winner);
  assert.deepEqual((await call("sys.state.list")).branches, []);
  console.log(JSON.stringify({winner:selection.winner, elapsedMs, isolatedChecks:true,
    testEditsRejected:true, rollback:true, timeout:true, noWinner:true,
    regressionReproduced:true, redundantEditSkipped:true, baselineTimeout:true}));
} finally {
  await client.close();
}
