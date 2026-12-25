// The caller uses the stock Node HTTP client inside the developer guest.
import assert from "node:assert/strict";
import { guest } from "../external_mcp/guest.mjs";

const { client, transport, call } = guest({
  ROOTFS_IMAGE: process.env.ROOTFS_IMAGE || "build/developer.squashfs",
  GUEST_RAM: "256M",
  EGRESS_SOCKET: process.env.EGRESS_SOCKET,
});

const script = `
  const http = require("node:http");
  const [Host, path, handle, method] = process.argv.slice(1);
  const headers = { Host, Authorization: "Bearer agentos_secret_ref://" + handle };
  const request = http.request({
    socketPath: "/dev/agentos-egress.sock", method, path, headers, agent: false,
  }, response => {
    let body = "";
    response.on("data", data => { body += data; });
    response.on("end", () => console.log(JSON.stringify([response.statusCode, body])));
  });
  request.on("error", e => console.log(JSON.stringify([e.code, ""])));
  request.end();
`;

async function check(expected, egress, host = "api.example.test", path = "/v1/me", handle = "test", method = "GET") {
  const result = await call("sys.proc.run", {
    program: "/usr/bin/node", args: ["-e", script, host, path, handle, method], egress,
  });
  assert.equal(result.exit_code, 0, result.stderr);
  assert.deepEqual(JSON.parse(result.stdout), [expected, expected === 200 ? '{"verified":true}' : ""]);
}
try {
  await client.connect(transport, { timeout: 15000 });
  await check("EACCES", false);
  await check(403, true, "evil.invalid");
  await check(403, true, "api.example.test", "/wrong");
  await check(403, true, "api.example.test", "/v1/me", "unknown");
  await check(400, true, "api.example.test", "/v1/me", "test", "POST");
  await check(200, true);
  console.log("BONSAI_HTTP_OK");
} finally {
  await client.close();
}
