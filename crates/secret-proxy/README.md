# Bonsai host credential broker

Build and test this crate separately on the host. The tests use a local TLS server, an ephemeral certificate and synthetic credentials.

```sh
cargo test --locked --manifest-path crates/secret-proxy/Cargo.toml
cargo build --locked --manifest-path crates/secret-proxy/Cargo.toml
```

Run `secret-proxy SOCKET` with a new socket path in a private directory (mode 0700). Feed one JSON line from a trusted host credential provider on stdin. Use a dedicated broker and directory per VM. Remove the socket and directory after stopping the process. Keep the policy out of guest files, environment variables, command arguments, and logs.

The following policy is a synthetic example. Its reserved test hostname cannot serve a production API.

```json
{"handle":"agentos_secret_ref://test","url":"https://api.example.test/v1/me","token":"synthetic-test-canary"}
```

Point QEMU's egress channel at the socket. The guest supervisor grants selected sessions access through `agentd run --egress`. Each request on the channel is a single JSON line.

```json
{"handle":"agentos_secret_ref://test","url":"https://api.example.test/v1/me"}
```

The broker accepts only the configured handle and exact HTTPS URL. It verifies the upstream server's certificate and DNS name, sends a GET on port 443 with a host-generated bearer header, and rejects redirects. Guest-supplied headers, methods and other fields are rejected. The host logs decisions to stderr without tokens, URLs, or upstream error text.

A successful reply contains `{"ok":true,"status":200,"body":"example"}`. Denials and upstream failures return `{"ok":false,"error":"denied"}`. Frames for policy and request are limited to 4,096 bytes including the newline. Incomplete or oversized requests close the channel. UTF-8 response bodies are limited to 64 KiB before JSON encoding.

**Trust boundary.** This is an explicit GET broker for one trusted endpoint. The guest's direct egress must remain isolated. The broker rejects literal credential reflections and strips response headers. An upstream that deliberately transforms or discloses credentials remains outside this protection. Grant access only to an endpoint whose entire successful response is safe for the session to read.

The test-only `loopback` example uses the same broker with a process-local test root and connects only to its own temporary loopback port. It returns a body of `{"verified":true}` after checking the configured bearer header on `GET /v1/me`. The production executable has no test-root or endpoint-override flags.

```sh
cargo build --locked --manifest-path crates/secret-proxy/Cargo.toml --example loopback
```
