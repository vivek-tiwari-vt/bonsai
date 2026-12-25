// Usage: node tests/benchmarks/report.mjs path/to/latency.jsonl path/to/stress.jsonl
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const byTest = new Map();
for (const path of process.argv.slice(2)) {
  const rows = readFileSync(path, "utf8").trim().split("\n").map(line => JSON.parse(line));
  for (const row of rows) {
    if (row.kind === "toolchain") {
      console.log(row.versions.join(", "));
      continue;
    }
    const key = [row.kind, row.name || row.count, row.ram, row.cpus].filter(Boolean).join(" ");
    if (!byTest.has(key)) byTest.set(key, []);
    byTest.get(key).push(row);
  }
}
function percentile(values, p) {
  const sorted = values.slice().sort((a,b) => a-b);
  const index = p*(sorted.length-1);
  const lower = Math.floor(index);
  return sorted[lower]+(sorted[Math.ceil(index)]-sorted[lower])*(index-lower);
}
for (const [key, rows] of byTest) {
  const passed = rows.filter(r => r.ok !== false);
  const summary = {test:key, passed:passed.length, total:rows.length};
  if (passed.length < rows.length) process.exitCode = 1;
  for (const field of Object.keys(passed[0] || {})) {
    if (!/(Ms|Bytes)$/.test(field)) continue;
    const samples = passed.map(r => r[field]);
    assert(samples.every(Number.isFinite));
    summary[field] = [0.5, 0.95, 1].map(p => Number(percentile(samples,p).toFixed(3)));
  }
  console.log(JSON.stringify(summary));
}
