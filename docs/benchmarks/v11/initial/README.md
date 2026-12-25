# First pass before the shutdown fix

The first pass used [5288fd1](https://github.com/vivek-tiwari-vt/bonsai/commit/5288fd1e3bf8131d32d9923b4c126be870ff43298660cd37d3568ea2ca02032e) with the ARM launcher and staging work later committed in [cc149ef](https://github.com/vivek-tiwari-vt/bonsai/commit/cc149efb740c1b7361318e41d2525d09bab6d9e00e8bdc0ef91e691714b01e8c). [Image hashes](SHA256SUMS) · [Trial exit codes](status.txt)

The [stress test](stress.jsonl) reached 69 of 72 planned batches. Codex at 96 workers failed in the second round during shutdown with `ENODEV`. The harness finished that level and stopped before 128. The benchmark checker rejects the incomplete series. All three [512-worker shell batches](capacity.jsonl) completed. These are offline workloads.

The failure is consistent with the supervisor deleting the cgroup between open and write. The [Linux kernfs write implementation](https://github.com/torvalds/linux/blob/v6.12/fs/kernfs/file.c#L306-L311) can return this error for a deactivated node. This run has no syscall-level trace of the precise interleaving. [d15e131](https://github.com/vivek-tiwari-vt/bonsai/commit/d15e131afb9491566a453db0faf213f4b5b562341d04a0014826667ebc642a04) retries a missing or removed group under the existing one-second bound. It waits on the supervisor's process descriptor when available and still requires confirmed exit.

## Launch evidence

* The [first diagnostic](first.jsonl) after rebuilding the launcher and benchmark tool took 110.15 ms to shell and 406.70 ms end to end during build activity. [Early staging](quick.jsonl), [clone](copy0.jsonl) and [ordinary copy](copy1.jsonl) wiring checks are separate from the main samples.
* [Installed QEMU](qemu.jsonl) met 100/100 shell and 99/100 end-to-end deadlines. [Fresh QEMU under load](qloaded.jsonl) missed all 100. [Installed direct HVF](installed.jsonl) met all 100 deadlines on both clocks. [Fresh direct HVF without pressure](fresh.jsonl) met 93 and 88.
* With 128 active workers, [first](loaded.jsonl) and [last](repeat.jsonl) APFS clone trials passed 188/200 shell and 184/200 end-to-end deadlines. Median staging fell from 3.784 ms in v10 to 0.821 ms. Seven launches took over 100 ms to enter `main`. The slowest shell took 278.94 ms, including 180.26 ms to enter `main` and 220.89 ms cumulatively to complete VMM setup.
* The intervening [ordinary copy](ordinary.jsonl) [trials](ordinary2.jsonl) passed 187/200 and 184/200. Staging took 1.566 ms median. The worst shell took 269.92 ms even though `main` started at 51.77 ms.
* [Lower-priority pressure](utility.jsonl) produced 97/100 passes on both clocks. With an installed launcher, the [root-only](root.jsonl) series passed 100/100. The [two-image](images.jsonl) series passed 99/100. Its outlier took 222.94 ms to shell despite reaching `main` in 5.54 ms.

The 1,100 primary boot samples and the interrupted workload matrix are kept here separately. See the [release report](../README.md) for results after the fix.
