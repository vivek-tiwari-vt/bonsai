ENGINE ?= podman
BUILDER = localhost/agent-os-builder
MOUNTS = -v "$(CURDIR):/src" -v agent-os-cache:/cache
RUN = $(ENGINE) run --rm $(MOUNTS) $(BUILDER)
RUSTC ?= rustc
ACCEL ?= tcg

.PHONY: all builder kernel image check verify-size verify-headless-deps smoke verify-boot-ram shell \
        verify-branch-rollback verify-zero-trust
all: kernel image

builder:
	$(ENGINE) build -t $(BUILDER) .

build/kernel: kernel/build-kernel.sh $(wildcard kernel/*.config) Containerfile | builder
	$(RUN) kernel/build-kernel.sh

kernel: build/kernel

image: builder
	$(RUN) sh -ec 'RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --locked && rootfs/headless/build.sh'

verify-size: image
	$(RUN) tests/verify-image.sh size

verify-headless-deps: image
	$(RUN) tests/verify-image.sh deps

check: verify-size verify-headless-deps
	$(RUN) cargo fmt --all -- --check
	$(RUN) rustfmt --edition 2024 --check tests/boot_bench/run.rs

verify-boot-ram: FLAGS = --strict
verify-branch-rollback: FLAGS = --branches
ifeq ($(ACCEL),tcg)
smoke verify-boot-ram verify-branch-rollback: all
	$(RUN) sh -ec 'rustc --edition 2024 tests/boot_bench/run.rs -o /tmp/bench && /tmp/bench $(FLAGS)'
shell: all
	$(ENGINE) run --rm -it $(MOUNTS) $(BUILDER) tests/boot_bench/qemu.sh interactive
else
build/bench: tests/boot_bench/run.rs tests/boot_bench/probe.sh tests/branch_rollback/probe.sh
	mkdir -p build
	$(RUSTC) --edition 2024 $< -o $@
smoke verify-boot-ram verify-branch-rollback: all build/bench
	ACCEL=$(ACCEL) build/bench $(FLAGS)
shell: all
	ACCEL=$(ACCEL) tests/boot_bench/qemu.sh interactive
endif

verify-zero-trust:
	@echo "$@ is not implemented yet. See AGENTS.md for gate status." >&2
	@exit 1
