// Same synthetic fixture and transport as context.mjs. Include every timed call.
import assert from "node:assert/strict";
import { guest } from "./guest.mjs";

const {client, transport, call} = guest();
const batches = Number(process.env.CONTEXT_BATCHES || 256);
assert(Number.isInteger(batches) && batches >= 1 && batches <= 256);
const files = batches * 32;
const path = "src/lib/f"+(files-1)+".rs";
const query = "unique_context_result";
const changed = "changed_context_result";
try {
  await client.connect(transport, {timeout:15000});
  const {snapshot} = await call("sys.state.checkpoint", {label:"indexed"});
  const {branches:[branch, sibling]} = await call("sys.state.branch", {snapshot,count:2});
  const run = async (program, target=branch) => {
    const job = await call("sys.proc.run", {branch:target,program:"/bin/sh",args:["-ec",program]});
    assert.equal(job.exit_code, 0, job.stderr);
  };
  const search = options => call("sys.fs.context", {branch,directory:"src",indexed:true,...options});
  async function measure(name, round, options) {
    const start = performance.now();
    const result = await search(options);
    console.log(JSON.stringify({kind:"context",name,round,files,elapsedMs:performance.now()-start,
      bytes:result.bytes_scanned,index:result.index}));
    assert.equal(result.truncated,false);
    assert.equal(result.index.rebuilt, name==="indexed-build");
    assert.equal(result.index.files,files);
    return result;
  }

  await run("mkdir -p src/lib; ln -s / src/outside; mkfifo src/pipe; echo hidden > src/.hidden");
  for (let i=0; i<batches; i++) {
    const paths = Array.from({length:32}, (_,j) => "src/lib/f"+(i*32+j)+".rs");
    const contents = paths.map(file => ("// "+file+"\nfn "+
      (file===path ? query : "example")+"() {}\n// ").padEnd(1024, "x"));
    const result = await call("sys.fs.transfer", {branch,paths,contents,reusable:true});
    assert.equal(result.written,32);
  }
  const build = await measure("indexed-build",1,{query});
  assert.equal(build.index.bytes_read,files*1024);
  assert.equal(build.matches.length,1);
  assert.equal(build.matches[0].path,path);
  assert.equal(build.matches[0].line,2);
  assert.deepEqual((await search({query:"fn ",limit:1,offset:1})).matches,
    [{path:"src/lib/f1.rs",line:2,byte_column:1,text:"fn example() {}",clipped:false}]);
  for (let round=1; round<=30; round++) {
    const names = await measure("indexed-filename",round,{path_contains:path});
    assert.deepEqual(names.matches,[{path}]);
    assert.equal(names.index.bytes_read,0);
    const literal = await measure("indexed-literal",round,{query});
    assert.deepEqual(literal.matches,build.matches);
    assert.equal(literal.index.bytes_read,0);
  }
  for (let round=1; round<=30; round++) {
    const content = (round%2 ? changed : query).padEnd(1024,"x");
    if (round%2) await call("sys.fs.write",{branch,path,content});
    else await call("sys.fs.transfer",{branch,paths:[path],contents:[content],reusable:true});
    const updated = await measure("indexed-update",round,{query});
    assert.equal(updated.index.updated,1);
    assert.equal(updated.index.bytes_read,1024);
    assert.deepEqual(updated.matches.map(m=>m.path),round%2 ? [] : [path]);
  }
  await run("echo "+changed+" > "+path);
  const edit = await search({query:changed});
  assert.equal(edit.index.updated,1);
  assert.equal(edit.matches[0].path,path);
  assert.deepEqual((await search({query})).matches,[]);
  await run("mv "+path+" src/lib/new; echo "+changed+" > src/more");
  const renamed = await search({query:changed});
  assert.equal(renamed.index.rebuilt,false);
  assert.equal(renamed.index.updated,3);
  assert.deepEqual(renamed.matches.map(m=>m.path),["src/lib/new","src/more"]);
  await run("rm src/more; mv src/lib src/old; ln -s old src/lib");
  assert.deepEqual((await search({query:changed})).matches.map(m=>m.path),["src/old/new"]);
  await run("rm src/old/new; ln -s /etc/passwd src/old/new");
  assert.deepEqual((await search({path_contains:"old/new"})).matches,[]);
  assert.deepEqual((await search({query:"hidden"})).matches,[]);
  assert.equal((await search({query:"hidden",include_hidden:true})).matches[0].path,"src/.hidden");
  for (const directory of ["src/outside","src/lib","..","/"]) {
    const result = await client.callTool({name:"sys.fs.context",arguments:{branch,directory,indexed:true}});
    assert(result.isError);
  }

  await run("mkdir src; echo "+query+" > src/sibling", sibling);
  assert.deepEqual((await search({branch:sibling,query})).matches.map(m=>m.path),["src/sibling"]);
  assert.deepEqual((await search({query})).matches,[]);
  if (process.env.INDEX_STRESS === "1") {
    const limits = await call("sys.proc.run",{branch, program:"/bin/sh",
      args:["-ec","cd /proc/sys/fs/inotify; cat max_user_watches max_queued_events max_user_instances"]});
    assert.equal(limits.exit_code,0);
    const [watches, queue, instances] = limits.stdout.trim().split("\n").map(Number);
    console.error(JSON.stringify({watches,queue,instances}));
    // Release the large fixture first, keeping both tests inside the tiny tmpfs inode budget.
    await run("rm -r src; mkdir stress");
    const stress = {directory:"stress",query:"last-write"};
    assert.equal((await search(stress)).index.files,0);
    // A bounded burst exceeds a single event buffer and the default guest queue.
    await run("cd stress; for n in $(seq 1 9000); do echo $n > file; done; echo last-write > file");
    const burst = await search(stress);
    assert.equal(burst.index.rebuilt,true);
    assert.deepEqual(burst.matches.map(m=>m.path),["stress/file"]);
    if (watches > 0 && watches <= 8192) {
      // Watch exhaustion must never yield partially indexed negative results.
      await run("cd stress; mkdir $(seq 1 "+watches+")");
      const result = await client.callTool({name:"sys.fs.context",arguments:{branch,indexed:true,...stress}});
      assert(result.isError);
      assert.match(result.content[0].text,/No space left|os error 28/);
      assert.deepEqual((await search({...stress,indexed:false})).matches.map(m=>m.path),["stress/file"]);
    }
    console.error("BONSAI_INDEX_STRESS_OK");
  }
  await call("sys.state.discard",{branch});
  const discarded = await client.callTool({name:"sys.fs.context",arguments:{branch,indexed:true}});
  assert(discarded.isError);
  await call("sys.state.discard",{branch:sibling});
  console.error("BONSAI_INDEXED_OK");
} finally {
  await client.close();
}
