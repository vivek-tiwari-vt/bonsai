ENGINE ?= podman
BUILDER = localhost/agent-os-builder
MOUNTS = -v "$(CURDIR):/src" -v agent-os-cache:/cache
RUN = $(ENGINE) run --rm $(MOUNTS) $(BUILDER)
RUSTC ?= rustc
ACCEL ?= tcg

.PHONY: all builder kernel image check verify-size verify-headless-deps smoke verify-boot-ram shell \
        verify-branch-rollback verify-zero-trust verify-mcp verify-external-mcp verify-desktop workstation-kernel \
        desktop-image workstation models-image verify-models verify-compat verify-integrated
all: kernel image

builder:
	$(ENGINE) build -t $(BUILDER) .

KERNEL_INPUTS = kernel/build-kernel.sh kernel/microvm.config kernel/arm64.config kernel/x86.config Containerfile
build/kernel: $(KERNEL_INPUTS) | builder
	$(RUN) kernel/build-kernel.sh

kernel: build/kernel

build/workstation-kernel: $(KERNEL_INPUTS) kernel/workstation.config | builder
	$(ENGINE) run --rm $(MOUNTS) --tmpfs /work:rw,exec,size=3g -e CACHE_DIR=/work -e JOBS=$(or $(JOBS),3) $(BUILDER) kernel/build-kernel.sh workstation

workstation-kernel: build/workstation-kernel

desktop-image: build/desktop.squashfs
build/desktop.squashfs: $(wildcard rootfs/desktop/*.sh rootfs/desktop/*.json rootfs/desktop/*.kdl rootfs/desktop/compat/install.sh rootfs/desktop/compat/bonsai-app crates/semantic-desktop/src/*.rs crates/semantic-desktop/Cargo.*) Containerfile | builder
	$(ENGINE) run --rm $(MOUNTS) -e BONSAI_RUNTIMES --tmpfs /tmp:rw,exec,size=$(if $(findstring wine,$(BONSAI_RUNTIMES)),3g,1200m) $(BUILDER) rootfs/desktop/build.sh

workstation: workstation-kernel image desktop-image

.PHONY: verify-workstation verify-codex stress-codex verify
verify: check verify-boot-ram verify-branch-rollback verify-zero-trust verify-mcp verify-external-mcp verify-models verify-desktop verify-compat verify-integrated

verify-workstation: workstation build/bench
	KERNEL=build/workstation-kernel GUEST_RAM=768M DESKTOP_IMAGE=build/desktop.squashfs ACCEL=$(ACCEL) build/bench --desktop

verify-codex: all tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) tests/harness/codex.sh

stress-codex: verify-codex
	ACCEL=$(ACCEL) WORKLOADS=codex node tests/external_mcp/stress.mjs

image: builder
	$(RUN) tools/build-probes.sh
	$(RUN) tools/build-guest.sh

verify-size: image
	$(RUN) tests/verify-image.sh size

verify-headless-deps: image
	$(RUN) tests/verify-image.sh deps

check: verify-size verify-headless-deps
	$(RUN) cargo fmt --all -- --check
	$(RUN) cargo fmt --manifest-path crates/ebpf-probes/Cargo.toml -- --check
	$(RUN) rustfmt --edition 2024 --check tests/boot_bench/run.rs tests/models/reader.rs
	$(RUN) cargo fmt --manifest-path crates/secret-proxy/Cargo.toml -- --check
	$(RUN) cargo fmt --manifest-path crates/semantic-desktop/Cargo.toml -- --check

verify-boot-ram: FLAGS = --strict
verify-branch-rollback: FLAGS = --branches
verify-mcp: FLAGS = --mcp
build/bench: tests/boot_bench/run.rs tests/boot_bench/probe.sh tests/branch_rollback/probe.sh tests/security_redteam/probe.sh tests/mcp/probe.sh tests/desktop/probe.sh tests/models/probe.sh tests/compat/probe.sh
	mkdir -p build
	$(RUSTC) --edition 2024 $< -o $@

ifeq ($(ACCEL),tcg)
smoke verify-boot-ram verify-branch-rollback verify-mcp: all
	$(RUN) sh -ec 'rustc --edition 2024 tests/boot_bench/run.rs -o /tmp/bench && BOOT_RUNS=$(or $(BOOT_RUNS),1) /tmp/bench $(FLAGS)'
shell: all
	$(ENGINE) run --rm -it $(MOUNTS) $(BUILDER) tests/boot_bench/qemu.sh interactive
else
smoke verify-boot-ram verify-branch-rollback verify-mcp: all build/bench
	ACCEL=$(ACCEL) build/bench $(FLAGS)
shell: all
	ACCEL=$(ACCEL) tests/boot_bench/qemu.sh interactive
endif

HOST_CARGO = CARGO_TARGET_DIR="$(CURDIR)/build/host-target" cargo
tests/external_mcp/node_modules/.package-lock.json: tests/external_mcp/package-lock.json tests/external_mcp/package.json
	npm ci --ignore-scripts --prefix tests/external_mcp

verify-external-mcp: all tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/external_mcp/verify.mjs

PROXY_MANIFEST = crates/secret-proxy/Cargo.toml
.PHONY: broker
broker:
	$(HOST_CARGO) test --locked --manifest-path $(PROXY_MANIFEST)
	$(HOST_CARGO) build --locked --manifest-path $(PROXY_MANIFEST) --example loopback

verify-zero-trust: all build/bench broker
	PROXY=build/host-target/debug/examples/loopback ACCEL=$(ACCEL) tests/security_redteam/run.sh

verify-desktop: all build/bench desktop-image
	GUEST_RAM=768M DESKTOP_IMAGE=build/desktop.squashfs ACCEL=$(ACCEL) build/bench --desktop

verify-compat: all build/bench desktop-image
	GUEST_RAM=768M DESKTOP_IMAGE=build/desktop.squashfs ACCEL=$(ACCEL) build/bench --compat

models-image: builder
	mkdir -p build
	test -n "$(MODELS_DIR)" && test -d "$(MODELS_DIR)"
	$(ENGINE) run --rm -v "$(CURDIR)/build:/src/build" -v "$(CURDIR)/tools:/src/tools:ro" -v "$(abspath $(MODELS_DIR)):/weights:ro" $(BUILDER) tools/build-models.sh /weights build/models.squashfs

verify-models: all build/bench
	$(RUN) tests/models/fixture.sh
	GUEST_RAM=512M MODELS_IMAGE=build/test-models.squashfs ACCEL=$(ACCEL) build/bench --models

verify-integrated: all broker desktop-image tests/external_mcp/node_modules/.package-lock.json
	GUEST_RAM=768M DESKTOP_IMAGE=build/desktop.squashfs ACCEL=$(ACCEL) PROXY=build/host-target/debug/examples/loopback tests/security_redteam/run.sh --integrated

.PHONY: developer-image baselines stress benchmark
developer-image: image
	$(RUN) rootfs/developer/build.sh

baselines: builder
	mkdir -p build
	$(ENGINE) run --network none --rm docker.io/library/alpine:3.25.1 tar -cf - bin etc home lib media mnt opt root run sbin srv usr var | $(ENGINE) run -i --rm $(MOUNTS) $(BUILDER) tests/benchmarks/baselines.sh

stress: kernel developer-image tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/external_mcp/stress.mjs

benchmark: kernel developer-image baselines tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/external_mcp/latency.mjs
