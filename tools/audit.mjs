// One host-owned file per VM. Store the final digest separately from the log.
import { createHash } from "node:crypto";
import { closeSync, fsyncSync, openSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { isAbsolute } from "node:path";
import { once } from "node:events";

export async function auditStream(path, file, abort) {
  if (!isAbsolute(file)) throw Error("AUDIT_LOG requires an absolute path");
  const fd = openSync(file, "wx", 0o600);
  const hash = createHash("sha256");
  const server = createServer();
  let connected = false;
  let finished = false;
  let tail = "";
  let bytes = 0;
  let records = 0;
  let dropped = 0;
  function finish(error) {
    if (finished) return;
    finished = true;
    if (server.listening) server.close();
    try { fsyncSync(fd); } catch (e) { error ??= e; }
    try { closeSync(fd); } catch (e) { error ??= e; }
    if (error || tail || !records) {
      console.error("Audit stream incomplete", error?.message || "");
      process.exitCode = 1;
      abort();
      return;
    }
    console.error(JSON.stringify({audit_sha256:hash.digest("hex"), records, bytes, guest_dropped_events:dropped}));
  }
  server.on("connection", peer => {
    connected = true;
    server.close();
    peer.setEncoding("utf8");
    peer.on("data", chunk => {
      try {
        bytes += Buffer.byteLength(chunk);
        if (bytes > 64 * 1024 * 1024) throw Error("64 MiB audit limit reached");
        const frames = (tail + chunk).split("\n");
        tail = frames.pop();
        if (tail.length > 4096) throw Error("oversized audit frame");
        for (const line of frames) {
          if (line.length > 4096) throw Error("oversized audit frame");
          const row = JSON.parse(line);
          if (Object.hasOwn(row, "guest_dropped_events")) {
            const total = row.guest_dropped_events;
            if (!Number.isSafeInteger(total) || total < dropped || (!records && total !== 0)) {
              throw Error("invalid audit loss counter");
            }
            dropped = total;
          } else if (!records || !Number.isSafeInteger(row.cgroup) || typeof row.op !== "string") {
            throw Error("invalid audit record");
          }
          records++;
        }
        writeFileSync(fd, chunk);
        hash.update(chunk);
        fsyncSync(fd);
      } catch (error) {
        peer.destroy();
        finish(error);
      }
    });
    peer.on("error", finish);
    peer.on("end", () => finish());
    peer.on("close", () => finish(Error("audit socket closed unexpectedly")));
  });
  server.listen(path);
  try { await once(server, "listening"); }
  catch (error) { closeSync(fd); throw error; }
  return () => {
    if (!connected) finish(Error("guest did not connect"));
  };
}
