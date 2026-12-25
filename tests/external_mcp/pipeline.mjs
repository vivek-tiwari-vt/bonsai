// Each call carries 32 separate one-KiB files. Compare sequential SDK calls
// with the same operations in finite windows on the same connection.
import assert from "node:assert/strict";
import {transferWindow} from "../../tools/transfer.mjs";
import {guest} from "./guest.mjs";

const batches = 256;
const width = 32;
const bytes = width*1024;
const query = "unique_context_result";
const cpus = process.env.VCPUS || "1";
const count = Number(process.env.GUESTS || 1);
assert(["1","2","4"].includes(cpus));
assert([1,2,4].includes(count) && Number(cpus)*count<=4);
const fixture = Array.from({length:batches},(_,i) => {
  const paths = Array.from({length:width},(_,j) => "src/lib/f"+(i*width+j)+".rs");
  const contents = paths.map((path,j) => ("// "+path+"\nfn "+
    (i===batches-1 && j===width-1 ? query : "example")+"() {}\n// ").padEnd(1024,"x"));
  return {paths,contents};
});

async function measure(window) {
  const machines = Array.from({length:count},()=>guest({VCPUS:cpus,
    ...(process.env.ROOTFS_IMAGE ? {ROOTFS_IMAGE:process.env.ROOTFS_IMAGE} : {})}));
  const size = window*count;
  const config = {cpus,guests:count,window};
  try {
    const branches = await Promise.all(machines.map(async ({client,transport,call}) => {
      await client.connect(transport,{timeout:15000});
      const {snapshot} = await call("sys.state.checkpoint",{label:"transfer"});
      const {branches:[branch]} = await call("sys.state.branch",{snapshot,count:1});
      assert.equal((await call("sys.proc.run",{branch,program:"/bin/mkdir",args:["-p","src/lib"]})).exit_code,0);
      return branch;
    }));
    for (const mode of ["write","read"]) {
      let totalMs = 0;
      for (let i=0;i<batches;i+=size) {
        const groups = branches.map((branch,n) =>
          fixture.slice(i+n*window,i+(n+1)*window).map(({paths,contents}) => ({
            branch,paths,...(mode==="write" ? {contents} : {}),
          })));
        const start = performance.now();
        const results = (await Promise.all(machines.map(({call},n)=>transferWindow(call,groups[n])))).flat();
        const elapsedMs = performance.now()-start;
        totalMs += elapsedMs;
        assert.equal(results.length,size);
        for (const [j,outcome] of results.entries()) {
          if (outcome.status==="rejected") throw outcome.reason;
          assert.equal(outcome.value.bytes,bytes);
          if (mode==="write") assert.equal(outcome.value.written,width);
          else assert.deepEqual(outcome.value.contents,fixture[i+j].contents);
        }
        console.log(JSON.stringify({kind:"window-transfer",name:mode+"-"+window,...config,round:i/size+1,
          files:width*size,bytes:bytes*size,elapsedMs,MiBps:bytes*size*1000/(1024**2*elapsedMs)}));
      }
      console.log(JSON.stringify({kind:"window-total",name:mode+"-"+window,...config,
        files:width*batches,bytes:bytes*batches,elapsedMs:totalMs,MiBps:bytes*batches*1000/(1024**2*totalMs)}));
    }
    const [{call}] = machines;
    const [branch] = branches;
    const batch = {branch,paths:["a"],contents:["saved"]};
    await assert.rejects(transferWindow(call,Array(9).fill(batch)),/eight/);
    await assert.rejects(transferWindow(call,[batch,{paths:["x".repeat(65536)]}]),/frame/);
    await assert.rejects(transferWindow(call,[batch,{paths:Array(1)}]),/string/);
    await assert.rejects(transferWindow(call,[batch,{...batch,contents:Array(1)}]),/string/);
    await assert.rejects(transferWindow(call,[batch,{...batch,contents:["\0".repeat(32768)]}]),/frame/);
    const outcomes = await transferWindow(call,[
      {branch,paths:["a"]},batch,{branch,paths:["../a"]},{...batch,paths:["b"]},
    ]);
    assert.deepEqual(outcomes.map(r=>r.status),["rejected","fulfilled","rejected","fulfilled"]);
    assert.deepEqual((await call("sys.fs.transfer",{branch,paths:["a","b"]})).contents,["saved","saved"]);
    await Promise.all(machines.map(({call},n)=>call("sys.state.discard",{branch:branches[n]})));
  } finally {
    await Promise.all(machines.map(({client})=>client.close()));
  }
}

await measure(1);
await measure(8);
