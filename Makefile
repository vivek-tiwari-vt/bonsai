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

KERNEL_INPUTS = kernel/build-kernel.sh kernel/microvm.config kernel/virtio.config kernel/arm64.config kernel/x86.config Containerfile
build/kernel: $(KERNEL_INPUTS) kernel/x86-headless.config | builder
	$(RUN) kernel/build-kernel.sh

kernel: build/kernel

# Standalone Apple Silicon machine. Its kernel consumes the unchanged SquashFS
# as a RAM disk. The only host channel is the private serial console.
.PHONY: direct-hvf verify-direct-hvf
build/ram-kernel: $(KERNEL_INPUTS) kernel/ram.config | builder
	$(RUN) kernel/build-kernel.sh ram

build/direct-hvf: tools/build-direct-hvf.sh tools/hvf.c tools/hvf.plist
	sh tools/build-direct-hvf.sh

direct-hvf: build/ram-kernel image build/direct-hvf

verify-direct-hvf: direct-hvf build/bench
	@rc=0; export ACCEL=hvf BONSAI_HVF="$(CURDIR)/build/direct-hvf"; \
	    BONSAI_BOOT_TRACE=1 FRESH_INSTALL=1 BOOT_RUNS=$(or $(BOOT_RUNS),100) \
	    node tests/benchmarks/boot.mjs > build/direct-boots.jsonl || rc=1; \
	    node tests/benchmarks/report.mjs build/direct-boots.jsonl || rc=1; \
	    node tests/boot_bench/hvf.mjs || rc=1; \
	    node tests/boot_bench/stage.mjs || rc=1; exit $$rc

build/workstation-kernel: $(KERNEL_INPUTS) kernel/workstation.config | builder
	$(ENGINE) run --rm $(MOUNTS) --tmpfs /work:rw,exec,size=3g -e CACHE_DIR=/work -e JOBS=$(or $(JOBS),3) $(BUILDER) kernel/build-kernel.sh workstation

workstation-kernel: build/workstation-kernel

