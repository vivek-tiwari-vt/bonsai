// A screenshot leaves this disposable guest only when --preview is explicit.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { constants, copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";

const { encode } = createRequire(new URL("../external_mcp/package.json", import.meta.url))("gpt-tokenizer/encoding/o200k_base");
const script = readFileSync("tests/desktop/calibration.sh", "utf8");
const preview = process.argv[2] === "--preview";
const dir = mkdtempSync("build/calibration-");
const image = dir + "/desktop.squashfs";
let output = "", started = false, vm;
try {
  copyFileSync("build/desktop.squashfs", image, constants.COPYFILE_FICLONE);
  const { PATH, QEMU, ACCEL } = process.env;
  vm = spawn("/bin/sh", ["tests/boot_bench/qemu.sh"], {
    env: { PATH, QEMU, ACCEL, BONSAI_TRUSTED_FIXTURE:process.env.BONSAI_TRUSTED_FIXTURE, GUEST_RAM:"768M", DESKTOP_IMAGE:image },
    stdio:["pipe","pipe","inherit"], timeout:60000,
  });
  for await (const chunk of vm.stdout) {
    output += chunk;
    if (!started && output.includes("agentos# ")) {
      started = true;
      vm.stdin.write((preview ? "PREVIEW=1 " : "") + "/bin/sh <<'END_CALIBRATION'\n" + script + "END_CALIBRATION\n");
    }
    if (output.includes("CALIBRATION_OK") || output.length > (preview ? 5_000_000 : 65536) || output.split("agentos# ").length > 2) break;
  }
} finally {
  vm?.kill();
  rmSync(dir, {recursive:true, force:true});
}
assert(output.includes("CALIBRATION_OK"), output.slice(-2000));
function field(name) {
  const line = output.split(/\r?\n/).find(l => l.includes(name + "="));
  assert(line, name);
  return line.slice(line.indexOf(name + "=") + name.length + 1);
}
const tree = JSON.parse(field("BEFORE")).result.structuredContent;
assert.deepEqual(tree, JSON.parse(field("AFTER")).result.structuredContent);
assert.equal(tree.nodes.find(n => n.node_id === "result").value, "Total 42 credits");
assert(tree.nodes.some(n => n.role === "Window" && n.selected && n.label === "Bonsai"));
const compact = JSON.parse(field("COMPACT")).result.structuredContent;
for (const { node_id, label, role, selected, value } of tree.nodes) {
  const key = { Button:"b", Window:"w", TextInput:"i", Label:"l" }[role];
  const redundant = key === "b" && node_id.toLowerCase() === label.toLowerCase();
  assert.equal(compact[key][node_id], redundant ? "" : value ?? label);
  if (selected) assert(compact.s.includes(node_id));
}
const header = Buffer.from(field("PNG"), "hex");
assert.equal(header.subarray(0,16).toString("hex"), "89504e470d0a1a0a0000000d49484452");
const width = header.readUInt32BE(16), height = header.readUInt32BE(20);
const pngBytes = Number(field("BYTES"));
assert(width > 0 && height > 0 && pngBytes > 1024);
if (preview) {
  const png = Buffer.from(field("PREVIEW_PNG"), "base64");
  assert.equal(png.length, pngBytes);
  assert(png.subarray(0,24).equals(header));
  writeFileSync("build/bonsai-desktop.png", png, {mode:0o600});
}
// GPT-4.1 high detail, https://developers.openai.com/api/docs/guides/images-vision
const scale = Math.min(1, 2048 / Math.max(width,height), 768 / Math.min(width,height));
const tiles = size => Math.ceil(Math.floor(size * scale) / 512);
const estimatedImageTokens = 85 + 170 * tiles(width) * tiles(height);
const fullTokens = encode(JSON.stringify(tree)).length;
const compactTokens = encode(JSON.stringify(compact)).length;
const savings = n => Number((100 * (1 - n / estimatedImageTokens)).toFixed(2));
console.log(JSON.stringify({
  width, height, pngBytes, estimatedImageTokens, fullTokens, compactTokens,
  estimatedFullSavingsPercent:savings(fullTokens), estimatedCompactSavingsPercent:savings(compactTokens),
}));
assert(compactTokens <= 0.15 * estimatedImageTokens, "Compact result missed the 85% target");
