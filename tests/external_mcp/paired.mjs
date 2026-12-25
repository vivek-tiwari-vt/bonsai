// Compare two *base* images with the same client, kernel, VMM and host.
// Alternate the order so a consistently slower first run affects both builds.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync} from "node:fs";
import {guest} from "./guest.mjs";

const images=process.argv.slice(2);
assert.equal(images.length,2,"Usage: node tests/external_mcp/paired.mjs BEFORE AFTER");
const hashes=images.map(path=>createHash("sha256").update(readFileSync(path)).digest("hex"));
assert.notEqual(...hashes);
const order=[0,1,1,0];
for (const [trial,id] of order.entries()) {
  const {client,transport,call}=guest({ROOTFS_IMAGE:images[id],VCPUS:"1",GUEST_RAM:"128M"});
  const samples=[];
  async function measure(name,round,method,args) {
    const start=performance.now();
    const result=await call(method,args);
    samples.push({name,round,elapsedMs:performance.now()-start});
    return result;
  }
  try {
    await client.connect(transport,{timeout:15000});
    const uid=await call("sys.proc.run",{program:"/bin/sh",args:["-c","id -u"]});
    assert.equal(uid.exit_code,0);
    assert.equal(uid.stdout.trim(),"1000");
    for (let round=1;round<=256;round++) {
      const result=await measure("true",round,"sys.proc.run",{program:"/bin/true"});
      assert.equal(result.exit_code,0,result.stderr);
      assert.equal(result.stdout,"");
    }
    const {snapshot}=await call("sys.state.checkpoint",{label:"paired"});
    const {branches:[branch]}=await call("sys.state.branch",{snapshot,count:1});
    const setup=await call("sys.proc.run",{branch,program:"/bin/sh",args:["-ec","mkdir -p src/lib"]});
    assert.equal(setup.exit_code,0,setup.stderr);
    for (let round=1;round<=256;round++) {
      const paths=Array.from({length:32},(_,i)=>"src/lib/f"+((round-1)*32+i)+".rs");
      const contents=paths.map(path=>("// "+path+"\nfn example() {}\n// ").padEnd(1024,"x"));
      const args={branch,paths,reusable:true};
      const saved=await measure("write",round,"sys.fs.transfer",{...args,contents});
      assert.equal(saved.written,32);
      assert.equal(saved.bytes,32768);
      const read=await measure("read",round,"sys.fs.transfer",args);
      assert.equal(read.bytes,32768);
      assert.deepEqual(read.contents,contents);
    }
    await call("sys.state.discard",{branch});
  } finally {
    await client.close();
  }
  console.log(JSON.stringify({kind:"paired",trial:trial+1,image:hashes[id],
    direct:process.env.DIRECT_SDK==="1",samples}));
}