desktop-image: build/desktop.squashfs
build/desktop.squashfs: $(wildcard rootfs/desktop/*.sh rootfs/desktop/*.c rootfs/desktop/*.json rootfs/desktop/*.kdl rootfs/desktop/compat/install.sh rootfs/desktop/compat/bonsai-app crates/semantic-desktop/src/*.rs crates/semantic-desktop/Cargo.*) Containerfile | builder
	$(ENGINE) run --rm $(MOUNTS) -e BONSAI_RUNTIMES --tmpfs /tmp:rw,exec,size=$(if $(findstring wine,$(BONSAI_RUNTIMES)),3g,1200m) $(BUILDER) rootfs/desktop/build.sh

workstation: workstation-kernel image desktop-image

.PHONY: verify-workstation verify-codex stress-codex verify verify-workflows verify-breakers
verify: check verify-boot-ram verify-branch-rollback verify-zero-trust verify-mcp verify-external-mcp verify-models verify-desktop verify-compat verify-integrated verify-persistence verify-scheduling verify-resources verify-audit verify-review verify-context verify-select verify-inference verify-kvm-runner verify-workflows verify-breakers

.PHONY: verify-firecracker verify-firecracker-nested verify-persistence verify-scheduling verify-audit verify-review verify-http
verify-firecracker-nested: all
	$(RUN) tests/firecracker/nested.sh

verify-firecracker: all
	node tests/firecracker/host.mjs
	$(HOST_CARGO) build --locked --release -p vm-freezer
	FC_CHECK_GUEST=1 VM_FREEZER=build/host-target/release/vm-freezer tests/firecracker/run.sh

verify-persistence: all tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) ACCEL=$(ACCEL) node tests/persistence/verify.mjs

verify-workflows: all tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) ACCEL=$(ACCEL) node tests/external_mcp/workflows.mjs

.PHONY: verify-resources verify-scheduler verify-shared verify-predict verify-indexed verify-transfer verify-launcher verify-pipeline stress-capacity
verify: verify-scheduler verify-shared verify-predict verify-indexed verify-transfer verify-launcher verify-pipeline
verify-scheduling verify-resources verify-audit verify-review verify-select verify-breakers verify-scheduler verify-shared verify-predict verify-indexed verify-transfer verify-launcher verify-pipeline: all tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/external_mcp/$(@:verify-%=%).mjs

stress-capacity: all tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) WORKLOADS=shell LEVELS=512 node tests/external_mcp/stress.mjs

.PHONY: verify-audit-protocol
verify-audit: verify-audit-protocol
verify-audit-protocol:
	node --test tests/external_mcp/audit.test.mjs

.PHONY: verify-context verify-select verify-inference verify-kvm-runner verify-cache verify-skills desktop-preview benchmark-firecracker benchmark-compression
verify-context: all tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/external_mcp/context.mjs > build/context.jsonl
	node tests/benchmarks/report.mjs build/context.jsonl

verify-inference: tests/external_mcp/node_modules/.package-lock.json
	node tests/inference/verify.mjs

verify-kvm-runner:
	node --test tests/firecracker/benchmark.test.mjs tests/benchmarks/boot.test.mjs

.PHONY: verify-guest-cpu verify-arm-emulated
verify-arm-emulated: all
	@set -eu; report=$$(mktemp build/arm-emulated.XXXXXXXX); \
	    echo "Emulated ARM64 only. Guest CPU report in $$report"; \
	    $(RUN) sh -ec 'test "$$(uname -m)" = aarch64; rustc --edition 2024 tests/boot_bench/run.rs -o /tmp/bench; ACCEL=tcg /tmp/bench --cpu' > "$$report" 2>&1 || { cat "$$report"; exit 1; }; \
	    cat "$$report"; \
	    node tests/firecracker/host.mjs --dedicated --guest-log "$$report"

verify-guest-cpu: $(if $(BONSAI_HVF),direct-hvf,all) build/bench
	@set -eu; report=$$(mktemp build/guest-cpu.XXXXXXXX); \
	    echo "Guest CPU report in $$report"; \
	    BONSAI_TRUSTED_FIXTURE=0 BOOT_RUNS=1 ACCEL=$(ACCEL) build/bench --cpu > "$$report" 2>&1 || { cat "$$report"; exit 1; }; \
	    grep '^GUEST_CPU ' "$$report"; \
	    node tests/firecracker/host.mjs --dedicated --guest-log "$$report"

benchmark-firecracker: all
	$(HOST_CARGO) build --locked --release -p vm-freezer
	VM_FREEZER=build/host-target/release/vm-freezer BOOT_RUNS=$(or $(BOOT_RUNS),100) RESTORE_RUNS=$(or $(RESTORE_RUNS),20) node tests/firecracker/benchmark.mjs > build/firecracker.jsonl || { if test -s build/firecracker.jsonl; then node tests/benchmarks/report.mjs build/firecracker.jsonl; fi; exit 1; }
	node tests/benchmarks/report.mjs build/firecracker.jsonl

.PHONY: benchmark-firecracker-dedicated
benchmark-firecracker-dedicated:
	node tests/firecracker/host.mjs --dedicated
	$(MAKE) all
	$(HOST_CARGO) build --locked --release -p vm-freezer
	sh tests/firecracker/suite.sh --dedicated

verify-cache: kernel developer-image tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) ACCEL=$(ACCEL) node tests/external_mcp/cache.mjs

verify-skills: builder tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) sh tools/build-scanner.sh
	ENGINE=$(ENGINE) node tests/external_mcp/cache.mjs --skill

desktop-preview: all desktop-image tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/desktop/calibration.mjs --preview

benchmark-compression: all tests/external_mcp/node_modules/.package-lock.json
	$(RUN) sh tests/benchmarks/compression.sh
	ACCEL=$(ACCEL) GROUPS_TO_RUN=compression node tests/external_mcp/latency.mjs > build/compression.jsonl
	node tests/benchmarks/report.mjs build/compression.jsonl

verify-http: kernel developer-image broker tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) PROXY=build/host-target/debug/examples/loopback tests/security_redteam/run.sh --http

.PHONY: verify-calibration verify-compact
verify-calibration: all desktop-image tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/desktop/calibration.mjs

verify-compact: all desktop-image tests/external_mcp/node_modules/.package-lock.json
	ACCEL=$(ACCEL) node tests/external_mcp/compact.mjs

verify-workstation: workstation build/bench
	KERNEL=build/workstation-kernel GUEST_RAM=768M DESKTOP_IMAGE=build/desktop.squashfs ACCEL=$(ACCEL) build/bench --desktop
	KERNEL=build/workstation-kernel GUEST_RAM=768M DESKTOP_IMAGE=build/desktop.squashfs ACCEL=$(ACCEL) build/bench --compat

.PHONY: high-capacity-image
high-capacity-image: builder
	$(RUN) sh -ec 'tools/build-probes.sh --features large-ring && HEADLESS_IMAGE=build/high-capacity.squashfs tools/build-guest.sh'

verify-codex: kernel high-capacity-image tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) CODEX_BASE=build/high-capacity.squashfs ACCEL=$(ACCEL) tests/harness/codex.sh

.PHONY: verify-claude verify-oci
verify-claude: kernel developer-image tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) ACCEL=$(ACCEL) tests/harness/claude.sh

verify-oci: all
	ENGINE=$(ENGINE) ACCEL=$(ACCEL) node tests/harness/oci.mjs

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
	env -i QEMU=/qemu-small/qemu-system-aarch64 QEMU_ARCH=arm64 ACCEL=hvf ROOTFS_IMAGE=@ROOT@ /bin/sh tests/boot_bench/qemu.sh --print-args </dev/null | cmp - tests/boot_bench/hvf.args
	$(RUN) cargo fmt --all -- --check
	$(RUN) cargo fmt --manifest-path crates/ebpf-probes/Cargo.toml -- --check
	$(RUN) rustfmt --edition 2024 --check tests/boot_bench/run.rs tests/models/reader.rs
	$(RUN) cargo fmt --manifest-path crates/secret-proxy/Cargo.toml -- --check
	$(RUN) cargo fmt --manifest-path crates/semantic-desktop/Cargo.toml -- --check

verify-boot-ram: FLAGS = --strict
verify-branch-rollback: FLAGS = --branches
verify-mcp: FLAGS = --mcp
build/bench: tests/boot_bench/run.rs tests/boot_bench/hvf.args tests/boot_bench/probe.sh tests/boot_bench/cpu.sh tests/branch_rollback/probe.sh tests/security_redteam/probe.sh tests/mcp/probe.sh tests/desktop/probe.sh tests/models/probe.sh tests/compat/probe.sh tests/compat/wine-probe.sh
	mkdir -p build
	# Keep the installed runner when a rebuild produces identical bytes.
	@set -eu; dir=$$(mktemp -d build/bench.XXXXXXXX); \
	    trap 'rm -f "$$dir/bench"; rmdir "$$dir"' EXIT; \
	    $(RUSTC) --edition 2024 -C opt-level=s -C strip=symbols $< -o "$$dir/bench"; \
	    if test -f "$@" && test -x "$@" && ! test -L "$@" && cmp -s "$$dir/bench" "$@"; then \
	        touch "$@"; \
	    else \
	        mv "$$dir/bench" "$@"; \
	    fi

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
	ACCEL=$(ACCEL) node tests/external_mcp/direct.mjs

PROXY_MANIFEST = crates/secret-proxy/Cargo.toml
.PHONY: broker
broker:
	$(HOST_CARGO) test --locked --manifest-path $(PROXY_MANIFEST)
	$(HOST_CARGO) build --locked --manifest-path $(PROXY_MANIFEST) --example loopback
	$(HOST_CARGO) build --locked --manifest-path $(PROXY_MANIFEST)
	node crates/secret-proxy/tests/approved.mjs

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

.PHONY: verify-wine
build/wine/wine.squashfs: tests/compat/wine-image.sh rootfs/desktop/compat/install.sh rootfs/desktop/compat/bonsai-app | builder
	ENGINE=$(ENGINE) tests/compat/wine-image.sh

build/wincheck/wincheck.exe: tests/compat/wincheck.c tests/compat/wincheck.sh
	tests/compat/wincheck.sh

verify-wine: workstation-kernel image build/bench build/wine/wine.squashfs build/wincheck/wincheck.exe
	GUEST_RAM=2048M DESKTOP_IMAGE=build/wine/wine.squashfs KERNEL=build/workstation-kernel ACCEL=$(ACCEL) build/bench --wine

.PHONY: prepare-host verify-boot-series verify-prepared-boots
prepare-host: all build/bench
	ACCEL=$(ACCEL) node tests/benchmarks/host.mjs > build/host-profile.json
	cat build/host-profile.json

verify-prepared-boots: prepare-host
verify-boot-series: SAMPLES_PATH = build/boots.jsonl
verify-prepared-boots: SAMPLES_PATH = build/boots-prepared.jsonl
verify-boot-series verify-prepared-boots: all build/bench
	ACCEL=$(ACCEL) BOOT_RUNS=$(or $(BOOT_RUNS),100) node tests/benchmarks/boot.mjs > $(SAMPLES_PATH) || { node tests/benchmarks/report.mjs $(SAMPLES_PATH); exit 1; }
	node tests/benchmarks/report.mjs $(SAMPLES_PATH)

# Use one dedicated ARM64 runner. Keep large image builds and timed suites serial.
.PHONY: acceptance
.NOTPARALLEL: acceptance
.PHONY: verify-attachments
verify-attachments: verify-models desktop-image developer-image tests/external_mcp/node_modules/.package-lock.json
	ENGINE=$(ENGINE) ACCEL=$(ACCEL) node tests/external_mcp/cache.mjs --attachments

acceptance: check verify-workstation verify-wine verify-codex verify-claude verify-oci baselines verify verify-http verify-firecracker-nested verify-compact verify-calibration verify-attachments benchmark-compression
	$(RUN) cargo test -j1 --locked --workspace
	$(RUN) cargo test -j1 --locked -p mcp-sysbus full_registry_reaps_completed_jobs -- --ignored
	ACCEL=$(ACCEL) node tests/external_mcp/latency.mjs > build/latency.jsonl
	ACCEL=$(ACCEL) node tests/external_mcp/stress.mjs > build/stress.jsonl
	ACCEL=$(ACCEL) WORKLOADS=codex node tests/external_mcp/stress.mjs > build/codex.jsonl
	node tests/benchmarks/report.mjs build/latency.jsonl build/stress.jsonl build/codex.jsonl
	$(MAKE) verify-boot-series
