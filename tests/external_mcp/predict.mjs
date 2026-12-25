import assert from "node:assert/strict";
import {predictor} from "../../tools/predict.mjs";
import {guest} from "./guest.mjs";

const {client,transport,call} = guest();
try {
  await client.connect(transport,{timeout:15000});
  const first = {program:"/bin/true"};
  const next = {program:"/bin/sh",args:["-ec","echo called >> count"]};
  for (const manifest of [{"/workspace/evil":[]},{"/bin/sh":["/tmp/data"]},
    {"/bin/sh":["/usr/lib/../../workspace/a"]},{"/bin/sh":["/lib/a;touch x"]}]) {
    assert.throws(()=>predictor(call,manifest), /Invalid prefetch/);
  }
  const model = predictor(call,{"/bin/true":[],"/bin/sh":["/lib/agentos/probes"]});
  for(let i=0;i<2;i++) {
    assert.equal((await model.run(first)).exit_code,0);
    assert.equal(await model.prefetch(),null);
    assert.equal((await model.run(next)).exit_code,0);
  }
  await model.run(first);
  const start = performance.now();
  const result = await model.prefetch();
  const elapsedMs = performance.now()-start;
  assert.deepEqual(result,{program:next.program,hits:2,total:2,files:2});
  assert.equal(await model.prefetch(),null);
  assert.equal((await call("sys.fs.read",{path:"count"})).content,"called\ncalled\n");
  assert.equal((await model.run({program:"/bin/false"})).exit_code,1);
  assert.equal(await model.prefetch(),null);
  await model.run(first);
  await assert.rejects(model.run({...next,cpu_millicores:1001}),/cpu_millicores/);
  assert.equal(await model.prefetch(),null);
  const missing = predictor(call,{"/bin/true":["/lib/missing"]});
  for(let i=0;i<3;i++) await missing.run(first);
  await assert.rejects(missing.prefetch(),/Prefetch failed/);
  console.log(JSON.stringify({kind:"predict",elapsedMs,...result,ok:true}));
} finally {
  await client.close();
}
