// Wrap the existing strict gate so every attempt, including errors, becomes a sample.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { once } from "node:events";
import assert from "node:assert/strict";

const runs = Number(process.env.BOOT_RUNS || 100);
assert(Number.isInteger(runs) && runs > 0);
for (let round = 1; round <= runs; round++) {
  const proc = spawn("build/bench", ["--strict"], {
    stdio: ["ignore", "pipe", "pipe"], env: {...process.env, BOOT_RUNS:"1"},
  });
  const exited = once(proc, "close");
  let diagnostic = "";
  proc.stderr.on("data", data => { diagnostic = (diagnostic + data).slice(-512); });
  const row = {kind:"strict", round};
  for await (const line of createInterface({input:proc.stdout})) {
    if (!line.startsWith("shell_ready_ms=")) continue;
    const values = Object.fromEntries(line.split(" ").map(pair => pair.split("=")));
    row.shellMs = Number(values.shell_ready_ms);
    row.mcpMs = Number(values.mcp_ready_ms);
    row.setupDoneMs = Number(values.launch_to_init_done_ms);
    row.initMs = Number(values.init_us) / 1000;
    row.usedBytes = Number(values.guest_used_bytes);
    row.hostRssBytes = Number(values.host_rss_kib)*1024;
  }
  const [code] = await exited;
  row.ok = code === 0 && Number.isFinite(row.shellMs) && row.shellMs < 100 && row.mcpMs < 100;
  if (!row.ok) {
    process.exitCode = 1;
    console.error("Boot",round,diagnostic.trim());
  }
  console.log(JSON.stringify(row));
}
