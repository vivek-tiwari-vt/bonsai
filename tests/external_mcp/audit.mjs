// Verify the stream after VM destruction. Only synthetic paths leave this guest.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { createHash } from "node:crypto";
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
      "test ! -w /dev/bonsai-audit; i=0; while [ $i -lt 256 ]; do : <welcome; i=$((i+1)); done; echo check > audit-check; rm audit-check"],
  });
  assert.equal(job.exit_code, 0);
  // Disconnect immediately. The last operation must survive without polling the host file.
  await client.close();
  const digest = stderr.match(/"audit_sha256":"([a-f0-9]{64})"/)?.[1];
  const data = readFileSync(path, "utf8");
  assert.equal(statSync(path).mode & 0o777, 0o600);
  assert.equal(createHash("sha256").update(data).digest("hex"), digest);
  await assert.rejects(auditStream(dir + "/socket", path, () => {}), {code:"EEXIST"});
  assert.equal(readFileSync(path, "utf8"), data);
  assert.notEqual(createHash("sha256").update(data.slice(1)).digest("hex"), digest);
  const records = data.trim().split("\n").map(line => JSON.parse(line));
  const seal = JSON.parse(readFileSync(path+".receipt","utf8"));
  assert.equal(statSync(path+".receipt").mode & 0o777, 0o600);
  assert.equal(seal.audit_sha256,digest);
  assert.equal(seal.bytes,Buffer.byteLength(data));
  assert.equal(seal.records,records.length);
  assert.equal(seal.events,records.filter(r => r.op).length);
  assert.equal(seal.guest_dropped_events,0);
  assert.equal(records.at(-1).audit_end,seal.events);
  assert.equal(records.filter(r => r.op === "open" && r.target.endsWith("welcome")).length,256);
  assert.equal(records[0].guest_dropped_events, 0);
  assert(records.some(r => r.op === "unlink" && r.target.endsWith("audit-check")));
  console.log(JSON.stringify({persisted:records.length, verified:true}));
} finally {
  await client.close();
  rmSync(dir, {recursive:true, force:true});
}
