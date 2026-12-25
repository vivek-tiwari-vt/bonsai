# Local inference for trusted agents

Use this optional stdio MCP server alongside the VM bridge. A trusted host
controller chooses which text to send and where to save the result. The model
runs once on the host. Guests need no model files, GPU driver, network access
or inference credentials. Model replies are untrusted text. Never automatically
execute them or paste them into shell commands.

## Start

Install the existing MCP SDK with `make tests/external_mcp/node_modules/.package-lock.json`.
Use Node 22 or newer and a dedicated local Ollama installation. The commands
below create a private model cache under the ignored build directory. Use an
unused port. Run the first block in a separate terminal from the project root.
Stop it with Ctrl+C when finished.

```sh
mkdir -p build/inference
HOME="$PWD/build/inference" OLLAMA_HOST=127.0.0.1:19794 OLLAMA_NO_CLOUD=1 \
  OLLAMA_NUM_PARALLEL=2 OLLAMA_MAX_LOADED_MODELS=1 ollama serve
```

Confirm the server reports cloud disabled and the expected loopback address.
The next download is required once. For offline operation use the cached
weights. Start one MCP server per trusted controller by configuring the command
as `node`, its argument as the absolute path to `tools/inference.mjs`, and the
following environment settings.

```sh
export BONSAI_INFERENCE_PORT=19794 BONSAI_MODEL=qwen2.5-coder:0.5b
HOME="$PWD/build/inference" OLLAMA_HOST=127.0.0.1:19794 ollama pull "$BONSAI_MODEL"
node tools/inference.mjs
```

Call `sys.ai.generate` with `{"prompt":"Explain an atomic rename","max_tokens":96}`.
Read the generated text from `content[0].text` and timing and token counters
from `structuredContent`. The first text timing is measured inside the
controller when the upstream stream first contains text. The caller receives
one completed reply. Check `truncated` before using the output.

- The controller selects one local GGUF completion model, checked on startup.
  The default is Qwen2.5-Coder 0.5B on port 11434. Avoid changing the local
  model tag under an active controller. Require a trusted host and daemon.
  Loopback traffic is accessible to other local processes.
- Requests accept up to 3,072 UTF-8 bytes and 1–512 output tokens, default 128.
  The daemon gets a 4,096-token context request, temperature zero and one minute
  of idle retention. Custom model templates can reduce usable context.
- By default at most two generations per MCP server are admitted. Additional requests
  receive an immediate busy error. Retry with bounded backoff. Cancellation
  and the 45-second timeout abort upstream requests. Multiple controller
  processes share daemon resources and do not share an admission counter.
- The server opens no listening port. It accepts no model URL, credentials,
  extra arguments or automatic tool calls. The MCP client is privileged.
  This interface provides no guest-direct access or cross-tenant isolation.

