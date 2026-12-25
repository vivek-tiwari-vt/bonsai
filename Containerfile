FROM docker.io/library/alpine:3.25.1
RUN apk add --no-cache build-base linux-headers bash bc bison flex perl openssl-dev \
    curl xz diffutils coreutils findutils busybox-static squashfs-tools cargo rustfmt \
    qemu-system-aarch64 qemu-system-x86_64
WORKDIR /src
ENV CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target
RUN apk add --no-cache rust-src
ENV PATH="/cache/cargo/bin:${PATH}"
RUN apk add --no-cache e2fsprogs
