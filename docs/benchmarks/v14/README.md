# Cold launches with staged file reads

**384 of 400 fully fresh launches met the 100 ms end-to-end deadline under load, up from 343 of 400 in [v13](../v13/README.md). The strict gate still fails.** Median elapsed time was 76.75 ms, p95 was 97.73 ms and the slowest launch took 211.27 ms. Five attempts exceeded 100 ms before the first VMM timestamp, down from 19 in v13.

The direct HVF installer now issues a bounded asynchronous read hint after each successful file copy. This lets APFS start fetching the kernel and root before the VMM loads them. The timer includes the requests. The guest, the signed hypervisor executable and their checks are unchanged. A byte-identical rebuild also keeps the existing benchmark runner inode. A new runner or a new VMM can still incur a first-execution delay.

## Loaded results

| Staged on each attempt | Shell under 100 ms | Total under 100 ms | Total median, ms | Total p95, ms | Total max, ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| [All three files, default A](loaded.jsonl) | 96/100 | 92/100 | 83.02 | 103.47 | 153.24 |
| [All three files, default B](repeat.jsonl) | 96/100 | 96/100 | 80.70 | 97.42 | 206.37 |
| [All three files, ordinary executable copy](ordinary.jsonl) | 97/100 | 97/100 | 77.82 | 97.67 | 211.27 |
| [All three files, utility priority for competing guest](utility.jsonl) | 99/100 | 99/100 | 59.57 | 69.08 | 107.80 |
| [New kernel and root, installed launcher](images.jsonl) | 100/100 | 100/100 | 39.69 | 50.51 | 73.15 |
| [All files installed](installed.jsonl) | 100/100 | 100/100 | 41.48 | 51.95 | 68.41 |

The first four rows form the full-install result. For repeated guest updates with a trusted, unchanged host launcher, the fifth row measures the faster path. Every launch still creates a VM from scratch. Setup across the two default series took 2.24 ms median. Staging took 2.03 ms median.

Apple M2, 8 GiB, macOS 27.2.1. Each measured guest used one vCPU, 128 MiB and new RAM. A separate four-vCPU guest ran 128 busy workers with distinct cgroups throughout each series. Each worker made measurable CPU progress. All launches used disposable, trusted fixtures. The tested HVF profiles still fail the default ARM64 CPU admission policy. These measurements cannot qualify a host.

Total time starts before staging and launching the benchmark runner. It ends on receipt of the shell-ready notification after MCP readiness. The strict gate requires the memory and functional probes too. New paths and inodes for all three files exercise repeated installations of the same signed program. APFS clones may share cached pages. No snapshot, preparatory VM, pre-execution or retry is used. A new link, download or host restart is a different experiment.

The first invocation of the newly compiled runner is [round 1 under load](loaded.jsonl). It reached the shell in 64.35 ms but took **150.49 ms end to end**. The [five idle trials](first.jsonl) were run after the loaded tests. Their filename follows the v13 replay convention.

## Experiments before the final series

The [unchanged v13 control](baseline.jsonl) passed 94/100 on this host in this session. Its first launch spent 391.34 ms reaching VMM entry and finished in 438.33 ms. The earlier [v13 default trials](../v13/README.md) passed 172/200. The new default reached 188/200. Variation between runs prevents attributing the entire change in deadline success to the installer.

The interleaved experiments used 128 workers throughout. Each [paired trial](prefetch.jsonl) alternated the original and candidate runners in blocks of four, candidate first and last. The candidate requested reads for all three files before launch. The final implementation bounds each hint at 8 MiB. The trial used the actual kernel and root sizes, both below this bound.

| 50 attempts each | Setup median, ms | Total median, ms | Total p95, ms | Under 100 ms |
| --- | ---: | ---: | ---: | ---: |
| Original | 6.68 | 88.42 | 159.74 | 44 |
| Read hints | 2.13 | 80.85 | 105.33 | 44 |

Setup is the difference between the two host-observed VMM markers. The reduction here excludes staging and process launch. The total column includes both. The first instruction timestamp includes scheduling and host executable startup, so it cannot identify a specific host service.

Other experiments are archived separately. [Changing staging directories](paths.jsonl) passed 24/30 in each location, with repository paths on odd rounds and private temporary paths on even rounds. [Four signed builds](variants.jsonl) tested an explicit signing identifier, parallel image reads and expedited Linux RCU against the original. None consistently met the deadline. The [image-only hints](advised.jsonl) and [post-spawn hints](post.jsonl) trials use the same interleaved ordering as the paired trial. None of these earlier runs is counted in the final series.

## Verification

The [artifact hashes](SHA256SUMS) identify the tested binaries. A forced rebuild of the runner retained the same inode and digest. The staging checks passed for clones, ordinary copies, exclusive destinations, rejected symlinks and a newly staged corrupt root. Console, rollback and six controller tests passed. Default CPU admission on the tested Mac rejected incomplete branch-history protection before MCP readiness.

Replay from the repository root with the commands below. The first command validates every attempt and the load records. Both commands exit nonzero on the recorded deadline misses.

```sh
node tests/benchmarks/targets.mjs docs/benchmarks/v14 --fixture-boots
node tests/benchmarks/report.mjs docs/benchmarks/v14/{loaded,repeat,ordinary,utility}.jsonl
```

Follow the [v13 reproduction instructions](../v13/README.md#reproduce) for individual profiles. Use the same ARM64 guest artifacts and rebuild `build/bench` from this revision. For the idle series use `FRESH_INSTALL=1 BOOT_RUNS=5 node tests/benchmarks/boot.mjs` in the same fixture environment.
