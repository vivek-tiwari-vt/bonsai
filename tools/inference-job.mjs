// Trusted host only. Each client is an already connected MCP SDK client.
export async function generateForJob(guest, {id,pid}, inference, args, signal) {
  async function wait(wait_ms) {
    const result = await guest.callTool({
      name:"sys.proc.wait_model", arguments:{id,pid,wait_ms},
      _meta:{"bonsai.dev/structuredOnly":true},
    },undefined,{timeout:5000});
    if (result.isError || result.structuredContent?.waiting_model !== (wait_ms > 0)) {
      throw Error(wait_ms ? "Cannot enter model wait" : "Cannot resume job after model wait");
    }
  }
  signal?.throwIfAborted();
  await wait(60000);
  try {
    return await inference.callTool({name:"sys.ai.generate",arguments:args},undefined,{signal,timeout:50000});
  } finally {
    // The caller may have cancelled inference. Resume with an independent deadline.
    await wait(0);
  }
}
