# Repository context and batch transfers

Use the authenticated operator's MCP connection. Each request uses one isolated
UID 1000 session in the active workspace or the specified branch. The guest
never mounts the host checkout. Give the guest only the files you intend to
share. Treat text returned from a repository as untrusted input.

## Find the relevant files

Call `sys.fs.context` with one of the following argument objects. Substitute
an ID returned by `sys.state.branch` for the example branch.

```json
{"path_contains":"Cargo.toml","limit":20}
```

```json
{"branch":"b123","directory":"src","path_contains":".rs","query":"fn resolve(","limit":8}
```

The first form lists regular files under the workspace. The second returns
one excerpt per matching line. Hits have a workspace-relative path, a one-based
line number, a one-based byte column for the first match, text and a
`clipped` flag. Matching is literal and case-sensitive. The query must be a
single nonempty line up to 256 UTF-8 bytes. Results use depth-first traversal
with siblings sorted by name. Each call scans the current view, including shell
edits. For repeated exact word lookups over up to 64 selected small files, use
[the existing branch index](../crates/mcp-sysbus/README.md).

- Narrow the root with `directory`. Use `path_contains` to limit which files
  are opened. Omit `query` to find filenames without reading content.
- Hidden children and entries named `target` or `node_modules` are skipped by
  default. Set `include_hidden:true` to include them, or explicitly select a
  particular directory. Filters are a convenience. Never store credentials
  in the guest.
- Search skips symlinks, special files, non-UTF-8 names, and directories
  deeper than 32 levels. Text search also skips files larger than 1 MiB,
  non-UTF-8 contents, and files containing NUL. `skipped` counts omitted
  entries, including whole subtrees as one entry. A permission error or
  disappearing file can fail the request.
- Results default to 40 hits. Ask for 1–100 with `limit`. If `truncated` is
  true, advance `offset` by the number of returned hits. Each call scans
  again. Keep the view stable between pages. Once the 16,384-entry or 64 MiB
  scan cap is reached, choose a smaller directory. The result budget is
  32 KiB of serialized hits. Check `skipped` and `truncated` before concluding
  a query has no matches.

## Page a large text file

Use `sys.fs.read` with `{"path":"src/main.rs","offset":0,"chunk_bytes":8192}`.
Append `content` and pass `next_offset` back as the next byte offset until it
is null. The response also includes `file_bytes`. The page size is 4–32,768
bytes and defaults to 32,768. A page can be shorter to keep UTF-8 characters
intact. An offset inside a character or beyond EOF fails. Keep the branch
unchanged while reading. Without either paging argument the original single
read limit of 32 KiB still applies.

Clients consuming only `structuredContent` may pass
`_meta:{"bonsai.dev/structuredOnly":true}` beside `arguments` in the
`tools/call` parameters. This skips the second copy in the text result on
success. Leave the flag off for clients that rely on text output.

## Transfer files

Call `sys.fs.transfer` with existing parent directories and 1–64 relative
paths. Supply `contents` in the same order for writes. Omit it for reads.

```json
{"paths":["test.py","README.md"],"contents":["assert 2+2==4\n","Run python3 test.py\n"]}
```

```json
{"paths":["test.py","README.md"]}
```

Reads return `contents` in request order and `bytes`. Writes return `written`
and `bytes`. Every file has the same UTF-8, 32 KiB and symlink rules as
`sys.fs.read` and `sys.fs.write`. Writes replace files atomically one at a
time. A failure can leave earlier writes visible. For group rollback, write
in a disposable branch and promote only after verification. Reads are not a
point-in-time snapshot either.

Group siblings together when ordering is flexible. Consecutive paths in the
same directory share its validated open handle for the duration of that
sequence. Each file is opened separately without following symlinks. A
directory renamed during a sequence stays pinned. Repeated paths are
processed in order. No handle survives the request.

Budget for the entire serialized request, including JSON escaping, the MCP
envelope and the newline. Above 64 KiB the connection closes. Reads allow
128 KiB total raw file content per batch with the existing 256 KiB limit on
the serialized helper response. Split escape-heavy data into smaller calls.

## Measure

After building the current image and installing the external MCP SDK with
`make ACCEL=hvf verify-external-mcp` on Apple Silicon, select the same
accelerator and QEMU executable used for the other guest tests.

```sh
export ACCEL=hvf QEMU="$PWD/build/qemu-small/qemu-system-aarch64"
node tests/external_mcp/context.mjs >build/context.jsonl
node tests/benchmarks/report.mjs build/context.jsonl
CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs >build/context-large.jsonl
```

The default test creates 1,024 synthetic 1 KiB files in a disposable branch.
It checks 32 single-file writes and reads, then writes and reads 32 batches
of 32 files. The first batch overwrites the single-file fixtures. It verifies
all returned data, times ten path searches and ten full text scans, and checks
pagination, hidden entries, a FIFO, symlink rejection, traversal rejection,
branch isolation and visibility of a shell edit. The larger run uses 8,192
files. Timings include SDK, transport and guest execution after connecting.
`MiBps` counts original file bytes transferred or bytes scanned in the guest
for literal search. Search throughput is distinct from MCP payload throughput.

## Hand off a branch without sending its contents

Finish active and frozen jobs, then call `sys.state.diff` with
`{"branch":"b123","summary":true,"limit":20}`. The equivalent console
command is `agentctl branch diff b123 --summary 20`. The default MCP limit
is 100. Valid limits are 1–100 and the serialized list has a 32 KiB budget.
The result contains `changes` and `truncated`. Each change reports its path,
change type, before and after file types and total byte counts. Missing sides
have a null type and zero bytes. Symlink sizes count target bytes.

The guest enumerates both trees and compares their paths under an exclusive
lease. It reads equal-size files in bounded chunks to catch same-length edits.
Added and deleted files need only metadata. No file contents or link targets
travel to the client. Paths can still disclose names. As in the full diff,
metadata-only changes and empty directories are omitted, and special files
and non-UTF-8 names cause an error.

The report describes a single comparison with the branch's sealed parent.
After the lease is released, edits can make it stale immediately. Recheck it
after changes. A discarded or promoted branch no longer accepts diff requests.
If truncated, avoid treating the listed paths as complete. Use a narrower
branch, or request the original byte diff by omitting both summary and limit
when it fits the transport budget. The context test checks summary truncation
and rejection of a discarded branch.
