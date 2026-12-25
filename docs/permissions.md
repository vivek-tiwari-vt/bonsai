# Preview and approve a single HTTPS request

The host operator can inspect exactly what a denied request would require
without connecting to a server or loading a credential. Start from a
non-sensitive request supplied by the controller. The broker keeps the
destination out of its denial logs. Never place private data in a URL,
including a query string. The preview displays the URL in full.

From the repository root, build the host binary. This uses the same target
directory as the Makefile.

```sh
export CARGO_TARGET_DIR="$PWD/build/host-target"
cargo build --locked --manifest-path crates/secret-proxy/Cargo.toml
broker="$CARGO_TARGET_DIR/debug/secret-proxy"
printf '%s\n' '{"handle":"agentos_secret_ref://test","url":"https://api.example.test/v1/me"}' |
  "$broker" --preview
```

The preview JSON contains `approved:false` and a `grant` with the handle,
exact URL, method GET, one use, response byte limit and `expires_at` in
Unix seconds. The default limit is 65,536 bytes and the default lifetime
is 300 seconds. A preview rejects credential fields. It grants no access.

1. Verify the exact hostname, path, query, handle, expiry and byte limit
   against the task. Confirm the account can disclose the complete response
   to the guest. The host can lower the limit or shorten the expiry.
2. Only after an operator decision, have the trusted host controller set
   `approved` to true. Feed this reviewed JSON on one line to
   `secret-proxy --approve SOCKET`. The second line must be a JSON string
   containing the bearer value from the host credential provider. Keep the
   pipe private. Never let a guest supply approval or the credential.
3. Attach the new socket to a fresh VM, grant egress only to the intended
   task and repeat that check. See the [broker protocol](../crates/secret-proxy/README.md).
   Stop the broker when the task finishes and remove the private socket.

The existing host policy form also enforces one use and five minutes. A
mismatched request is denied without consuming the grant. The first match
spends it before dispatch, including on upstream errors. The broker checks
both wall time and a monotonic deadline and checks expiry again before
dispatch and release. Expiry cannot undo a request already sent. An operator
who starts a new broker can issue a new grant. Approval is local to a trusted
host process. It is neither a signed receipt nor a cross-process replay ledger.
All sessions with access to the same egress channel compete for that one use.

## Verify offline

Run these commands with the target directory configured as above. This uses
synthetic inputs and a dedicated loopback TLS server.

```sh
cargo test --locked --manifest-path crates/secret-proxy/Cargo.toml
cargo build --locked --manifest-path crates/secret-proxy/Cargo.toml --example loopback
node crates/secret-proxy/tests/approved.mjs
```

The test uses the real preview command, then supplies a synthetic operator
approval to the loopback example. It checks a changed destination, an approved
response, rejection under a one-byte body cap, 256 repeated calls after
consumption and absence of the fixture token and URL in the decision log.
