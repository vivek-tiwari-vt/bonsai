// One disposable guest per stdio client. The guest console never shares the MCP stream.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { auditStream } from "./audit.mjs";

const qos = process.env.BULK_QOS;
if (qos && (process.platform !== "darwin" || qos !== "utility")) {
  throw Error("BULK_QOS supports utility on macOS only");
}
const directory = mkdtempSync("/tmp/bonsai-mcp-");
const path = directory + "/control";
let guest;
let peer;
function stop() {
  peer?.destroy();
  server.close();
  guest?.kill();
  process.stdin.destroy();
}
function close() {
  if (audit) audit();
  else stop();
}
const server = createServer((client) => {
  peer = client;
  server.close();
  client.on("error", close);
  client.on("close", close);
  client.pipe(process.stdout);
});
process.on("exit", () => {
  guest?.kill();
  rmSync(directory, { recursive: true, force: true });
});
for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"]) process.on(signal, close);
const auditPath = directory + "/audit";
const audit = process.env.AUDIT_LOG
  ? await auditStream(auditPath, process.env.AUDIT_LOG, stop) : null;
process.stdin.on("end", close);
process.stdout.on("error", close);
server.listen(path, () => {
  const args = ["tests/boot_bench/qemu.sh"];
  if (process.env.WORKSPACE_IMAGE) args.push("persistent");
  // Avoid forwarding the operator's credentials or loader settings to the VMM.
  const settings = ["PATH","QEMU","ACCEL","KERNEL","QEMU_ARCH","GUEST_RAM","VCPUS","MAX_JOBS",
    "ROOTFS_IMAGE","MODELS_IMAGE","WORKSPACE_IMAGE","DESKTOP_IMAGE","DEPS_SHA256","EGRESS_SOCKET"];
  const env = Object.fromEntries(settings.filter(k => process.env[k]).map(k => [k,process.env[k]]));
  if (qos) args.unshift("-c", qos, "/bin/sh");
  guest = spawn(qos ? "/usr/sbin/taskpolicy" : "/bin/sh", args, {
    cwd: fileURLToPath(new URL("../", import.meta.url)),
    env: { QEMU_ARCH: process.arch === "x64" ? "x86_64" : process.arch, ...env,
      MCP_SOCKET: path, AUDIT_SOCKET: audit ? auditPath : "" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  // VirtIO discards early host data while the guest port is still closed.
  // PID 1 opens both endpoints before it starts the recovery shell.
  let consoleTail = "";
  function ready(chunk) {
    consoleTail = (consoleTail + chunk.toString()).slice(-512);
    if (consoleTail.includes("agentos# ")) {
      guest.stdout.off("data", ready);
      process.stdin.pipe(peer);
    }
  }
  guest.stdout.on("data", ready);
  guest.stdout.pipe(process.stderr);
  guest.on("exit", (code) => {
    if (code) process.exitCode = code;
    close();
  });
});
