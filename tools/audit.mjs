// A receipt covers the bytes delivered through the guest's final drain marker.
// Retain its digest separately. Neither file authenticates a compromised host.
import { createHash } from "node:crypto";
import { closeSync, fsyncSync, lstatSync, openSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, isAbsolute } from "node:path";
import { once } from "node:events";

function syncParent(file) {
  const dir = openSync(dirname(file), "r");
  try { fsyncSync(dir); } finally { closeSync(dir); }
}

export async function auditStream(path, file, stop) {
  if (!isAbsolute(file)) throw Error("AUDIT_LOG requires an absolute path");
  const receipt = file + ".receipt";
  if (lstatSync(receipt, {throwIfNoEntry:false})) {
    throw Object.assign(Error("Audit receipt already exists"), {code:"EEXIST"});
  }
  const fd = openSync(file, "wx", 0o600);
  const hash = createHash("sha256");
  const server = createServer();
  const decoder = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true});
  let peer, timer;
  let finished = false;
  let tail = Buffer.alloc(0);
  let bytes = 0;
  let records = 0;
  let events = 0;
  let dropped = 0;

  function finish(error) {
    if (finished) return;
    finished = true;
    clearTimeout(timer);
    if (server.listening) server.close();
    peer?.destroy();
    try { fsyncSync(fd); } catch (e) { error ??= e; }
    try { closeSync(fd); } catch (e) { error ??= e; }
    try {
      if (error) throw error;
      const result = {audit_sha256:hash.digest("hex"),records,bytes,events,guest_dropped_events:dropped};
      const out = openSync(receipt, "wx", 0o600);
      try {
        writeFileSync(out, JSON.stringify(result)+"\n");
        fsyncSync(out);
      } finally { closeSync(out); }
      syncParent(file);
      console.error(JSON.stringify(result));
      if (dropped) process.exitCode = 1;
    } catch {
      // Never echo an untrusted event or a parser's input excerpt on stderr.
      console.error("Audit stream incomplete");
      process.exitCode = 1;
    }
    stop();
  }

  server.on("connection", client => {
    if (peer || finished) return client.destroy();
    peer = client;
    server.close();
    peer.on("error", finish);
    peer.on("close", () => finish(Error("audit disconnected")));
    peer.on("end", () => finish(Error("missing audit drain")));
    peer.on("data", chunk => {
      if (finished) return;
      try {
        bytes += chunk.length;
        if (bytes > 64 * 1024 * 1024) throw Error("64 MiB audit limit reached");
        const data = tail.length ? Buffer.concat([tail,chunk]) : chunk;
        const boundary = data.lastIndexOf(10)+1;
        tail = data.subarray(boundary);
        if (tail.length > 4096) throw Error("oversized audit frame");
        if (!boundary) return;
        const complete = data.subarray(0,boundary);
        let ended = false;
        for (const line of decoder.decode(complete).slice(0,-1).split("\n")) {
          if (ended || Buffer.byteLength(line) > 4096) throw Error("invalid audit frame");
          const row = JSON.parse(line);
          if (Object.hasOwn(row, "guest_dropped_events")) {
            const total = row.guest_dropped_events;
            if (!Number.isSafeInteger(total) || total < dropped || (!records && total !== 0)) {
              throw Error("invalid audit loss counter");
            }
            dropped = total;
            if (Object.hasOwn(row, "audit_end")) {
              if (!timer || !records || row.audit_end !== events || tail.length) {
                throw Error("audit count mismatch");
              }
              ended = true;
            }
          } else {
            if (!records || !Number.isSafeInteger(row.cgroup) || typeof row.op !== "string" ||
                Object.hasOwn(row,"audit_end")) throw Error("invalid audit record");
            events++;
          }
          records++;
        }
        writeFileSync(fd, complete);
        hash.update(complete);
        fsyncSync(fd);
        if (ended) finish();
      } catch (error) { finish(error); }
    });
  });
  try {
    syncParent(file);
    server.listen(path);
    await once(server, "listening");
  } catch (error) { closeSync(fd); throw error; }

  return () => {
    if (finished || timer) return;
    if (!peer) return finish(Error("guest did not connect"));
    // Leave time for the SDK to reap the bridge before its two-second timeout.
    timer = setTimeout(() => finish(Error("audit drain timeout")), 1500);
    peer.write("F");
  };
}
