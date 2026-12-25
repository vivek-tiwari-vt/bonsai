// Socket fixtures exercise interruption and malformed input without modifying a VM.
import assert from "node:assert/strict";
import {once} from "node:events";
import {existsSync,mkdtempSync,readFileSync,rmSync} from "node:fs";
import {connect} from "node:net";
import {test} from "node:test";
import {auditStream} from "../../tools/audit.mjs";

const header = '{"guest_dropped_events":0}\n';
const event = '{"op":"open","target":"€","cgroup":42}\n';
const end = '{"audit_end":1,"guest_dropped_events":0}\n';
for (const [label,body,success=false] of [
  ["drained", event+end, true],
  ["truncated", event+'{"op":'],
  ["missing seal", event],
  ["missing event", end],
  ["duplicate seal", event+end+end],
  ["invalid UTF-8", Buffer.from([255,10])],
  ["overlong", "x".repeat(4097)],
  ["counter rollback", '{"guest_dropped_events":2}\n'+event+end],
  ["reported loss", event+'{"audit_end":1,"guest_dropped_events":5}\n'],
  ["timeout", null],
]) {
  test(label,{timeout:4000},async () => {
    const dir = mkdtempSync("/tmp/bonsai-audit-");
    const log = dir+"/events", socket = dir+"/sock";
    const prior = process.exitCode;
    const done = Promise.withResolvers();
    let client;
    try {
      process.exitCode = 0;
      const drain = await auditStream(socket,log,done.resolve);
      client = connect(socket);
      await once(client,"connect");
      // Wait for the server to accept our socket before requesting shutdown.
      client.write(header);
      while (!readFileSync(log).length) await new Promise(resolve => setTimeout(resolve,5));
      const request = once(client,"data");
      drain();
      assert.equal((await request)[0].toString(),"F");
      if (body !== null) client.end(body);
      await done.promise;
      assert.equal(process.exitCode,success ? 0 : 1);
      assert.equal(existsSync(log+".receipt"), success || label==="reported loss");
      if (label==="reported loss") {
        assert.equal(JSON.parse(readFileSync(log+".receipt")).guest_dropped_events,5);
      }
      if (label==="truncated" || success) assert.equal(readFileSync(log,"utf8"),header+event+(success?end:""));
    } finally {
      process.exitCode = prior;
      client?.destroy();
      rmSync(dir,{recursive:true,force:true});
    }
  });
}
