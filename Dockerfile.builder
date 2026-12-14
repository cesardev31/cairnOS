FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    bash bc bison build-essential bzip2 ca-certificates cpio curl file flex gawk gcc g++ \
    fakeroot git gnupg gzip libelf-dev m4 make patch perl pkg-config python3 python3-pip rsync tar texinfo \
    unzip util-linux xz-utils zlib1g-dev e2fsprogs dosfstools mtools qemu-utils \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
RUN mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" && chmod 755 /opt "$RUSTUP_HOME" "$CARGO_HOME" \
    && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1
ENV PATH=/opt/cargo/bin:$PATH
WORKDIR /work
