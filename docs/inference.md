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
- At most two generations per MCP server are admitted. Additional requests
  receive an immediate busy error. Retry with bounded backoff. Cancellation
  and the 45-second timeout abort upstream requests. Multiple controller
  processes share daemon resources and do not share an admission counter.
- The server opens no listening port. It accepts no model URL, credentials,
  extra arguments or automatic tool calls. The MCP client is privileged.
  This interface provides no guest-direct access or cross-tenant isolation.

[Ollama local-only operation](https://docs.ollama.com/faq) ·
[Generation API](https://docs.ollama.com/api/generate) ·
[Qwen2.5-Coder model](https://ollama.com/library/qwen2.5-coder:0.5b)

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
