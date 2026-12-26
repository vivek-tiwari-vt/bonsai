// Exercise a private console without passing any host data into the guest.
import assert from "node:assert/strict";
import {spawn,spawnSync} from "node:child_process";
import {once} from "node:events";
import {mkdtempSync,symlinkSync,writeFileSync,truncateSync,rmSync} from "node:fs";
import {resolve} from "node:path";
import {createHash} from "node:crypto";

const exe=process.env.BONSAI_HVF || "build/direct-hvf";
const kernel=process.env.KERNEL || "build/ram-kernel";
const image=process.env.ROOTFS_IMAGE || "build/rootfs.squashfs";
const dir=mkdtempSync("build/hvf-validation-");
try {
  const bad=dir+"/bad", link=dir+"/link";
  writeFileSync(bad,"invalid");
  symlinkSync(resolve(image),link);
  for(const [k,r,why] of [[bad,image,/invalid kernel/],[kernel,bad,/invalid root/],[kernel,link,/symbolic links/i]]) {
    const result=spawnSync(exe,[k,r],{encoding:"utf8",timeout:2000});
    assert.equal(result.status,1);
    assert.match(result.stderr,why);
  }
  const fake=Buffer.alloc(96);
  fake.write("hsqs");
  fake.writeBigUInt64LE(4097n,40);
  writeFileSync(bad,fake);
  const truncated=spawnSync(exe,[kernel,bad],{encoding:"utf8",timeout:2000});
  assert.equal(truncated.status,1);
  assert.match(truncated.stderr,/invalid root/);
  truncateSync(bad,4*1024*1024+1);
  const result=spawnSync(exe,[kernel,bad],{encoding:"utf8",timeout:2000});
  assert.equal(result.status,1);
  assert.match(result.stderr,/invalid image/);
} finally {
  rmSync(dir,{recursive:true});
}

const vm=spawn(exe,[kernel,image],{stdio:["pipe","pipe","inherit"],timeout:30000});
const done=once(vm,"exit");
const reader=vm.stdout[Symbol.asyncIterator]();
async function prompt() {
  let output="";
  while(!output.endsWith("agentos# ")) {
    const chunk=await reader.next();
    assert(!chunk.done,"console closed: "+output.slice(-120));
    output+=chunk.value;
    assert(output.length<65536);
  }
  return output;
}
try {
  // PID 1 must wait for the MCP announcement before offering the shell.
  const boot = await prompt();
  assert.equal(boot.includes("BONSAI_TRUSTED_FIXTURE"), process.env.BONSAI_TRUSTED_FIXTURE==="1");
  assert.match(boot,/AGENTOS_MCP_READY\s+agentos# $/);
  vm.stdin.write("date +%s\n");
  const now=Number.parseInt(await prompt(),10);
  assert(Math.abs(Date.now()/1000-now)<5);
  for(let i=0;i<100;i++){
    const payload=(i+"x".repeat(76)+"\n").repeat(32);
    const expected=createHash("sha256").update(payload).digest("hex");
    vm.stdin.write("sha256sum <<'PAYLOAD'\n"+payload+"PAYLOAD\n");
    const actual=await prompt();
    assert(actual.includes(expected),"checksum mismatch: "+actual.slice(-180));
  }
  vm.stdin.end();
  assert.deepEqual(await done,[0,null]);
  console.log("BONSAI_HVF_CONSOLE_OK");
} finally {
  vm.kill();
}