[Ollama local-only operation](https://docs.ollama.com/faq) ·
[Generation API](https://docs.ollama.com/api/generate) ·
[Qwen2.5-Coder model](https://ollama.com/library/qwen2.5-coder:0.5b)

## Budget inference by agent

Enable `BONSAI_INFERENCE_POLICY` on one trusted stdio controller per dedicated
Ollama daemon. Bind each agent ID in the host supervisor. Never forward
an agent's choice of account or give workers the controller's stdio.
Anyone with direct access to Ollama can bypass this controller. Accounting
is in memory for the life of this process. Restarting resets all budgets.

First load the verified local model on the dedicated daemon above. Inspect
its digest and GPU allocation. [Ollama lists loaded models and memory use.](https://docs.ollama.com/api/ps)

```sh
url="http://127.0.0.1:$BONSAI_INFERENCE_PORT"
curl --noproxy '*' -fsS "$url/api/generate" -d \
  '{"model":"qwen2.5-coder:0.5b","options":{"num_ctx":4096},"keep_alive":"5m","stream":false}'
curl --noproxy '*' -fsS "$url/api/ps"
export BONSAI_INFERENCE_POLICY='{
  "digest":"4ff64a7f502a08b7616edb8ca0a79eb1853fc363d842b7df4b46915d11a3fb09",
  "slots":2,"inputMicros":1,"outputMicros":2,
  "agents":[
    {"id":"editor","slots":1,"priority":90,"outputTokens":2048,"spendMicros":50000,"maxVramBytes":1073741824},
    {"id":"index","slots":1,"priority":10,"outputTokens":512,"spendMicros":10000,"maxVramBytes":1073741824}
  ]
}'
node tools/inference.mjs
```

Use the approved model manifest digest. Before each decode the controller
requires exactly one loaded model with the expected tag and digest,
4,096-token context, and a positive `size_vram` at or below that agent's
limit. Missing telemetry, expired residency, CPU-only execution and excess
usage block dispatch. Reload the model separately after idle eviction.
This checks the daemon's reported allocation for the shared model. It cannot
partition GPU memory, measure other applications, or prevent changes
after sampling. The llama.cpp socket mode rejects this policy because it
lacks equivalent telemetry.

- Call `sys.ai.generate` with `{"agent":"editor","prompt":"Explain rename","max_tokens":32}`.
  A policy allows 1–512 unique accounts and requires a known ID. Global
  and per-account slots are 1–2. Up to 32 generations can wait, highest
  priority first (0–100), FIFO at equal priority. Saturated accounts
  are skipped. The 45-second deadline includes queueing. Running decodes
  continue even if a higher priority request arrives.
- Prices are local accounting units in integer millionths of a dollar per
  token, with input from 0 to 1 billion and output from 1 to 1 billion.
  They model cost without contacting a billing service. Each queued or
  active request reserves its full output limit and the price of 4,096
  input tokens plus the full output. Budget checks include concurrent
  reservations. Set `inputMicros` to zero for output-only pricing.
- Completed requests settle against the daemon's input and output counters.
  Cancellation before dispatch or a failed GPU check releases the reservation.
  A lost, malformed or cancelled reply after dispatch charges the maximum.
  Exact reply reuse stays within one account. Joined calls and hits incur
  no additional charge. Prefix handles remain shared within the controller.
- Call `sys.ai.budget` with `{"agent":"editor"}` to see policy, `active`,
  `queued`, `heldTokens`, `heldMicros`, `usedTokens` and `spentMicros`.
  Fresh completions include `vramBytes`, `chargedMicros` and `queueMs`.
  `totalMs` measures generation only and excludes admission checks.

### Return CPU capacity while waiting

Use [generateForJob](../tools/inference-job.mjs) with two connected MCP
SDK clients and the current job ID and PID from `sys.proc.inspect`.
Start the job unlocked with `cpu_reserve_millicores` enabled and choose
an idle timeout that covers the request. [Scheduling](scheduling.md)
describes reservations and borrowing.

```js
import { generateForJob } from "./tools/inference-job.mjs";
const result = await generateForJob(guestClient, job, inferenceClient,
  {agent:"editor",prompt:"Explain rename",max_tokens:32}, abortSignal);
```

The helper enters `sys.proc.wait_model` before queueing, pins the job to
its CPU reservation and clears the wait in `finally`, including on error
or cancellation. A failed entry prevents generation. A failed resume throws.
The guest wait expires after 60 seconds if the host disappears. Clearing
the wait restores eligibility for CPU borrowing. It does not wake a frozen
job or extend its idle lease. Use one outstanding call per job.

### Verification on Apple M2

`make verify-inference` runs offline fixtures for priority, quotas,
cancellation, missing telemetry, overload and recovery. For a live run,
preload the model as above and run `node tests/inference/budget-live.mjs`.
It starts a fresh controller with its own test policy. Add
`BONSAI_TEST_GUEST=1 ACCEL=hvf` on a Mac with a built guest for the wait check.

[Four runs](benchmarks/v8/inference.jsonl) on an 8 GiB M2 used preloaded
Qwen2.5-Coder 0.5B, Ollama 0.20.2 Metal and two agents with one slot each.
All 128 requests returned 12 tokens each. Per-account token and spend totals
matched all replies. The controller refused all four over-limit probes against
805,522,944 bytes of reported GPU allocation. Thirty-two simultaneous requests
completed in 4.575–8.199 seconds per batch (median 5.583). Aggregate throughput
ranged from 46.83 to 83.94 output tokens/s. The separate disposable
single-vCPU 128 MiB ARM guest reported a 20-millicore reservation during a
7-token generation and cleared the wait afterward. The batch timings exclude
daemon startup, model loading and the guest check.

## Share non-sensitive context and replies

Start a separate controller per trusted project and model revision.
Set `BONSAI_INFERENCE_CACHE_SECONDS=60` on the server to enable sharing
for one minute. Values 1–300 are allowed. Zero is the default and disables
the extra tool and parameters. Pass only non-sensitive, intentionally shared
material. Never store credentials or secrets. The controller does no automatic
secret detection.

1. Call `sys.ai.context` with `{"text":"Project rules and a selected source excerpt"}`.
   Pass the returned `structuredContent.context_id` to trusted workers.
2. Workers call `sys.ai.generate` with a `prompt` and this `context_id`.
   The controller sends the stored prefix, two newlines and the prompt to
   the model. The combined UTF-8 length must fit 3,072 bytes. Use a fresh
   context after repository changes. Missing or expired handles fail closed.
3. Set `reuse:true` for an identical non-sensitive request that may reuse a
   previous completion. This is independent of the optional prefix. The
   cache key includes the model tag, context ID, complete rendered input
   and output limit. Do not change the tag's underlying model during a session.
   A shared prefix saves transfer into the controller. The default Ollama
   path makes no claims about engine KV reuse for different prompts.

Each server holds up to 16 prefixes and 16 completed replies in RAM.
Entries expire from insertion and evict oldest first. The server retains
the prefix and eligible reply text. It uses a digest for the reply key.
Failed, incomplete, length-truncated and over-16-KiB replies are excluded
from storage. A maximum of 32 callers, including cancellations, may share an active
generation. One cancellation leaves the other callers running. When the
last leaves, the controller aborts that upstream call.

Read `structuredContent.cache` for `miss`, `joined` or `hit`. Reused results
report zero generation tokens and `reusedTokens` with the original output
count. Timings measure the current call. The controller writes no cache
files. Closing it drops all entries. Host swap, external logging and the
inference daemon's own retention settings are independent. Same-controller
agents can infer whether input has been seen through the hit indicator.
Never share a controller across trust domains.

Run `node tests/inference/cache.mjs` against the dedicated model service.
The [Apple M2 measurement](../tests/inference/cache-m2.jsonl) used one
generation for two simultaneous identical requests. With the model initially
unloaded but locally installed, the pair completed in 2,206.72 ms. The
following 100 hits took 0.14 ms median and 3.25 ms p95 including the MCP
round trip. This measures exact reply retrieval only.

## Reuse prompt tokens across different questions

To share an engine's key/value state for a trusted project, use the optional
[llama.cpp server](https://github.com/ggml-org/llama.cpp/blob/b13710/tools/server/README.md)
on a private Unix socket. This mode replaces the Ollama endpoint while
retaining the same MCP tools. The guest image and guest permissions are unchanged.

Use a dedicated server, directory and controller per project. Keep the
parent directories private and use a trusted model and executable. The
controller requires a canonical directory owned by its user with mode 0700
and a socket owned by that user. It checks the endpoint identity and a single
matching local GGUF model with a context of at least 4,096 tokens. Local
processes with the same privileges can still use the socket. Never share
the daemon between tenants or expose the socket to a guest.

Install [llama.cpp b13710](https://github.com/ggml-org/llama.cpp/releases/tag/b13710)
on the host. The tested macOS ARM64 archive had SHA-256
`b7230e12bf630c17c6a152aed77c5c9f9e2e154203013c0e54d5c1be7febb55d`.
The following example uses the previously installed Qwen model from the
private Ollama directory. Verify the bytes before loading.

```sh
umask 077
folder=$(mktemp -d "$(pwd -P)/build/kv.XXXXXXXX")
export BONSAI_KV_SOCKET="$folder/model.sock" BONSAI_MODEL=qwen2.5-coder:0.5b
export BONSAI_INFERENCE_CACHE_SECONDS=300
hash=20693aeb02c63304e263a72453b6ab89e1c700a87c6948cac523ac1e6f7cade0
model="build/inference/.ollama/models/blobs/sha256-$hash"
echo "$hash  $model" | shasum -a 256 -c - || exit 1
llama-server --offline --host "$BONSAI_KV_SOCKET" -m "$model" --alias "$BONSAI_MODEL" \
    --no-webui --no-slots -np 1 -c 4096 --cache-ram 0 &
engine=$!
trap 'kill "$engine" 2>/dev/null || true' EXIT
# After the server reports that it is listening, run the local benchmark.
node tests/inference/kv.mjs
```

To use the service in production tooling, pass the same three exported
variables to `node tools/inference.mjs` while the engine is live. Restart
both for a different project or model. Use a socket path of at most 103 bytes. Without a
positive cache lifetime the server rejects the KV configuration.

Pass a shared `context_id` to request `cache_prompt` for the rendered prompt.
The one engine slot serializes requests, keeping the last prefix available.
Plain requests disable prefix lookup. An intervening request can replace
the slot. The engine may retain tokens from any request until replaced or
stopped. Controller TTL and eviction only govern handles and exact replies.
Exit the engine to end its session. Keep secrets out of prompts and logs.

Every decoded reply reports `kvReusedTokens` and `evaluatedTokens` from engine
timings. Their sum must match `promptTokens`. This path returns a complete
response with `firstTextMs:null`. Check `prefillMs` separately from `decodeMs`.
Leave `reuse` false to require fresh decoding. Exact hits and joined calls
skip additional engine work and omit these KV counters.

### M2 prefix benchmark

The [raw run](../tests/inference/kv-m2.jsonl) records an initial request
separately (1,223.24 ms), followed by 12 distinct questions on one synthetic
price list. Each question ran once per mode. The two modes alternated and
successive questions differed. All 25 requests generated new output.

| Median across 12 questions | Full prompt | Shared context |
| --- | ---: | ---: |
| Reused prompt tokens | 0 | 874 |
| Evaluated prompt tokens | 890 | 16 |
| Prompt processing | 413.18 ms | 24.61 ms |
| Controller generation time | 436.18 ms | 49.01 ms |

The measured 8.9× ratio applies to short answers and a long common prefix.
The slowest shared call took 279.91 ms. The trial excludes process and model
startup and makes no prediction about longer responses or answer quality.

## Verify and measure

Run from the project root with the settings above. The first check only uses
an ephemeral loopback fixture. The next two need Ollama and the local model.
The final check also needs a built guest, an accelerator and QEMU as described
in the [project README](../README.md). It generates two prompts from separate
VMs, sends them through one shared controller, and verifies each saved reply.

```sh
node tests/inference/verify.mjs
node tests/inference/bench.mjs
node tests/inference/burst.mjs
node tests/inference/guests.mjs
```

### Measured on Apple M2, 8 GiB

[Raw measurements](../tests/inference/m2.jsonl) used Ollama 0.20.2 Metal and
Qwen2.5-Coder 0.5B Q4_K_M. Model download size was 397,821,516 bytes. Ollama
reported one loaded model of 805,522,944 bytes. This is daemon accounting and
excludes other runtime and operating system memory.

| Workload | Time to complete | Aggregate output tokens/s |
| --- | ---: | ---: |
| First request after model installation | 24,911.82 ms | 2.57 |
| One warm request, median of three | 804.92 ms | 79.51 |
| Two simultaneous warm requests, median of three pairs | 980.41 ms | 130.56 |

Times include the full MCP call after connecting. The first load includes
Metal initialization. The three warm single calls had median time to first
upstream text of 140.92 ms. The ten numbered Python prompts used 52–53 input
tokens and hit the 64-token generation cap. These observations measure speed
only. No inference quality or code correctness score is implied.

The separate 128-call burst completed two generations and rejected 126 calls
as busy within 14 ms. A subsequent call succeeded. The two-VM check initially
hit a guest socket readiness race on the previous image (root digest prefix
`6937fa65`). A repeat on that image completed both round trips. The guest
now publishes the ready socket after the listener is bound. The rebuilt
image (`b799f556`) completed three more pairs of simultaneous VMs, each
returning both model responses to the correct guest. These are the final
three rows of the measurements.
