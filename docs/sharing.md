# Share context and preload tools

## Give selected jobs the same read-only data

The trusted operator uses one MCP connection. Publish a bounded UTF-8 object, pass its ID to each approved launch and release it after granting access. This example uses the repository's `call(name, args)` SDK wrapper.

```js
const {shared_id} = await call("sys.mem.publish",{content:"contract v2\n"});
try {
  const result = await call("sys.proc.run",{
    program:"/bin/sh",args:["-ec",'cat "$BONSAI_SHARED_PATH"'],shared_id,
  });
  if (result.exit_code !== 0) throw Error("Read failed");
} finally {
  await call("sys.mem.release",{shared_id});
}
```

The Linux guest seals the memfd against writes, growth, shrinking and further seal changes before publishing it. The job receives a read-only descriptor with its own offset. Readers can open `BONSAI_SHARED_PATH` or map it read-only. The launch path checks the seals after dropping privileges and applying the session filter. Other grants stay close-on-exec. A tool that closes extra descriptors must open the path first or explicitly pass the descriptor to its child.

Each connection may hold eight objects of up to 32 KiB each, subject to the 64 KiB encoded MCP request limit. Releasing a grant or closing the connection prevents future attachments. Existing holders keep their descriptors and may have copied the content. Pages remain allocated until the final reference closes. Do not share credentials. A recipient can disclose data through its outputs and writable files. Use separate VMs for separate trust domains. See [shared memory tests](../tests/external_mcp/shared.mjs).

## Learn which files to preload

Create one [predictor](../tools/predict.mjs) per VM and trusted image. Pass a manifest mapping approved executable paths to their library files. Use the wrapper sequentially for the jobs you want it to observe. Call `prefetch()` during spare time, such as while waiting on a model. A failed preload need not cancel the next real task.

```js
import {predictor} from "./tools/predict.mjs";

const tools = predictor(call, {"/bin/true":[], "/bin/sh":[]});
for (let i=0; i<3; i++) {
  await tools.run({program:"/bin/true"});
  await tools.prefetch();
  await tools.run({program:"/bin/sh",args:["-ec","echo ready"]});
}
```

The predictor stores the last 64 transitions between successful approved programs in host memory. It keeps no arguments, output or model content. An unsuccessful or unlisted job breaks the chain. After two observations with at least 75% agreement it can preload one likely next program and up to seven libraries. The preload reads at most 1 MiB per file from the guest's immutable `/bin`, `/usr/bin`, `/lib` or `/usr/lib` trees. Only use reviewed images and manifests. An isolated low-weight job checks the resolved paths and reads the bytes into the guest page cache. It runs a fixed preloader and never replays learned arguments or the predicted command. The next actual launch still uses the ordinary isolated job path.

A preload consumes a job slot and can evict other cached pages. Use it when there is idle time and the expected files may be cold. The [VM test](../tests/external_mcp/predict.mjs) verifies the prediction, checks that a predicted shell does not repeat a side effect, and exercises invalid paths and missing dependencies. Its elapsed time measures preload cost. A benefit for a particular workload requires a separate comparison.
