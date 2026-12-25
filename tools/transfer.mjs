// The MCP connection executes these requests in order. Overlap transport with
// workspace I/O only when the caller has independent batches.
export async function transferWindow(call, batches) {
  if (!Array.isArray(batches) || batches.length < 1 || batches.length > 8) {
    throw Error("Expected one to eight independent transfer batches");
  }
  // Validate the entire window before sending anything. Reserve 1 KiB for
  // the standard SDK's JSON-RPC envelope within the 64 KiB guest frame cap.
  const limit = 63*1024;
  const requests = Array.from(batches, ({paths,contents,branch,...extra}) => {
    if (Object.keys(extra).length ||
        !Array.isArray(paths) || !paths.length || paths.length > 64 ||
        (contents !== undefined && (!Array.isArray(contents) || contents.length !== paths.length))) {
      throw Error("Invalid transfer batch");
    }
    // Check raw size before allocating escaped JSON. Copy the arrays so holes
    // are checked and later edits cannot change an already validated request.
    let remaining = limit;
    function check(text, maxBytes) {
      if (typeof text !== "string") throw Error("Invalid transfer string");
      if (text.length > remaining) throw Error("Transfer exceeds frame budget");
      if (!text.isWellFormed()) throw Error("Invalid transfer string");
      const bytes = Buffer.byteLength(text);
      remaining -= bytes;
      if (bytes > maxBytes || remaining < 0) throw Error("Transfer exceeds frame budget");
      return text;
    }
    const args = {paths:Array.from(paths,path=>check(path,limit)),
      contents:contents && Array.from(contents,text=>check(text,32768)),
      branch:branch === undefined ? undefined : check(branch,limit),reusable:true};
    if (Buffer.byteLength(JSON.stringify(args)) > limit) throw Error("Transfer exceeds frame budget");
    return args;
  });
  // Always collect each outcome, even on a disconnect. Never replay writes.
  return Promise.allSettled(requests.map(async args => call("sys.fs.transfer",args)));
}
