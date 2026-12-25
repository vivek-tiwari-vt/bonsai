# Share dependencies across isolated agents

Prepare a dedicated directory containing only the data all these agents may read. Treat it as public within the VM. Never select a home directory, a checkout containing credentials or an actively changing tree. Bonsai copies the files into a private staging directory, packs a deterministic SquashFS disk and prints its digest. No package manager, install hooks or host filesystem share are available to the guest.

```sh
make builder
mkdir -p build/seed/python
printf 'def total(q,p): return q*p\n' > build/seed/python/calculator.py
printf 'exports.total = (q,p) => q*p;\n' > build/seed/calculator.js
node tools/cache.mjs build/seed
```

Save the returned `digest` with your toolchain configuration. Each launch verifies the entire image against this value. Repeated packing of identical data reuses the same disk. Use a protected local build directory with a trusted owner. Do not let another process replace files between verification and launch.

```sh
make developer-image
# Substitute the recorded 64-character digest.
export DEPS_SHA256=YOUR_DIGEST
ROOTFS_IMAGE=build/developer.squashfs GUEST_RAM=256M make ACCEL=hvf shell
```

Pass the same digest to the MCP bridge or `tools/check.mjs`. Inside the guest, use absolute paths or add the cache to an interpreter's import path for a single command.

```sh
agentd run /usr/bin/node -p 'require("/deps/calculator.js").total(3,14)'
agentd run /usr/bin/python3 -B -c 'import sys; sys.path.insert(0,"/deps/python"); from calculator import total; print(total(3,14))'
```

The VM mounts `/deps` read-only with nodev, nosuid and noexec. Linux can share its file cache among jobs within that VM. The same immutable disk can back multiple guests. No claim is made about physical page deduplication across VMs. Every launch with the disk incurs digest verification. The default guest has no cache attached. This mechanism supports regular data, pure-language libraries and offline archives. It does not provide writable package-manager state or native shared libraries loaded directly from a noexec mount. An interpreter can execute a script it can read. Review dependency provenance before importing code.

Inputs have a 1 GiB total file limit, 50,000 files and 32 levels. Hidden entries, symlinks, hard links, special files, control characters and common key extensions are refused. Names alone cannot detect secrets. A `SKILL.md` requires a separate scan with `--skill`. Pin only a trusted installer’s digest. The default local operator controls the image path and could bypass a packaging policy.

## Scan a skill with NVIDIA SkillSpector

Run from the repository root on ARM64 using Git, Node, uv, unzip and Podman. The first two commands fetch public packages and require disk space. Keep the scanner and packaging workspace under trusted control.

```sh
make builder
sh tools/build-scanner.sh
node tools/cache.mjs --skill /absolute/path/to/one-skill
```

The scanner is built from [NVIDIA SkillSpector at c41a67a](https://github.com/NVIDIA/SkillSpector/tree/c41a67a6e4a1832d0af964e4880f3f930863f602). The Python base is pinned by digest. Runtime dependencies use hashes from the upstream lockfile. The scan runs inside a separate unprivileged container with network disabled, no LLM, dropped capabilities, a read-only root, a read-only staging mount and resource limits. Only the frozen copy is packed. The scan never executes the skill as an agent. The build directory and scanner are excluded from the boot disk.

The packer requires an exit status of zero, a successful complete static report, no issues and a SAFE recommendation. It refuses nested skill manifests, timeouts, missing tools and malformed reports. Blocking network access limits vulnerability intelligence to locally available information. Static analysis misses novel or context-dependent behavior. Never grant capabilities automatically because a scan passed. A bundle is a file artifact only. To retire a digest, stop referencing it, terminate any guests using it and remove the offline image when no longer needed. There is no live revocation service.

Run `make ACCEL=hvf verify-cache` for two launches with eight branches each, digest, symlink and write denial checks. Use `make verify-skills` to check benign, hidden-file, bypass and prompt-injection fixtures.
