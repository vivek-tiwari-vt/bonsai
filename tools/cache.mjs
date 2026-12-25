#!/usr/bin/env node
// Pack a stable, explicitly selected offline dependency tree. Never execute it.
import { chmodSync, copyFileSync, createReadStream, existsSync, linkSync, lstatSync, mkdirSync,
  mkdtempSync, readdirSync, realpathSync, rmSync } from "node:fs";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { resolve, join } from "node:path";

const args = process.argv.slice(2);
const skill = args[0] === "--skill";
if (skill) args.shift();
if (args.length !== 1 || !args[0] || !lstatSync(args[0]).isDirectory())
  throw Error("Usage: node tools/cache.mjs [--skill] DIRECTORY");
const source = realpathSync(args[0]);
const cache = resolve("build/deps");
if (source === "/" || cache === source || cache.startsWith(source + "/") || /[:,]/.test(cache))
  throw Error("Select a dedicated package directory outside the output path");
mkdirSync(cache, {recursive:true, mode:0o700});
const staging = mkdtempSync(join(cache, "pack-"));
const tree = join(staging, "data");
const image = join(staging, "image");
let bytes = 0, files = 0;
function stage(from, to, depth = 0) {
  if (depth > 32) throw Error("Dependency tree too deep");
  mkdirSync(to, {mode:0o755});
  // Inside a mode-0700 staging parent. The scanner runs as a separate UID.
  chmodSync(to,0o755);
  for (const name of readdirSync(from)) {
    if (name.toLowerCase() === "skill.md" && (!skill || depth !== 0 || name !== "SKILL.md"))
      throw Error("Pack each skill separately with --skill");
    if (name.startsWith(".") || /[\x00-\x1f\x7f]/.test(name) || /\.(pem|key|p12|pfx)$/i.test(name))
      throw Error("Hidden files, control characters or key files in input");
    const input = join(from, name), target = join(to, name);
    const stat = lstatSync(input);
    if (stat.isDirectory()) stage(input,target,depth+1);
    else {
      if (!stat.isFile() || stat.nlink !== 1) throw Error("Only regular files without links are accepted");
      if (++files > 50000 || (bytes += stat.size) > 1024**3) throw Error("Cache limit exceeded");
      copyFileSync(input,target);
      chmodSync(target,0o444);
    }
  }
}
async function hash(path) {
  const digest = createHash("sha256");
  for await (const data of createReadStream(path)) digest.update(data);
  return digest.digest("hex");
}
function run(...args) {
  return execFileSync(process.env.ENGINE || "podman", ["run","--rm","--pull=never","--network=none",
    "--read-only","--security-opt=no-new-privileges","--cap-drop=all","--pids-limit=96",
    "--memory=768m","--cpus=2","--tmpfs","/tmp:rw,noexec,size=64m","-v",tree+":/scan:ro",...args],
    {encoding:"utf8",timeout:120000,maxBuffer:8*1024**2,stdio:["ignore","pipe","pipe"]});
}
try {
  stage(source, tree);
  if (!bytes) throw Error("Empty cache");
  if (skill) {
    if (!existsSync(join(tree, "SKILL.md"))) throw Error("Missing SKILL.md");
    let report;
    try {
      const runtime = resolve("build/skillspector-locked-c41a67a6e4a1832d0af964e4880f3f930863f602");
      report = JSON.parse(run("--user","10001:10001","-v",runtime+":/runtime:ro",
        "-e","PYTHONPATH=/runtime","-e","HOME=/tmp","-e","PYTHONDONTWRITEBYTECODE=1",
        "docker.io/library/python:3.12-slim-bookworm@sha256:8a7e7cc04fd3e2bd787f7f24e22d5d119aa590d429b50c95dfe12b3abe52f48b",
        "python","-P","-c","from skillspector.cli_entry import app; app()",
        "scan","/scan","--no-llm","--format","json","--fail-on-incomplete","--fail-on-findings"));
    } catch (err) {
      throw Error("Skill gate refused input or scanner unavailable (exit " + err.status + ")");
    }
    if (report.execution_successful !== true || report.metadata?.llm_requested !== false ||
        report.analysis_completeness?.is_complete !== true || report.risk_assessment?.recommendation !== "SAFE" ||
        !Array.isArray(report.issues) || report.issues.length !== 0) throw Error("Skill requires manual review");
  }
  run("-v", staging+":/out","localhost/agent-os-builder","mksquashfs","/scan","/out/image",
    "-noappend","-all-root","-comp","lz4","-Xhc","-no-xattrs","-no-progress",
    "-force-file-mode","444","-force-dir-mode","555","-mkfs-time","0","-all-time","0");
  chmodSync(image,0o400);
  const digest = await hash(image), path = join(cache, digest+".squashfs");
  try { linkSync(image,path); }
  catch (error) {
    if (error.code !== "EEXIST" || !lstatSync(path).isFile() || await hash(path) !== digest) throw error;
  }
  console.log(JSON.stringify({digest,files,bytes,imageBytes:lstatSync(path).size,staticSkillCheck:skill}));
} finally {
  rmSync(staging,{recursive:true,force:true});
}
