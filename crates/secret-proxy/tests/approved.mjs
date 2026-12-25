// Build the broker and loopback example first. No external upstream is contacted.
import assert from "node:assert/strict";
import {spawn,spawnSync} from "node:child_process";
import {randomBytes} from "node:crypto";
import {once} from "node:events";
import {existsSync,mkdtempSync,rmSync} from "node:fs";
import {connect} from "node:net";
import {createInterface} from "node:readline";
import {setTimeout as delay} from "node:timers/promises";

const bin = (process.env.CARGO_TARGET_DIR || "build/host-target")+"/debug";
const request = {handle:"agentos_secret_ref://test",url:"https://api.example.test/v1/me"};
const proposal = spawnSync(bin+"/secret-proxy",["--preview"],
  {input:JSON.stringify(request)+"\n",encoding:"utf8",timeout:5000});
assert.equal(proposal.status,0,proposal.stderr);
const approval = JSON.parse(proposal.stdout);
assert.equal(approval.approved,false);
approval.approved = true;

async function run(limit,success) {
  const token = randomBytes(16).toString("hex");
  const dir = mkdtempSync("/tmp/bonsai-grant-");
  const path = dir+"/proxy";
  const child = spawn(bin+"/examples/loopback",["--approve",path],{timeout:10000});
  const closed = once(child,"close");
  let audit = "", socket;
  child.stderr.on("data",chunk=>audit+=chunk);
  try {
    approval.grant.max_response_bytes=limit;
    child.stdin.end(JSON.stringify(approval)+"\n"+JSON.stringify(token)+"\n");
    for(let i=0;i<200 && !existsSync(path);i++) await delay(10);
    assert(existsSync(path));
    socket = connect(path);
    const lines = createInterface({input:socket})[Symbol.asyncIterator]();
    await once(socket,"connect");
    const send = async body => {
      socket.write(JSON.stringify(body)+"\n");
      const {value} = await lines.next();
      assert(!value.includes(token));
      return JSON.parse(value);
    };
    assert.equal((await send({...request,url:request.url+"?extra=1"})).ok,false);
    assert.equal((await send(request)).ok,success);
    for(let i=0;i<128;i++) assert.equal((await send(request)).ok,false);
  } finally {
    socket?.destroy();
    child.kill();
    await closed;
    rmSync(dir,{recursive:true,force:true});
  }
  assert(!audit.includes(token) && !audit.includes(request.url));
  assert.equal(audit.match(/"denied"/g)?.length,129);
  assert.equal(audit.match(/"allowed"/g)?.length ?? 0,Number(success));
}
await run(1024,true);
await run(1,false);
console.log("BONSAI_GRANT_OK");
