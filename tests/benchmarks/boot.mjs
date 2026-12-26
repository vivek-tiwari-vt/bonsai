// Wrap the existing strict gate so every attempt, including errors, becomes a sample.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { basename, resolve } from "node:path";
import { createInterface } from "node:readline";
import { once } from "node:events";
import { setTimeout as wait } from "node:timers/promises";
import assert from "node:assert/strict";

const runs = Number(process.env.BOOT_RUNS || 100);
const interval = Number(process.env.BOOT_INTERVAL_MS ?? 0);
assert(Number.isInteger(runs) && runs > 0);
assert(Number.isInteger(interval) && interval >= 0 && interval <= 2147483647);
// New paths, same signed binary. This cannot simulate a new link or host restart.
const install = process.env.FRESH_INSTALL;
const fixed = process.env.BONSAI_HVF;
const copyVmm = process.env.VMM_COPY === "1";
if (copyVmm) assert.equal(install,"1","VMM_COPY requires a fresh VMM");
assert([undefined,"1","guest","images"].includes(install));
if (install) assert(process.platform === "darwin" && (fixed || process.env.QEMU) && process.env.ACCEL === "hvf");
for (let round = 1; round <= runs; round++) {
  if (round > 1 && interval) await wait(interval);
  const env = {...process.env, BOOT_RUNS:"1", BONSAI_BENCH_READY:"1"};
  // Only the selected profile can request staging for this attempt.
  for (const key of ["BONSAI_HVF","QEMU","KERNEL","ROOTFS_IMAGE"]) delete env["BONSAI_SOURCE_"+key];
  let dir;
  let expectedFiles=0;
  const stageStart = performance.now();
  if (install) {
    dir = mkdtempSync(fixed ? "build/install-" : "build/qemu-small/install-");
    try {
      const sources = [];
      function stage(key, path) {
        const file = resolve(path);
        assert(!sources.some(src=>basename(src)===basename(file)), "Duplicate install filename");
        sources.push(file);
        env[key] = dir+"/"+basename(file);
        env["BONSAI_SOURCE_"+key] = file;
        expectedFiles++;
      }
      if (install === "1") {
        const key = fixed ? "BONSAI_HVF" : "QEMU";
        stage(key,process.env[key]);
      }
      if (install !== "guest") stage("KERNEL",process.env.KERNEL || (fixed ? "build/ram-kernel" : "build/kernel"));
      stage("ROOTFS_IMAGE",process.env.ROOTFS_IMAGE || "build/rootfs.squashfs");
    } catch (error) {
      rmSync(dir,{recursive:true,force:true});
      throw error;
    }
  }
  const stageMs = install ? performance.now() - stageStart : undefined;
  const startedAt = process.env.PRESSURE_TIMING ? Date.now() : undefined;
  const proc = spawn("build/bench", ["--strict"], {
    stdio: ["ignore", "pipe", "pipe"], env,
  });
  if (dir) proc.once("close", () => rmSync(dir,{recursive:true,force:true}));
  const exited = once(proc, "close");
  let markers = "", tail = "";
  proc.stderr.on("data", data => {
    // Keep early entry timestamps even if a long error follows.
    if (markers.length<2048) markers = (markers + data).slice(0,2048);
    tail = (tail + data).slice(-512);
  });
  const row = {kind:"strict", round, startedAt, stageMs};
  if (env.BONSAI_TRUSTED_FIXTURE === "1") row.trustedFixture = true;
  if (fixed) row.vmm = "fixed-hvf";
  if (copyVmm) row.vmmCopy = true;
  if (install) row.freshInstall = install === "1" ? true : install;
  if (interval) row.intervalMs = interval;
  for await (const line of createInterface({input:proc.stdout})) {
    if (line === "BONSAI_BENCH_READY") row.endToEndMs = performance.now() - stageStart;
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
  const diagnostic=markers.length===2048 ? markers+"\n"+tail : markers;
  const staged = diagnostic.match(/staged=(\d+) stage_ms=([\d.]+)/);
  if (staged) {
    row.stagedFiles=Number(staged[1]);
    row.stageMs+=Number(staged[2]);
  }
  const origin = diagnostic.match(/hvf_origin_ns=(\d+)/);
  const entry = diagnostic.match(/hvf_entry_ns=(\d+) hvf_cpu_ns=(\d+)/);
  if (origin && entry) {
    row.entryMs = Number(BigInt(entry[1])-BigInt(origin[1]))/1e6;
    row.entryCpuMs = Number(entry[2])/1e6;
  }
  const trace = diagnostic.match(/vmm_main_ms=([\d.]+) vmm_init_ms=([\d.]+)/);
  if (trace) {
    const spawned = diagnostic.match(/spawn_ms=([\d.]+)/);
    if (spawned) row.spawnMs = Number(spawned[1]);
    row.vmmMainMs = Number(trace[1]);
    row.vmmInitMs = Number(trace[2]);
  }
  row.ok = code === 0 && (row.stagedFiles??0)===expectedFiles &&
    row.endToEndMs >= row.shellMs && row.shellMs < 100 && row.mcpMs < 100;
  // Preserve the shell result for cross-release comparisons. The standalone
  // command must also fail if setup and notification cost us the full deadline.
  if (!row.ok || !(row.endToEndMs < 100)) {
    process.exitCode = 1;
    console.error("Boot",round,"endToEndMs",row.endToEndMs,diagnostic.trim());
  }
  console.log(JSON.stringify(row));
}
