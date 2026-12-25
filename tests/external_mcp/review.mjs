import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, symlinkSync, rmSync, readFileSync } from "node:fs";

const dir = mkdtempSync("build/review-");
const path = dir + "/input";
const run = (file, program) => spawnSync(process.execPath,
  ["tools/check.mjs", ...[file].flat(), "--", "/bin/sh", "-ec", program],
  {encoding:"utf8", timeout:45000});
try {
  writeFileSync(path, "original");
  const success = run(path, 'cat ' + path);
  assert.equal(success.status, 0, success.stderr);
  const unchanged = JSON.parse(success.stdout);
  assert.equal(unchanged.stdoutTail, "original");
  assert.equal(unchanged.changedFiles, 0);
  const large = [1,2,3].map(i => dir + "/large" + i);
  for (const file of large) writeFileSync(file, "x".repeat(24000));
  const batched = run(large, 'cat ' + large.join(" ") + ' | wc -c');
  assert.equal(batched.status, 0, batched.stderr);
  assert.equal(JSON.parse(batched.stdout).stdoutTail.trim(),"72000");
  const result = run(path, 'echo changed > ' + path + '; cat ' + path + '; exit 17');
  assert.equal(result.status, 17, result.stderr);
  const report = JSON.parse(result.stdout);
  assert.equal(report.status, 17);
  assert.equal(report.changedFiles, 1);
  assert.equal(report.changes[0].path, path);
  assert.equal(report.stdoutTail, "changed\n");
  assert.equal(readFileSync(path,"utf8"), "original");
  const command = 'echo private-output; echo private-error >&2; echo private-file > output; dd if=/dev/zero of=artifact bs=1M count=2';
  const compact = run(["--handoff",path],command);
  assert.equal(compact.status,0,compact.stderr);
  assert.doesNotMatch(compact.stdout,/private-|original|stdoutTail|stderrTail|preview/);
  const receipt = JSON.parse(compact.stdout);
  assert.match(receipt.digest,/^[0-9a-f]{64}$/);
  assert.equal(receipt.truncated,false);
  assert.equal(receipt.changes.find(item=>item.path==="artifact").after_bytes,2097152);
  const args = ["--handoff","--expect",receipt.digest,path];
  const repeated = run(args,command);
  assert.equal(repeated.status,0,repeated.stderr);
  assert.equal(JSON.parse(repeated.stdout).digest,receipt.digest);
  assert.match(run(args,"true").stderr,/Stale handoff/);
  writeFileSync(path,"modified");
  assert.match(run(args,command).stderr,/Stale handoff/);
  symlinkSync("input", dir + "/link");
  const invalid = run(dir + "/link","true");
  assert.match(invalid.stderr,/symlinks/);
  console.log(JSON.stringify({review:"ok",exitStatus:17,isolated:true,symlinkRejected:true,
    handoff:true,staleRejected:true,artifactBytes:2097152}));
} finally {
  rmSync(dir,{recursive:true,force:true});
}
