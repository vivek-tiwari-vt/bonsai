// Full-payload round trips over the external SDK. Include the first worker launch.
import assert from "node:assert/strict";
import {guest} from "./guest.mjs";

const {client,transport,call} = guest();
try {
  await client.connect(transport,{timeout:15000});
  const paths = ["one","two","three","four"];
  for (let round=1;round<=100;round++) {
    const contents = paths.map(path => (round+path).padEnd(30*1024,"x"));
    const bytes = 4*30*1024;
    const write = performance.now();
    for (let i=0;i<4;i+=2) {
      const result = await call("sys.fs.transfer",{paths:paths.slice(i,i+2),
        contents:contents.slice(i,i+2),reusable:true});
      assert.equal(result.bytes,bytes/2);
    }
    const read = performance.now();
    const result = await call("sys.fs.transfer",{paths,reusable:true});
    const end = performance.now();
    assert.deepEqual(result.contents,contents);
    assert.equal(result.bytes,bytes);
    console.log(JSON.stringify({kind:"bulk-transfer",round,bytes,readMs:end-read,writeMs:read-write,
      readMiBps:bytes*1000/(1024**2*(end-read)),writeMiBps:bytes*1000/(1024**2*(read-write))}));
  }
} finally {
  await client.close();
}
