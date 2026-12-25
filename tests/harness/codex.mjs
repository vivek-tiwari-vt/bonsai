// No login, provider requests, or model turns. Exercise the guest executable over MCP.
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";
import { guest } from "../external_mcp/guest.mjs";

const { client, transport, call } = guest({
  ROOTFS_IMAGE: "build/harness/codex.squashfs",
  QEMU_ARCH: "aarch64",
  GUEST_RAM: "256M",
  EGRESS_SOCKET: "",
});

async function run(program, ...args) {
  const job = await call("sys.proc.run", { program, args, egress: false });
  assert.equal(job.exit_code, 0, JSON.stringify(job));
  return job.stdout.trim();
}

try {
  await client.connect(transport, { timeout: 15000 });
  const uid = await run("/bin/sh", "-ec", [
    'test "$HOME" = /workspace',
    'test ! -e "$HOME/.codex/auth.json"',
    'test -z "$OPENAI_API_KEY$CODEX_API_KEY"',
    'for net in /sys/class/net/*; do test $(( $(cat "$net/flags") & 1 )) -eq 0; done',
    'test ! -S /dev/agentos-egress.sock',
    'id -u',
  ].join("\n"));
  assert.equal(uid, "1000");
  const version = await run("/bin/codex", "--version");
  assert.equal(version, "codex-cli 0.130.0");
  assert.match(await run("/bin/codex", "--help"), /Usage: codex /);
  assert.match(await run("/bin/codex", "exec", "--help"), /Usage: codex exec /);
  console.log(JSON.stringify({ version, uid, help: true, execHelp: true }));

  // Hold stdin open until the app-server has answered both requests.
  const input = [
    "{ cat <<'END'",
    '{"id":1,"method":"initialize","params":{"clientInfo":{"name":"bonsai","version":"1.0"}}}',
    '{"method":"initialized","params":{}}',
    '{"id":2,"method":"thread/list","params":{}}',
    "END",
    "sleep 20; } | /bin/codex app-server",
  ].join("\n");
  let job = await call("sys.proc.spawn", {
    program: "/bin/sh", args: ["-ec", input], idle_ms: 15000, egress: false,
  });
  const id = job.id;
  try {
    const deadline = performance.now() + 10000;
    while (true) {
      await sleep(50);
      job = await call("sys.proc.inspect", { id });
      const messages = job.stdout.split("\n").slice(0, -1).map(line => JSON.parse(line));
      const init = messages.find(m => m.id === 1);
      const threads = messages.find(m => m.id === 2);
      if (init && threads) {
        assert.equal(init.result?.platformOs, "linux");
        assert.equal(init.result.codexHome, "/workspace/.codex");
        assert.deepEqual(threads.result?.data, []);
        console.log(JSON.stringify({ userAgent: init.result.userAgent, threads: 0 }));
        break;
      }
      assert.ok(job.running && performance.now() < deadline, JSON.stringify(job));
    }
  } finally {
    if (job.running) assert.equal((await call("sys.proc.stop", { id })).running, false);
  }
} finally {
  await client.close();
}
