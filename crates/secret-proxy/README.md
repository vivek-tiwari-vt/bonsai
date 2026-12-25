# Bonsai host credential broker

Build and test this crate separately on the host. The tests use a local TLS server, an ephemeral certificate and synthetic credentials.

```sh
cargo test --locked --manifest-path crates/secret-proxy/Cargo.toml
cargo build --locked --manifest-path crates/secret-proxy/Cargo.toml
```

Run `secret-proxy SOCKET` with a new socket path in a private directory (mode 0700). Feed one JSON line from a trusted host credential provider on stdin. Use a dedicated broker and directory per VM. Remove the socket and directory after stopping the process. Keep the policy out of guest files, environment variables, command arguments, and logs.

Every broker now permits a single matching request within five minutes.
The first matching attempt consumes its grant even if the upstream fails.
For an interactive decision use [permission preview and approval](../../docs/permissions.md).
The static startup form below is for an already authorized host policy.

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

## Local HTTP clients

The same guest grant socket also accepts a single HTTP/1.1 GET from a
client that supports Unix domain sockets. For example, with curl installed
in an optional guest image, use

```sh
agentd run --egress curl --disable --noproxy '*' --fail --http1.1 \
  --unix-socket /dev/agentos-egress.sock \
  -H 'Authorization: Bearer agentos_secret_ref://test' \
  http://api.example.test/v1/me
```

The local HTTP request stays inside the guest over AF_UNIX. The guest
translates the Host, path and opaque bearer handle to the same bounded
JSON request as `agentctl fetch`. TLS and credential injection occur on
the host. No guest TCP listener, DNS query, CA installation or HTTPS
interception is needed. An application must explicitly select the socket.

The client must send exactly one Host and Authorization header, a path
beginning with a slash and no body. Accept, Accept-Encoding, User-Agent
and Connection are tolerated and discarded. Other headers and methods
are rejected locally. Large or incomplete frames can close the connection.
The host policy still requires an exact match. HTTP clients receive the
successful UTF-8 body with a text/plain content type or an empty error
response. Local protocol errors return 400. The broker's generic denials
return 403. Each connection closes after one request.

`make verify-http` uses the stock Node.js HTTP client in a developer guest
to check an ungranted session, three policy denials, a rejected POST and
one authenticated TLS request to the loopback fixture. Only the host test
process receives the synthetic secret.
