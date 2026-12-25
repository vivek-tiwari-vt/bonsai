// Verify the stream after VM destruction. Only synthetic paths leave this guest.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { createHash } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
import { guest } from "./guest.mjs";
import { auditStream } from "../../tools/audit.mjs";

const dir = mkdtempSync("/tmp/bonsai-test-");
const path = dir + "/events";
const {client, transport, call} = guest({ AUDIT_LOG:path });
let stderr = "";
try {
  await client.connect(transport, {timeout:15000});
  transport.stderr.on("data", data => { stderr += data; });
  const job = await call("sys.proc.run", {
    program:"/bin/sh", args:["-ec",
      "test ! -w /dev/bonsai-audit; echo check > audit-check; rm audit-check"],
  });
  assert.equal(job.exit_code, 0);
  for (let i = 0; i < 100; i++) {
    if (readFileSync(path, "utf8").includes('"op":"unlink"')) break;
    await delay(20);
  }
  await client.close();
  const digest = stderr.match(/"audit_sha256":"([a-f0-9]{64})"/)?.[1];
  const data = readFileSync(path, "utf8");
  assert.equal(statSync(path).mode & 0o777, 0o600);
  assert.equal(createHash("sha256").update(data).digest("hex"), digest);
  await assert.rejects(auditStream(dir + "/socket", path, () => {}), {code:"EEXIST"});
  assert.equal(readFileSync(path, "utf8"), data);
  assert.notEqual(createHash("sha256").update(data.slice(1)).digest("hex"), digest);
  const records = data.trim().split("\n").map(line => JSON.parse(line));
  assert.equal(records[0].guest_dropped_events, 0);
  assert(records.some(r => r.op === "unlink" && r.target.endsWith("audit-check")));
  console.log(JSON.stringify({persisted:records.length, verified:true}));
} finally {
  await client.close();
  rmSync(dir, {recursive:true, force:true});
}
