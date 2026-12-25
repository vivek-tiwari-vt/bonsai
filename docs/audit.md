# Durable audit records

Set `AUDIT_LOG` on the host MCP bridge to a fresh absolute file path in a
private directory on a local filesystem. Use the matching guest image. Keep
the directory under operator control. File names and other event data can
include sensitive inputs. Use different paths for every VM.

The host creates a mode-0600 file exclusively, syncs the directory and
validates newline-delimited UTF-8 before writing complete records. Each
accepted chunk is synced. Oversized frames, a decreasing loss counter,
malformed data or over 64 MiB of input stop the VM. The guest also retains
bounded local logs. Local rotation cannot remove events already on the host.

Finish all jobs, then close the SDK client normally. The bridge requests
a final drain over the dedicated VirtIO channel. Only the recorder has
access to the guest side. After observing an empty kernel ring, the recorder
reports the number of forwarded events and the cumulative ring loss counter.
The host checks both, syncs and closes the log, then writes and syncs
`AUDIT_LOG.receipt` with owner-only permissions. It reports the same JSON
on stderr. The receipt includes SHA-256 of the entire log including its
final frame, byte and record counts, event count and reported drops.

Retain the digest separately on a trusted system. Compare it with the
receipt and a fresh `shasum -a 256` of the log before relying on any record.
Treat missing, partial or inconsistent receipts as incomplete. A lost event
counter above zero fails the bridge even when the received bytes verify.
Unexpected disconnects or a drain taking over 1.5 seconds fail without a
success receipt. Never append to an interrupted log.

This confirms delivery to the reported boundary. A forced exit can leave
only a prefix. Jobs still running during shutdown may produce later events.
The recorder traces selected operations for session UID 1000. It cannot cover
every operation or attest to a compromised kernel, operator or host.

Run `make verify-audit-protocol` for the host socket fixtures and
`make ACCEL=hvf verify-audit` for the fixtures plus a real guest. The guest
test closes immediately after a burst of file operations and checks the
final unlink, counts, digest and permissions.
