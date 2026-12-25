// Run Claude Code only in fresh, unprivileged guest sessions. No model turns.
import assert from "node:assert/strict";
import { guest } from "../external_mcp/guest.mjs";

const { client, transport, call } = guest({
  ROOTFS_IMAGE: "build/harness/claude.squashfs",
  QEMU_ARCH: "aarch64",
  GUEST_RAM: "512M",
  EGRESS_SOCKET: "",
});

async function claude(...args) {
  const guard = [
    'test "$(id -u)" = 1000 && test "$HOME" = /workspace || exit 1',
    'test ! -f "$HOME/.claude/.credentials.json"',
    'test -z "$ANTHROPIC_API_KEY$ANTHROPIC_AUTH_TOKEN$CLAUDE_CODE_OAUTH_TOKEN"',
    'test ! -S /dev/agentos-egress.sock',
    'for net in /sys/class/net/*; do test $(( $(cat "$net/flags") & 1 )) -eq 0; done',
    'export SHELL=/bin/bash CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1',
    'exec /bin/claude "$@"',
  ].join("\n");
  const job = await call("sys.proc.run", {
    program: "/bin/sh", args: ["-ec", guard, "claude", ...args], egress: false,
  });
  assert.equal(job.exit_code, 0, JSON.stringify(job));
  return job.stdout.trim();
}

try {
  await client.connect(transport, { timeout: 15000 });
  const version = await claude("--version");
  assert.equal(version, "2.1.358 (Claude Code)");
  console.log(JSON.stringify({ version, uid: 1000, offline: true }));
  assert.match(await claude("--help"), /--version/);
  await claude("mcp", "add", "--scope", "project", "--transport", "stdio", "bonsai", "--", "/bin/true");
  const { content } = await call("sys.fs.read", { path: ".mcp.json" });
  assert.equal(JSON.parse(content).mcpServers.bonsai.command, "/bin/true");
  console.log(JSON.stringify({ help: true, projectConfig: true }));
} finally {
  await client.close();
}
