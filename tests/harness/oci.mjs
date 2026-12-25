// Offline test for a pinned, single-layer ARM64 Alpine image.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";

const engine = process.env.ENGINE || "podman";
const work = "build/harness/oci";
const archive = `${work}/alpine.tar`;
const image = "docker.io/library/alpine:3.25.1";
const maxBuffer = 16 * 1024 * 1024;
mkdirSync(work, { recursive: true });
writeFileSync(archive, execFileSync(engine, ["save", "--format", "oci-archive", image], { maxBuffer }));

const read = name => execFileSync("tar", ["-xOf", archive, name], { maxBuffer });
const digest = data => "sha256:" + createHash("sha256").update(data).digest("hex");
function blob(descriptor, type) {
  assert.equal(descriptor.mediaType, `application/vnd.oci.image.${type}`);
  assert.match(descriptor.digest, /^sha256:[a-f0-9]{64}$/);
  const data = read("blobs/" + descriptor.digest.replace(":", "/"));
  assert.equal(data.length, descriptor.size);
  assert.equal(digest(data), descriptor.digest);
  return data;
}

const index = JSON.parse(read("index.json"));
assert.equal(index.schemaVersion, 2);
assert.equal(index.manifests.length, 1);
const manifest = JSON.parse(blob(index.manifests[0], "manifest.v1+json"));
assert.equal(manifest.schemaVersion, 2);
assert.equal(manifest.layers.length, 1);
const { os, architecture, config, rootfs } = JSON.parse(blob(manifest.config, "config.v1+json"));
assert.equal(os, "linux");
assert.equal(architecture, "arm64");
// Refuse different defaults before using any image settings in the serial console.
assert.deepEqual(config, {
  Env: ["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"],
  Cmd: ["/bin/sh"],
  WorkingDir: "/",
});
const layer = gunzipSync(blob(manifest.layers[0], "layer.v1.tar+gzip"), { maxOutputLength: maxBuffer });
const diff = digest(layer);
assert.deepEqual(rootfs, { type: "layers", diff_ids: [diff] });
assert.equal(diff, "sha256:9a47fce9f53680ba207d0536d94f1ed4c16d65db13dc6cea7af8daed9fd072b0");

execFileSync(engine, [
  "run", "--pull=never", "--rm", "-i", "--network=none", "--memory=192m", "--read-only",
  "--tmpfs", "/tmp:rw,size=40m", "-v", `${process.cwd()}/${work}:/out`,
  "localhost/agent-os-builder", "sh", "-ec", `
    mkdir /tmp/root
    tar -xf - -C /tmp/root
    mkdir -p /tmp/root/workspace
    mksquashfs /tmp/root /out/root.squashfs.tmp -noappend -no-progress -no-xattrs \
        -processors 1 -mem 32M -comp gzip -Xcompression-level 1 -all-time 0 -mkfs-time 0
    mv /out/root.squashfs.tmp /out/root.squashfs
  `,
], { input: layer });

// The existing --desktop option selects a chroot with private /run. It starts
// no compositor and grants neither Wayland nor egress. UID 1000 is mandatory.
const probe = `set -eu
cd /
mount -t squashfs -o ro,nodev,nosuid /dev/vdb /desktop
checkpoint=$(agentctl checkpoint create before-oci)
branch=$(agentctl branch spawn "$checkpoint" --count 1)
agentd run --branch "$branch" --desktop /usr/bin/env -i ${config.Env[0]} ${config.Cmd[0]} -ec '
    cd ${config.WorkingDir}
    test "$PWD" = /
    test "$(cat /etc/alpine-release)" = 3.25.1
    test "$$" = 1
    test "$(id -u):$(id -g)" = 1000:1000
    grep -q "^NoNewPrivs:[[:space:]]*1" /proc/self/status
    grep -q "^CapEff:[[:space:]]*0*$" /proc/self/status
    test ! -e /run/agentos/mcp.sock
    test ! -e /run/user
    test ! -e /dev/agentos-egress.sock
    test ! -e /sys/class/net/eth0
    test ! -w /etc
    tr a-z A-Z < /workspace/welcome > /workspace/oci-result
'
test ! -e /workspace/oci-result
test "$(cat /run/agentos/views/$branch/oci-result)" = "AGENT OS"
agentctl branch commit "$branch"
test "$(cat /workspace/oci-result)" = "AGENT OS"
agentctl branch rollback "$checkpoint"
test ! -e /workspace/oci-result
umount /desktop
printf "AGENTOS_%s\\n" OCI_OK
`;

const vm = spawn("/bin/sh", ["tests/boot_bench/qemu.sh"], {
  env: {
    ...process.env, QEMU_ARCH: "aarch64", KERNEL: "build/kernel", ROOTFS_IMAGE: "build/rootfs.squashfs",
    DESKTOP_IMAGE: `${work}/root.squashfs`, MODELS_IMAGE: "", EGRESS_SOCKET: "", MCP_SOCKET: "",
  },
  stdio: ["pipe", "pipe", "inherit"],
  timeout: 30000,
});
try {
  let output = "";
  let started = false;
  for await (const chunk of vm.stdout) {
    output += chunk;
    if (!started && output.includes("agentos# ")) {
      vm.stdin.write(`stty -echo\n/bin/sh <<'END_CHECK'\n${probe}END_CHECK\n`);
      started = true;
    }
    if (output.includes("AGENTOS_OCI_OK") || output.length > 65536) break;
  }
  assert.match(output, /AGENTOS_OCI_OK/, output);
  console.log(JSON.stringify({ image, architecture, diff, uid: 1000, promoted: true, rolledBack: true }));
} finally {
  vm.kill();
}
