# Bonsai v7 measurements

Apple M2, 8 GiB, macOS ARM64, QEMU with HVF, Linux 6.12.123. This run focuses on [per-agent CPU control](../../scheduling.md#set-a-budget-per-subagent), file handling and same-host comparisons. [v6 boot and Firecracker results](../v6/README.md) remain historical. [Artifact hashes](SHA256SUMS) · [Selected test output](verification.txt)

## Live resource control

Bonsai uses Linux cgroup v2. A job has one process tree including the launcher and all workers. The operator selects a live guest PID and confirms the job ID, then updates the CPU ceiling or weight. Only the registry selects the cgroup. An optional lock lasts until the job exits. Weight divides available cycles under contention. A quota limits how much CPU time a job can consume each 100 ms. Neither represents guaranteed host capacity. [Kernel documentation](https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html)

[The VM test](../../../tests/external_mcp/resources.mjs) ran two busy children inside different jobs on a single vCPU. It checked the actual cgroup files, changed quotas without restarting the workers, modified one while frozen and prevented a later override. The test also checked cross-job PID rejection, completed jobs, task limits, environment cleanup and weights. The table reports median CPU usage in millicores over 1.5 second windows. One vCPU is 1,000. Period boundaries can cause small differences between the cap and a short wall-clock sample.

| Test across [five VMs](controls.jsonl) | Job A | Job B |
| --- | ---: | ---: |
| Initial caps of 150 / 650 | 151 | 652 |
| Swapped and locked caps of 650 / 150 | 649 | 150 |
| Separate pair with equal ceilings and weights 100 / 400 | 200 | 799 |

## OS comparison

[30 rotations per image](release-latency.jsonl) on the same installed VMM, one vCPU, 128 MiB and identical Linux kernel. Values are milliseconds from VM launch. [The comparison images](../../../tests/benchmarks/baselines.sh) use a minimal script to mount filesystems and run `true` directly. Bonsai starts its control plane and recorder and runs `true` in a new isolated session. No host restart or cache eviction. The shell comparison uses a private console with no external bridge.

| System | Root bytes | Shell median | Shell p95 | Command median | Command p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Static BusyBox | 770,048 | 37.07 | 41.60 | 39.63 | 44.35 |
| Alpine 3.25.1 | 4,743,168 | 38.91 | 46.69 | 41.52 | 49.38 |
| Bonsai | 2,211,840 | 43.33 | 48.01 | 49.27 | 53.70 |

The headless Bonsai root is 53.4% smaller than Alpine and 2.87 times the size of the BusyBox fixture. Its median shell took 4.43 ms longer than Alpine. Its first isolated command took 7.75 ms longer than Alpine's direct command. The base grew by 8 KiB from v6. Kernel and optional runtimes are separate.

The developer guest used 256 MiB, Python 3.14.11 and Node 26.15.1. Across 30 launches from the external SDK, time through connection was 88.12 ms median and 100.32 ms p95. The first completed Python `pass` reached 139.15 ms median and 151.90 ms p95. These clocks include the Node client transport and guest agent stack. They use installed files. They do not establish a sub-100-ms first installation.

A separate [100-sample warm run](warm.jsonl) on one already running developer VM measured median times of 1.05 ms for `true`, 12.87 ms for Python and 22.95 ms for Node. In the first 30 warm samples these medians were 2.11, 12.82 and 23.03 ms. Node peaked at 217 ms in the repeat. The [development build](first/latency.jsonl) has its own measurements.

## 128 concurrent jobs

The [development sweep](first/stress.jsonl) passed all 72 batches at 8, 16, 32, 64, 96 and 128 jobs. We repeated the [12 largest batches](release128.jsonl) after the file and bridge changes on the final binaries. On each 128-job batch, job 129 was refused and 128 distinct live PID and ID pairs were checked. The operator then applied a different ceiling to each process tree and locked it. Across both series, all 3,072 changes succeeded, all 24 excess jobs were rejected and no event loss was reported. The default is eight jobs. 128 is the configured maximum. No paid inference or live model concurrency was measured.

Each guest used four vCPUs and 2 GiB. The following are medians over three final batches, in ms. The list request follows inspection, so the registry has already resolved the PIDs. Updates are sequential SDK calls, each with a fresh PID check.

| Workload | All 128 ready | List 128 jobs | Update and lock 128 jobs |
| --- | ---: | ---: | ---: |
| Shell | 168.14 | 0.52 | 24.84 |
| Python | 835.54 | 0.64 | 23.70 |
| Node.js | 1,354.91 | 0.63 | 26.40 |
| Offline Codex RPC | 1,262.38 | 0.53 | 21.84 |

Across all 12 final batches, list latency was 0.59 ms median and 0.72 ms maximum. Updates took 24.21 ms median and 82.92 ms maximum. These jobs are waiting at a barrier during updates. The two-job CPU test above measures enforcement under contention.

## Bridge reliability

Current external MCP guests announce bridge readiness and never start the root shell. Private console guests still boot it. The SDK and integrated desktop tests checked that the bridge worked and no shell prompt appeared. A negative test omitted the required VirtIO port. PID 1 refused startup, triggering the expected guest panic. Explicitly selected older images may still use the old shell fence.

A [126-second idle check](idle.jsonl) used the high-capacity image. An inspected, frozen and locked job kept its PID and policy through a gap longer than the bus's 120-second socket timeout with zero CPU usage delta. The bus continues to time out partial frames. During a separate SDK teardown a disposable QEMU VM outlived its controller and had to be stopped manually. The host now gives a volatile guest one second after SIGTERM before forcing it to exit. A local process fixture ignoring SIGTERM verified the deadline. Guests with a writable workspace are excluded. The integrated, persistence, audit, SDK and resource checks passed after this change.

## File transfer and search

[Before](before-1.jsonl), [second](before-2.jsonl) and [third](before-3.jsonl) runs used the previous v6 root matching its published hash. The [final](release-1.jsonl), [second](release-2.jsonl) and [third](release-3.jsonl) v7 runs used the updated guest and bridge. Each run checked 8,192 files, UTF-8 paging, skipped entries, search and a branch diff. Each direction has 768 total batches of 32 one-KiB files. These sequential same-day runs include host noise.

| Operation | v6 median | v7 median | Change |
| --- | ---: | ---: | ---: |
| Batch write, MiB/s | 16.89 | 17.32 | +2.6% |
| Batch read, MiB/s | 21.69 | 22.43 | +3.4% |
| Filename lookup, ms | 6.00 | 5.49 | −8.5% |
| Literal search over 8 MiB, ms | 52.83 | 49.01 | −7.2% |

The transfer path avoids cloning large JSON replies and an extra executable launch per request. File operations still run after namespace creation, privilege drop and syscall filtering. The internal `mcp-sysbus --workspace` helper moved into the isolated agentd session. The public MCP calls are unchanged. Searches reuse scratch space and postpone C string construction until opening a file. The [first iteration](first/after-1.jsonl) with just the allocation changes reached 16.51/21.45 MiB/s over [three](first/after-2.jsonl) [trials](first/after-3.jsonl). Before the final bridge fixes a [second iteration](final-1.jsonl) reached 17.82/23.07 MiB/s over [three](final-2.jsonl) [trials](final-3.jsonl). The table uses the final binaries.

## Public comparisons

The closest public analogue to the developer test is a new sandbox through completion of a Python no-op. Wasmer's [published measurements](https://github.com/wasmerio/wasmer-sdk/blob/main/benchmarks/sandboxes/RESULTS-2026-09-01.md#end-to-end-python-no-op) report median times of 25.05 ms for local Wasmer, 281.12 ms via the Docker CLI, 807.41 ms for E2B and 1,228.54 ms for Modal V2. That vendor study used a different Mac, Python versions, cached artifacts and remote network calls for cloud services. These figures provide context only. A controlled comparison would need the same host, region, payload, dependencies and isolation requirements.

Bonsai exposes process-tree controls through the same MCP service that manages writable branches, freeze and rollback. The underlying controls are widely available. [Docker](https://docs.docker.com/reference/cli/docker/container/update/) can change container limits live. [Modal](https://modal.com/docs/sdk/py/latest/Sandbox) supports sandbox CPU and memory requests with limits. [E2B](https://docs.e2b.dev/template/resizable) chooses sandbox size at creation or resume. Separate VMs are still appropriate for separate trust domains.

## Reproduce

Build the current kernel, guest, developer image, baseline images and offline Codex image using [the project instructions](../../../README.md). Set `ACCEL=hvf` and `QEMU` to the installed small QEMU binary on a matching Mac. Run timed series separately.

```sh
make verify-resources
node tests/external_mcp/latency.mjs > build/latency.jsonl
node tests/benchmarks/report.mjs build/latency.jsonl
CONTEXT_BATCHES=256 node tests/external_mcp/context.mjs > build/files.jsonl
WORKLOADS=shell,python,node,codex node tests/external_mcp/stress.mjs > build/jobs.jsonl
node tests/benchmarks/report.mjs build/files.jsonl build/jobs.jsonl
```
