// Always create a throwaway volume. This test intentionally kills VMs uncleanly.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { guest } from "../external_mcp/guest.mjs";

const dir = mkdtempSync(resolve("build/workspace-test-"));
const disk = dir + "/state.img";
const launch = ["tests/boot_bench/qemu.sh", "persistent"];
const env = {
  ...process.env, WORKSPACE_IMAGE:disk, ROOTFS_IMAGE:"build/rootfs.squashfs",
  DESKTOP_IMAGE:"", MODELS_IMAGE:"", DEPS_SHA256:"", MCP_SOCKET:"", EGRESS_SOCKET:"", AUDIT_SOCKET:"",
  GUEST_RAM:"128M",
};
function rejectDisk(path, reason) {
  const vm = spawnSync("/bin/sh", launch, {
    env:{...env, WORKSPACE_IMAGE:path}, encoding:"utf8", timeout:10000, killSignal:"SIGKILL",
  });
  assert.ifError(vm.error);
  assert.doesNotMatch(vm.stdout, /agentos# /);
  assert.match(vm.stdout + vm.stderr, reason);
}

async function boot(script, checkLock = false) {
  const vm = spawn("/bin/sh", launch, { env, timeout:20000, killSignal:"SIGKILL" });
  const stopped = once(vm, "close");
  let log = "", started = false;
  vm.stderr.on("data", bytes => log += bytes);
  try {
    for await (const bytes of vm.stdout) {
      log += bytes;
      if (!started && log.includes("agentos# ")) {
        started = true;
        if (checkLock) rejectDisk(disk, /lock|in use/i);
        vm.stdin.write("/bin/sh <<'END'\nset -eu\ncd /\n" + script +
          "\nprintf 'PERSIST_%s\\n' DONE\nEND\n");
      }
      if (log.includes("PERSIST_DONE")) return log;
      if (started && log.split("agentos# ").length > 2) break;
    }
    throw Error("Persistence probe failed: " + log.slice(-2500));
  } finally {
    vm.kill("SIGKILL");
    await stopped;
  }
}

async function session(options, test) {
  const {client, transport, call} = guest(options);
  try {
    await client.connect(transport, { timeout:15000 });
    await test(call, client);
  } finally {
    await client.close();
  }
}

try {
  execFileSync("tools/workspace-create.sh", [disk, "64"]);
  assert.equal(statSync(disk).mode & 0o777, 0o600);
  assert.equal(spawnSync("tools/workspace-create.sh", [disk, "64"]).status, 1);
  writeFileSync(dir + "/wrong.img", Buffer.alloc(4096));
  rejectDisk(dir + "/wrong.img", /unexpected workspace volume label/);
  const first = await boot(`
    grep -q '/run/agentos/layers ext4 rw' /proc/mounts
    agentd run /bin/sh -ec '
        test ! -w /dev/vdb
        test ! -r /dev/vdb
        test ! -e /run/agentos/layers
        echo original > file
    '
    agentctl checkpoint create start
    set -- $(agentctl branch spawn start --count 3)
    agentd run --branch "$1" /bin/sh -ec 'rm welcome; echo winner > file'
    agentd run --branch "$2" /bin/sh -ec 'echo pending > file'
    agentctl branch discard "$3"
    echo "pending=$2 discarded=$3"
    agentctl branch commit "$1"
  `, true);
  const [, pending, discarded] = first.match(/pending=(b[0-9-]+) discarded=(b[0-9-]+)/);
  await boot(`
    test "$(cat /workspace/file)" = winner
    test ! -e /workspace/welcome
    agentctl branch list | grep -F '"branches":["${pending}"]'
    test "$(agentd run --branch ${pending} cat file)" = pending
    agentctl branch diff ${pending} | grep -q '"change":"modified"'
    if agentd run --branch ${discarded} true; then exit 1; fi
    if agentctl checkpoint create start; then exit 1; fi
    agentctl checkpoint create second
    agentctl branch commit ${pending}
  `);
  await boot(`
    test "$(cat /workspace/file)" = pending
    test -f /workspace/welcome
    agentctl branch rollback second
    test "$(cat /workspace/file)" = winner
    test ! -e /workspace/welcome
    agentctl branch rollback start
    agentd run /bin/sh -ec 'echo restored > status'
    agentctl sync
  `);
  await session({WORKSPACE_IMAGE:disk}, async call => {
    const state = await call("sys.state.list");
    assert(state.persistent);
    assert.deepEqual(state.branches, []);
    assert.deepEqual(Object.keys(state.snapshots).sort(), ["second","start"]);
    assert.equal((await call("sys.fs.read", {path:"status"})).content, "restored\n");
    await call("sys.fs.write", { path:"sdk", content:"saved" });
    assert.equal((await call("sys.state.sync")).synced, true);
  });
  await session({}, async (call, client) => {
    assert.equal((await call("sys.state.list")).persistent, false);
    assert.equal((await client.callTool({name:"sys.state.sync",arguments:{}})).isError, true);
  });
  // Fill every MMIO slot in the compact HVF launcher. Require the desktop
  // and model fixtures only for acceptance, keeping the basic test headless.
  if (process.argv.includes("--all-disks")) {
    const digest = process.argv[process.argv.indexOf("--all-disks")+1];
    await session({
      ...(digest ? {DEPS_SHA256:digest} : {}),
      WORKSPACE_IMAGE:disk, GUEST_RAM:"768M", MODELS_IMAGE:"build/test-models.squashfs",
      DESKTOP_IMAGE:"build/desktop.squashfs",
    }, async call => {
      assert((await call("sys.state.list")).persistent);
      assert.equal((await call("sys.fs.read", {path:"sdk"})).content, "saved");
      const model = await call("sys.proc.run", {program:"/bin/sh",
        args:["-ec","test -s /models/weights && test ! -w /models/weights"]});
      assert.equal(model.exit_code, 0, model.stderr);
      if (digest) {
        const deps = await call("sys.proc.run", {program:"/bin/sh",
          args:["-ec","test -s /deps/calculator.js && test ! -w /deps/calculator.js"]});
        assert.equal(deps.exit_code,0,deps.stderr);
        console.log("BONSAI_DEPS_WITH_WORKSPACE_OK");
      }
      await call("sys.mode.set", {mode:"headful", backend:"virtual"});
      assert((await call("sys.ui.get_tree")).nodes.length > 0);
      await call("sys.mode.set", {mode:"headless"});
      console.log("BONSAI_ALL_DISKS_OK");
    });
  }
  await boot(`
    test "$(cat /workspace/file)" = original
    test -f /workspace/welcome
    test "$(cat /workspace/sdk)" = saved
    # Deliberately corrupt only this disposable disk's recovery metadata.
    current=$(basename "$(readlink /run/agentos/layers/.head)")
    echo unknown > "/run/agentos/layers/$current/catalog"
    sync
  `);
  rejectDisk(disk, /incomplete workspace catalog/);
  console.log(JSON.stringify({ crashRestarts:3, sdkSync:true, checkpoint:true, pendingBranch:true,
    promotion:true, whiteout:true, rollback:true, exclusive:true, refusedCorruptDisk:true }));
} finally {
  rmSync(dir, { recursive:true, force:true });
}
