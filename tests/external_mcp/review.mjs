import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, symlinkSync, rmSync, readFileSync } from "node:fs";

const dir = mkdtempSync("build/review-");
const path = dir + "/input";
const run = (file, program) => spawnSync(process.execPath,
  ["tools/check.mjs", file, "--", "/bin/sh", "-ec", program],
  {encoding:"utf8", timeout:45000});
try {
  writeFileSync(path, "original");
  const success = run(path, 'cat ' + path);
  assert.equal(success.status, 0, success.stderr);
  const unchanged = JSON.parse(success.stdout);
  assert.equal(unchanged.stdoutTail, "original");
  assert.equal(unchanged.changedFiles, 0);
  const result = run(path, 'echo changed > ' + path + '; cat ' + path + '; exit 17');
  assert.equal(result.status, 17, result.stderr);
  const report = JSON.parse(result.stdout);
  assert.equal(report.status, 17);
  assert.equal(report.changedFiles, 1);
  assert.equal(report.changes[0].path, path);
  assert.equal(report.stdoutTail, "changed\n");
  assert.equal(readFileSync(path,"utf8"), "original");
  symlinkSync("input", dir + "/link");
  const invalid = run(dir + "/link","true");
  assert.match(invalid.stderr,/symlinks/);
  console.log(JSON.stringify({review:"ok",exitStatus:17,isolated:true,symlinkRejected:true}));
} finally {
  rmSync(dir,{recursive:true,force:true});
}
