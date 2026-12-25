#!/usr/bin/env node
// Copy explicitly selected text files to one disposable VM and emit a reviewable result.
import { createHash } from "node:crypto";
import { constants, openSync, closeSync, fstatSync, readFileSync, realpathSync } from "node:fs";
import { resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { guest } from "../tests/external_mcp/guest.mjs";

const args = process.argv.slice(2);
const split = args.indexOf("--");
if (split < 0 || split > 32 || !args[split+1]?.startsWith("/")) {
  throw Error("usage: node tools/check.mjs [FILE ...] -- /absolute/guest/program [ARG ...]");
}
const files = args.slice(0, split);
const [program, ...argv] = args.slice(split+1);
const sha = data => createHash("sha256").update(data).digest("hex");
function input(path) {
  const parts = path.split("/");
  if (parts.some(p => !/^[A-Za-z0-9_][A-Za-z0-9_.-]*$/.test(p)) ||
      parts.length > 12 || path.length > 512 || realpathSync(path) !== resolve(path)) {
    throw Error("Use relative paths without dotfiles or symlinks");
  }
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile() || stat.size > 32768) throw Error("Expected a regular text file up to 32 KiB");
    const bytes = readFileSync(fd);
    const content = new TextDecoder("utf8", {fatal:true, ignoreBOM:true}).decode(bytes);
    if (content.includes("\0")) throw Error("Binary input rejected");
    return {path, content, sha256:sha(bytes), parent:parts.slice(0,-1).join("/")};
  } finally {
    closeSync(fd);
  }
}
const selected = files.map(input);
const {client, transport, call} = guest({
  ROOTFS_IMAGE:process.env.ROOTFS_IMAGE || "build/rootfs.squashfs",
  GUEST_RAM:process.env.GUEST_RAM || "128M",
});
const started = performance.now();
try {
  await client.connect(transport, {timeout:15000});
  const dirs = [...new Set(selected.map(f => f.parent).filter(Boolean))];
  if (dirs.length) {
    const mkdir = await call("sys.proc.run", {program:"/bin/mkdir", args:["-p", ...dirs]});
    if (mkdir.exit_code !== 0) throw Error("Cannot stage directories");
  }
  for (const {path,content} of selected) await call("sys.fs.write", {path,content});
  const {snapshot} = await call("sys.state.checkpoint", {label:"inputs"});
  const {branches:[branch]} = await call("sys.state.branch", {snapshot,count:1});
  const begin = performance.now();
  let job = await call("sys.proc.spawn", {branch, program, args:argv, idle_ms:60000});
  const id = {id:job.id};
  while (job.running && performance.now()-begin < 30000) {
    await delay(15);
    job = await call("sys.proc.inspect", id);
  }
  const timeout = job.running;
  if (timeout) job = await call("sys.proc.stop", id);
  const elapsed = performance.now()-begin;
  const {changes} = await call("sys.state.diff", {branch});
  const {guest_dropped_events} = await call("sys.flight.logs", {limit:1});
  await call("sys.state.discard", {branch});
  const status = timeout ? 124 : job.exit_code;
  if (!Number.isInteger(status)) throw Error("Missing guest exit status");
  console.log(JSON.stringify({
    status, timeout, commandMs:Math.round(elapsed), totalMs:Math.round(performance.now()-started),
    inputs:selected.map(({path,sha256}) => ({path,sha256})),
    stdoutTail:job.stdout, stderrTail:job.stderr,
    guest_dropped_events, changedFiles:changes.length,
    changes:changes.slice(0,32).map(({path,change,removed,inserted,offset}) => ({
      path,change,offset,removed:removed.length,inserted:inserted.length,
      preview:Buffer.from(inserted.slice(0,240)).toString("utf8"),
    })),
  }));
  process.exitCode = status;
} finally {
  await client.close();
}
