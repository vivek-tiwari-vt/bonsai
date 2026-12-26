# ARM64 admission and cold boot under load

**The 100 ms end-to-end target failed.** Across four full-install series, 343 of 400 launches finished under 100 ms. The median was 81.32 ms, p95 was 141.06 ms and the maximum was 386.54 ms. Nineteen launches reached the first host executable timestamp after 100 ms. This timestamp precedes VM creation. It cannot distinguish host scheduling, loading and executable validation.

## CPU checks

[Guest logs](cpu.txt) show three expected default denials on Apple Silicon. The standard, workstation and direct profiles all stopped on incomplete branch-history protection before exposing a workspace or accepting commands. See the [earlier reports](../../security-best-practices-report.md) for the additional store-bypass finding. QEMU software emulation passed the default policy. Both PID 1 and a worker after exec reported force mitigation. Emulation tests guest behavior only. No physical Linux KVM machine was qualified. See the [research access and preflight instructions](../../kvm.md#no-cost-research-access).

**All Mac timings and application stress tests below used trusted fixtures.** They measure functionality with an explicit exception to CPU admission. They cannot qualify the hardware for untrusted execution.

## Direct HVF on Apple M2

One vCPU, 128 MiB, macOS 27.2.1. The 1,794,048-byte read-only ARM64 base grew by 4,096 bytes since [v12](../v12/README.md). The launcher overlaps vCPU setup with validating the kernel and root image. Guest memory is mapped only after the image loader succeeds. See [local artifact hashes](SHA256SUMS).

Each row below covers 100 new VMs under 128 continuously busy workers in a second four-vCPU guest. The controller verified separate cgroups and positive CPU time for every worker. Shell time includes MCP readiness. Total starts before staging and starting the benchmark executable and ends when the host receives the ready notification. The subsequent memory check must also pass. Figures are milliseconds, with linearly interpolated percentiles. Every attempt is retained.

| Files staged per attempt | Shell under 100 ms | Total under 100 ms | Total median | Total p95 | Total max |
| --- | ---: | ---: | ---: | ---: | ---: |
| [All three, APFS clone A](loaded.jsonl) | 91 | 88 | 80.09 | 115.14 | 196.62 |
| [All three, APFS clone B](repeat.jsonl) | 86 | 84 | 85.49 | 228.90 | 361.27 |
| [All three, ordinary launcher copy](ordinary.jsonl) | 90 | 86 | 83.35 | 122.56 | 225.45 |
| [All three, utility priority for load](utility.jsonl) | 87 | 85 | 72.88 | 133.48 | 386.54 |
| [Kernel and root only](images.jsonl) | 99 | 99 | 42.11 | 49.08 | 157.50 |
| [Installed files](installed.jsonl) | 100 | 98 | 40.50 | 61.98 | 111.98 |

The two default full-install runs met 172/200 total deadlines versus 180/200 in v12. The runs occurred at different times, so this comparison does not isolate a code change. Neither a different copy method nor worker priority eliminated the tail. The first [five idle attempts](first.jsonl) include a first launch of 218.79 ms to shell and 468.24 ms total. Four of five met both deadlines.

Full installation creates new files for the signed launcher, kernel and SquashFS. APFS can share blocks and cache pages. Compilation, signing, host reboot and cache eviction are outside the test. No VM snapshot or guest RAM is reused. Installed-file runs still start a new VM. The serial-only launcher does not support desktop or external MCP connections.

## Workload and isolation checks

The [72 application batches](stress.jsonl) covered 8, 16, 32, 64, 96 and 128 simultaneous jobs per guest. Each level ran three rounds for each workload. The controller resumed after an interruption at 42 completed batches. The remaining 30 completed the matrix with no missing or repeated rows. [Three additional batches](capacity.jsonl) ran 512 shell jobs each. The guest used four vCPUs and 2 GiB. All 75 batches passed with zero reported event drops across 5,664 jobs. At capacity the controller confirmed distinct cgroups and PIDs, rejected the next job and verified a separate locked CPU budget for each live job.

| Workload | Jobs per batch | Median time to all ready, ms | Highest reported guest use at readiness, MiB |
| --- | ---: | ---: | ---: |
| Shell | 128 | 135.96 | 124.6 |
| Python | 128 | 3,821.16 | 722.4 |
| Node | 128 | 1,459.45 | 1,488.0 |
| Offline Codex RPC | 128 | 1,340.20 | 943.2 |
| Shell | 512 | 510.15 | 535.8 |

Readiness measures the batch inside an already connected VM. Codex ran offline app servers with no live inference. Each [scheduler update](scheduler.jsonl) changed all 128 quotas. 95 of 100 round trips took under 5 ms. The slowest took 13.00 ms, including at most 1.715 ms of guest work across the two series. The [single-guest pipeline](pipeline.jsonl) wrote and read 8,192 independent 1 KiB files at 29.27 and 54.38 MiB/s with eight requests in flight.

[Verification excerpts](verification.txt) cover the standard and workstation suites, desktop isolation, decoder guard, console, staging and controller checks. The Firecracker checks exercised clone isolation and rewind in software emulation.

## Reproduce

Use a disposable ARM64 builder and follow the [direct launcher prerequisites](../../direct-hvf.md). Keep the CPU checks separate from the fixture series.

```sh
make verify-arm-emulated verify-kvm-runner
make direct-hvf build/bench
make ACCEL=hvf verify-guest-cpu
```

Run the following only on an isolated test machine with synthetic inputs. Use a new output path for each run. A missed deadline causes a nonzero exit after the series.

```sh
(
  export BONSAI_TRUSTED_FIXTURE=1 ACCEL=hvf BONSAI_BOOT_TRACE=1
  export BONSAI_HVF="$PWD/build/direct-hvf" QEMU="$PWD/build/qemu-small/qemu-system-aarch64"
  BOOT_RUNS=100 WORKER_CPUS=4 FRESH_INSTALL=1 node tests/benchmarks/sustained.mjs > build/loaded.jsonl
)
node tests/benchmarks/report.mjs build/loaded.jsonl
```

Use `VMM_COPY=1` for ordinary launcher copying or `BULK_QOS=utility` to lower the competing VM's scheduling priority. Use `FRESH_INSTALL=images` to stage the two guest images or unset it to use installed files. To replay the four full-install trials together, run the following from the repository root. A nonzero exit is expected.

```sh
node tests/benchmarks/targets.mjs docs/benchmarks/v13 --fixture-boots
node tests/benchmarks/report.mjs docs/benchmarks/v13/{loaded,repeat,ordinary,utility}.jsonl
```

The first command validates the full 605-attempt fixture set, including worker progress and staging. The second lists timing distributions by copy method. The release checker rejects fixture rows. To rerun the workload matrix after building the developer and offline Codex images, use the following on a disposable HVF host.

```sh
BONSAI_TRUSTED_FIXTURE=1 ACCEL=hvf WORKLOADS=shell,python,node,codex node tests/external_mcp/stress.mjs
BONSAI_TRUSTED_FIXTURE=1 ACCEL=hvf WORKLOADS=shell LEVELS=512 node tests/external_mcp/stress.mjs
```
