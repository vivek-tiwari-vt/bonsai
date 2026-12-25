// Protocol fixture only. Never emit its artificial timings as benchmark results.
import {test} from "node:test";
import assert from "node:assert/strict";
import {mkdtempSync, rmSync, statSync, writeFileSync} from "node:fs";
import {benchmark} from "./benchmark.mjs";
import {requireMitigations,checkGuest} from "./host.mjs";

test("reject missing or vulnerable host CPU reports before launch",()=>{
  const ok={retbleed:"Not affected",spectre_v1:"Mitigation: usercopy barriers",
    spectre_v2:"Mitigation: Enhanced IBRS",spec_store_bypass:"Mitigation: prctl"};
  requireMitigations("x64",ok,true);
  const evidence=Object.entries(ok).map(([name,value])=>"GUEST_CPU "+name+" "+value+"\r\n").join("");
  checkGuest(evidence);
  assert.throws(()=>checkGuest(evidence.replace("Not affected","Vulnerable")),/guest CPU/);
  assert.throws(()=>checkGuest(""),/Missing CPU/);
  const {retbleed,...arm}=ok;
  requireMitigations("arm64",arm);
  assert.throws(()=>requireMitigations("x64",arm),/retbleed/);
  for (const value of ["Vulnerable","Mitigation: IBPB; SMT vulnerable","Unknown",""]) {
    assert.throws(()=>requireMitigations("x64",{...ok,retbleed:value}),/retbleed/);
  }
  assert.throws(()=>requireMitigations("x64",{...ok,extra:"Vulnerable"}),/extra/);
  assert.throws(()=>requireMitigations("x64",{...ok,spectre_v2:"Mitigation: SMT host state unknown"},true),/spectre_v2/);
});

test("cold and restore samples require console evidence", async () => {
  const dir = mkdtempSync("/tmp/bonsai-fixture-");
  const firecracker = dir + "/vmm.mjs", freezer = dir + "/controller.mjs";
  const script = (path, code) => writeFileSync(path, "#!/usr/bin/env node\n" + code, {mode:0o700});
  try {
    script(firecracker, `
      import {createServer} from "node:net";
      let state, announced = false;
      createServer(socket => socket.on("data", data => {
        state = data.toString();
        if (state === "start" || state === "start-ram") {
          if (state === "start-ram" || process.argv[3].endsWith("cold2.sock")) process.stdout.write("AGENTOS_INIT_US=42\\nAGENTOS_MCP_READY\\nagent");
          setImmediate(() => process.stdout.write("agentos# "));
        }
        if (!announced) process.exit(4);
      })).listen(process.argv[3], () => setTimeout(() => {
        announced = true;
        process.stderr.write("API server started.");
      }, 30));
      process.stdin.on("data", data => {
        const command = data.toString();
        process.stdout.write(command);
        if (state === "restore" && command.includes("ACTIVE")) process.stdout.write("FC_ACTIVE\\nagentos# ");
        if (command.includes("claim=retained") && state.startsWith("start")) process.stdout.write("FC_SEEDED\\nagentos# ");
        if (command.includes("/proc/self/mountinfo")) {
          const valid = ["start-ram","restore"].includes(state) && !process.argv[3].endsWith("cold1.sock") &&
            ["1:0 / / ro", "squashfs", "id -u", "pids.max"].every(key => command.includes(key));
          process.stdout.write(valid ? "FC_RAM_OK\\nagentos# " : "FC_RAM_FAIL\\nagentos# ");
        }
        if (command.includes("claim") && state === "restore" && process.argv[3].endsWith("restore1.sock")) {
          process.stdout.write("FC_RESTORED\\n");
        }
        if (process.argv[3].endsWith("restore2.sock")) process.exit(1);
      });
    `);
    script(freezer, `
      import {connect} from "node:net";
      import {writeFileSync, truncateSync, statSync} from "node:fs";
      const [socket, op, a, b] = process.argv.slice(2);
      if (op.startsWith("start") && a.endsWith("/kernel") && (statSync(a).mode & 0o777) !== 0o400) process.exit(3);
      if (op === "full") {
        writeFileSync(a,"state");
        writeFileSync(b,"");
        truncateSync(b,128*1024*1024);
      } else {
        if (op.startsWith("start") && (statSync(b).mode & 0o222)) process.exit(2);
        connect(socket).end(op);
      }
    `);
    const rows = [];
    const config = {boots:2, restores:2, image:firecracker, kernel:freezer, freezer, firecracker};
    await benchmark(config, row => {
      rows.push(row);
      if (row.kind === "firecracker-cold" && row.round === 2) assert(!row.error, row.diagnostic || row.error);
    });
    assert.equal(rows.length,4);
    assert.equal(rows[0].ok,false);
    assert.match(rows[0].error,/MCP readiness/);
    assert(rows[1].commandMs >= rows[1].shellMs && rows[1].shellMs >= rows[1].mcpMs);
    assert(rows[1].mcpMs >= rows[1].initMarkerMs && rows[1].initMarkerMs >= rows[1].apiMs);
    assert(rows[1].startAckMs >= rows[1].apiMs && rows[1].commandMs >= rows[1].startAckMs);
    assert.equal(rows[1].ok,rows[1].shellMs < 100);
    assert.equal(rows[1].memoryBytes,128*1024*1024);
    assert.equal(rows[2].ok,true);
    assert(rows[2].commandMs >= rows[2].promptMs && rows[2].promptMs >= rows[2].loadedMs);
    assert.equal(rows[3].ok,false);
    assert.equal(rows[1].stagedMs, undefined);
    const fresh = [];
    const original = [statSync(firecracker).mode,statSync(freezer).mode];
    await benchmark({...config, fresh:true, restores:1}, row => fresh.push(row));
    // A hard link would have changed the source modes during staging.
    assert.deepEqual([statSync(firecracker).mode,statSync(freezer).mode],original);
    assert.match(fresh[0].error,/MCP readiness/);
    assert.equal(fresh[1].freshInstall,true);
    assert(fresh[1].apiMs >= fresh[1].stagedMs && fresh[1].stagedMs >= fresh[1].diskMs);
    assert(fresh[1].commandMs >= fresh[1].shellMs);
    assert.equal(fresh[2].ok,true);
    assert.equal(fresh[2].freshInstall,undefined);
    assert(fresh.every(row=>row.ramRoot===undefined));
    const ram = [];
    await benchmark({...config, fresh:true, ramRoot:true, restores:1}, row => ram.push(row));
    assert.equal(ram.length,3);
    assert(ram.every(row=>row.ramRoot===true));
    assert.match(ram[0].error,/RAM root or isolation/);
    assert.equal(ram[0].ok,false);
    assert(ram[1].ramRootVerified && ram[1].freshInstall && ram[1].memoryBytes===128*1024*1024);
    assert.equal(ram[1].ok,ram[1].shellMs < 100);
    assert(ram[2].ramRootVerified && ram[2].ok);
    await assert.rejects(benchmark({...config,boots:0}, () => {}), /attempts/);
  } finally {
    rmSync(dir,{recursive:true,force:true});
  }
});
