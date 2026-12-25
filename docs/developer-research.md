# What to optimize for developers and coding agents

## Start with the cost of checking a change

In Stack Overflow’s 2026 survey, 69.3% of 13,648 respondents to the question about time lost to AI mistakes selected plausible but wrong code. Difficult reviews followed at 54.2%, missing context at 49.3%, and invented packages or configuration at 45.1%. These are overlapping responses. They do not measure the fraction of all generated code that fails. [Technology responses](https://survey.stackoverflow.co/2026/technology/data)

In a separate question with 13,162 responses, 76.5% said they run generated work locally, 63.9% compare it with their repository, and 53.0% inspect test or security implications. [AI responses](https://survey.stackoverflow.co/2026/ai/data) DORA’s reported association between AI adoption and lower delivery stability makes a fast, repeatable test loop worth prioritizing. [DORA report overview](https://cloud.google.com/blog/products/ai-machine-learning/announcing-the-2025-dora-report)

Individual reports provide concrete examples. A [Claude Code team-mode report](https://github.com/anthropics/claude-code/issues/23883) describes memory growth with multiple agents. A [Codex issue](https://github.com/openai/codex/issues/14347) asks to retain more useful state across context compactions. A [VS Code remote development issue](https://github.com/microsoft/vscode-remote-release/issues/9663) describes a long delay reopening a container. These are user reports, with no estimate of prevalence or evidence that current versions still exhibit those exact problems.

## What changed in Bonsai

| Developer question | Interface | What to check |
| --- | --- | --- |
| Can I reproduce the failure without letting the command edit my checkout? | `node tools/check.mjs` stages selected text inputs, records their hashes, runs an explicit guest command and discards the branch. | Compare the status, output tails and bounded change previews. Read the source before shipping a change. |
| Can the next worker fit? | `sys.proc.memory` reports headroom, outstanding reservations and active jobs. Set `memory_request_bytes` and `memory_limit_bytes` when spawning. | Measure the real peak of each workload. Reserving less than the hard limit permits overcommit. |
| What survived the restart? | `sys.state.list` and `sys.state.sync` with a private workspace disk. | Check persistence mode, sync before disconnect, reopen the volume, verify the selected checkpoint. |
| Can I investigate after an incident? | Set a fresh host `AUDIT_LOG` path for the MCP bridge and keep its final digest separately. | Check for truncation and kernel ring loss. The trace only covers the installed probes. |
| Does the agent need the whole screen? | `sys.ui.get_tree` with `compact:true`. Opt into `widgets:true` for the focused editable field. | Compare token counts, stale focus rejection and task correctness. Hidden text and complete document access are outside this interface. |

## Open-source choices

These decisions are engineering judgments. Projects in this table were reviewed for design or integration fit. Only the rows marked used are part of the tested implementation.

| Reference | Decision | Effect on the small guest |
| --- | --- | --- |
| [BusyBox](https://busybox.net/about.html), [Alpine](https://www.alpinelinux.org/about/) | Used. Keep shell applets static and pack interpreters and compilers separately. | No package database in the headless base. |
| [Firecracker](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md) | Used. Coordinate one read-only base with RAM-backed workspaces for fan-out. | Keep the VMM and its API on the host. Avoid cloning live credentials or writable volumes. [Clone identity cautions](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/random-for-clones.md) |
| [Niri](https://github.com/YaLTeR/niri), [AccessKit](https://github.com/AccessKit/accesskit), [AT-SPI](https://gnome.pages.gitlab.gnome.org/at-spi2-core/libatspi/) | Used. Window identity and a focused field let a client check state before editing. | Keep graphics and accessibility libraries on the detachable disk. |
| [Playwright MCP](https://github.com/microsoft/playwright-mcp), [Aider](https://aider.chat/docs/repomap.html), [Tree-sitter](https://github.com/tree-sitter/tree-sitter) | Borrow the idea of stable references and limited context. Evaluate syntax-aware repository maps in a developer extension. | No browser, parser bundle or vector database required by PID 1. |
| [Dev Containers](https://github.com/devcontainers/spec), [BuildKit](https://github.com/moby/buildkit) | Evaluate an offline, digest-pinned toolchain cache. Treat lifecycle commands as executable code requiring an operator decision. | Build off-guest and attach only the requested tools. Never mount a Docker socket into an agent session. |
| [Anthropic sandbox runtime](https://github.com/anthropics/sandbox-runtime) | Compare compatibility of real clients with explicit egress grants. | Bonsai accepts a narrowly scoped HTTP request over a Unix socket. Host policy owns the upstream HTTPS request. |
| [libkrun](https://github.com/libkrun/libkrun), [krunvm](https://github.com/libkrun/krunvm) | Candidate alternate host launcher. Require equal isolation, disk and command-completion tests first. | No additional VMM in the guest. |
| [llama.cpp server](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) | Evaluate a separate local model service with per-session quotas. | Measure model memory and KV cache separately. App-server counts alone cannot predict inference concurrency. |

## Next experiments in priority order

1. Run the same repository checks on two branches with pinned toolchain digests. Track time to first actionable failure, repeated setup bytes, and agreement with the developer’s local test suite.
2. Replay measured command memory traces into the scheduler. Compare rejection rate, peak memory, latency and OOM counts for compiler, browser and language-server mixes. Use a bounded queue with cancellation only if retry traffic is material.
3. Estimate a per-task context budget. Return changed paths and test failures first, then fetch selected hunks by identifier. Test on held-out repairs and compare completion quality with full context. [Anthropic’s context engineering guidance](https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents)
4. Run an opt-in local inference comparison with the same model, quantization, prompt lengths and output lengths. Record first-token latency, decode throughput, peak physical memory and tool success. Do not report subprocess concurrency as model throughput.
