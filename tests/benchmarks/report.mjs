// Usage: node tests/benchmarks/report.mjs path/to/latency.jsonl path/to/stress.jsonl
import { readFileSync } from "node:fs";

const byTest = new Map();
for (const path of process.argv.slice(2)) {
  const rows = readFileSync(path, "utf8").trim().split("\n").map(line => JSON.parse(line));
  for (const row of rows) {
    if (row.kind === "toolchain") {
      console.log(row.versions.join(", "));
      continue;
    }
    if (row.kind === "paired") {
      for (const s of row.samples) {
        const key = ["paired",row.image,row.direct?"direct":"stdio",s.name].join(" ");
        if (!byTest.has(key)) byTest.set(key, []);
        byTest.get(key).push(s.name==="true" ? s :
          {...s,MiBps:32768*1000/(1024**2*s.elapsedMs)});
      }
      continue;
    }
    const spacing = row.intervalMs && `interval=${row.intervalMs}ms`;
    const installation = row.freshInstall && (row.freshInstall === "guest" ? "fresh-root" :
      row.freshInstall === "images" ? "fresh-kernel-and-root" : "fresh-vmm-and-root");
    const key = [row.kind, row.vmm, row.trustedFixture && "trusted-fixture",
      row.name || row.count, row.ram, row.cpus, spacing, installation,
      row.vmmCopy && "ordinary-copy",row.ramRoot && "ram-root"].filter(Boolean).join(" ");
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
  if (rows[0].kind==="strict" && rows.some(r=>Object.hasOwn(r,"endToEndMs"))) {
    summary.endToEndPassed = passed.filter(r=>r.ok===true && Number.isFinite(r.endToEndMs) &&
      r.endToEndMs>=r.shellMs && r.endToEndMs<100).length;
    if (summary.endToEndPassed!==rows.length) process.exitCode = 1;
  }
  for (const field of new Set(rows.flatMap(Object.keys))) {
    if (!/(Ms|Bytes|droppedEvents|MiBps)$/.test(field) || field === "intervalMs") continue;
    const samples = rows.map(r => r[field]).filter(Number.isFinite);
    if (!samples.length) continue;
    summary[field] = [0.5, 0.95, 1].map(p => Number(percentile(samples,p).toFixed(3)));
  }
  console.log(JSON.stringify(summary));
}
