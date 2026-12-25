// One disposable guest per stdio client. The guest console never shares the MCP stream.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";

const directory = mkdtempSync("/tmp/bonsai-mcp-");
const path = directory + "/control";
let guest;
let peer;
function close() {
  peer?.destroy();
  server.close();
  guest?.kill();
  process.stdin.destroy();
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
process.stdin.on("end", close);
process.stdout.on("error", close);
server.listen(path, () => {
  guest = spawn("/bin/sh", ["tests/boot_bench/qemu.sh"], {
    cwd: fileURLToPath(new URL("../", import.meta.url)),
    env: { QEMU_ARCH: process.arch === "x64" ? "x86_64" : process.arch, ...process.env, MCP_SOCKET: path },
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
