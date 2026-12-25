// End-to-end SDK timings include guest isolation and VirtIO serialization.
import assert from "node:assert/strict";
import { guest } from "./guest.mjs";

const {client, transport, call:invoke} = guest();
const reusable = process.env.REUSE_TRANSFER === "1";
const call = (name,args) => invoke(name, reusable && name === "sys.fs.transfer" ? {...args,reusable} : args);
const batches = Number(process.env.CONTEXT_BATCHES || 32);
assert(Number.isInteger(batches) && batches >= 1 && batches <= 256);
const width = 32;
const files = batches * width;
const query = "unique_context_result";
function record(name, start, round, bytes) {
  const elapsed = performance.now() - start;
  console.log(JSON.stringify({kind:"context",name,round,files,reusable,elapsedMs:elapsed,bytes,
    ...(bytes && {MiBps:bytes * 1000 / (1024 ** 2 * elapsed)})}));
}
try {
  await client.connect(transport,{timeout:15000});
  const {snapshot} = await call("sys.state.checkpoint",{label:"context"});
  const {branches:[branch]} = await call("sys.state.branch",{snapshot,count:1});
  const run = async program => {
    const job = await call("sys.proc.run",{branch,program:"/bin/sh",args:["-ec",program]});
    assert.equal(job.exit_code,0,job.stderr);
  };
  await run("mkdir -p src/lib; ln -s / src/outside; echo unique_context_result >src/.hidden; mkfifo src/pipe");
  await run("printf 'abc€' >large; for n in $(seq 1 16); do cat large >copy; cat copy >>large; done; rm copy");
  const page = offset => call("sys.fs.read",{branch,path:"large",offset});
  const firstPage=await page(0);
  assert.equal(firstPage.file_bytes,6*65536);
  assert.equal(firstPage.next_offset,32768);
  assert.equal((await call("sys.fs.read",{branch,path:"large",chunk_bytes:4})).next_offset,3);
  let reconstructed=firstPage.content, cursor=firstPage.next_offset;
  while (cursor !== null) {
    const next=await page(cursor);
    reconstructed+=next.content;
    cursor=next.next_offset;
  }
  assert.equal(reconstructed,"abc€".repeat(65536));
  for (const offset of [4,firstPage.file_bytes+1]) {
    const result=await client.callTool({name:"sys.fs.read",arguments:{branch,path:"large",offset}});
    assert(result.isError);
  }
  await run("rm large");
  const search = options => call("sys.fs.context",{branch,directory:"src",...options});
  for (let round=1;round<=batches;round++) {
    const paths=Array.from({length:width},(_,i)=>"src/lib/f"+((round-1)*width+i)+".rs");
    const contents=paths.map((path,i)=>("// "+path+"\nfn "+
      (round===batches && i===width-1 ? query : "example")+"() {}\n// ").padEnd(1024,"x"));
    if (round===1) {
      for (let i=0;i<width;i++) {
        let start = performance.now();
        await call("sys.fs.write",{branch,path:paths[i],content:contents[i]});
        record("single-write",start,i+1,1024);
        start = performance.now();
        const result=await call("sys.fs.read",{branch,path:paths[i]});
        record("single-read",start,i+1,1024);
        assert.equal(result.content,contents[i]);
      }
    }
    let start = performance.now();
    const saved=await call("sys.fs.transfer",{branch,paths,contents});
    record("batch-write",start,round,saved.bytes);
    assert.equal(saved.written,width);
    assert.equal(saved.bytes,width*1024);
    start = performance.now();
    const data=await call("sys.fs.transfer",{branch,paths});
    record("batch-read",start,round,data.bytes);
    assert.deepEqual(data.contents,contents);
    assert.equal(data.bytes,width*1024);
  }
  const path="src/lib/f"+(files-1)+".rs";
  const read = {name:"sys.fs.transfer",arguments:{branch,paths:[path]}};
  const standard = await client.callTool(read);
  const lean = await client.callTool({...read,_meta:{"bonsai.dev/structuredOnly":true}});
  assert.deepEqual(standard.structuredContent,lean.structuredContent);
  assert.deepEqual(JSON.parse(standard.content[0].text),lean.structuredContent);
  assert.deepEqual(lean.content,[]);
  console.error(JSON.stringify({standardBytes:Buffer.byteLength(JSON.stringify(standard)),
    structuredBytes:Buffer.byteLength(JSON.stringify(lean))}));
  for (let round=1;round<=10;round++) {
    let start=performance.now();
    const paths=await search({path_contains:path});
    record("find-file",start,round);
    assert.deepEqual(paths.matches,[{path}]);
    start=performance.now();
    const result=await search({query});
    record("literal",start,round,result.bytes_scanned);
    assert.equal(result.truncated,false);
    assert.equal(result.bytes_scanned,files*1024);
    assert.equal(result.matches.length,1);
    assert.equal(result.matches[0].path,path);
    assert.equal(result.matches[0].line,2);
    assert(result.skipped>=3);
  }
  assert.equal((await search({query,include_hidden:true})).matches.length,2);
  const first=await search({limit:2});
  assert(first.truncated);
  assert.deepEqual((await search({limit:1,offset:1})).matches,[first.matches[1]]);
  assert.deepEqual((await call("sys.fs.context",{query})).matches,[]);
  for (const [name,args] of [
    ["context",{directory:"src/outside"}],["context",{directory:"../"}],
    ["transfer",{paths:["src/outside/etc/passwd"]}],["transfer",{paths:[path],contents:[]}],
  ]) assert.equal((await client.callTool({name:"sys.fs."+name,arguments:{branch,...args}})).isError,true);
  // Consecutive siblings share a pinned parent, but each leaf must be
  // checked separately. Switch parents and overwrite a repeated path.
  await run("touch src/lib/probe; ln -s probe src/lib/link; chmod 700 src/lib/probe");
  const paths = ["src/lib/probe","src/lib/probe","other","src/lib/probe"];
  await call("sys.fs.transfer",{branch,paths,contents:["old","new","side","final"]});
  assert.deepEqual((await call("sys.fs.transfer",{branch,paths})).contents,["final","final","side","final"]);
  for (const destination of ["src/lib/link","src/lib/../../other","src/pipe"]) {
    const arguments_ = {branch,paths:["src/lib/probe",destination],contents:["kept","denied"]};
    assert.equal((await client.callTool({name:"sys.fs.transfer",arguments:arguments_})).isError,true);
  }
  await run('test "$(cat src/lib/probe)" = kept; test -x src/lib/probe; test -L src/lib/link; test "$(cat other)" = side; rm src/lib/link src/lib/probe other');
  await run("echo changed > "+path);
  assert.deepEqual((await search({query})).matches,[]);
  await run("rm src/pipe src/outside src/.hidden");
  const start=performance.now();
  const report=await call("sys.state.diff",{branch,summary:true,limit:4});
  record("diff-summary",start,1);
  assert.equal(report.truncated,true);
  assert.equal(report.changes.length,4);
  assert.deepEqual(report.changes[0],{path:"src/lib/f0.rs",change:"created",
    before:null,after:"file",before_bytes:0,after_bytes:1024});
  await call("sys.state.discard",{branch});
  assert.equal((await client.callTool({name:"sys.state.diff",arguments:{branch,summary:true}})).isError,true);
  console.error("BONSAI_CONTEXT_OK");
} finally {
  await client.close();
}
