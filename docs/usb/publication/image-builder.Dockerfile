FROM debian:trixie-slim@sha256:ab3b3c8c5159eebfca4376430132d53c4d425f869c765ecbe47177a030da575d
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    bash bc bison build-essential bzip2 ca-certificates cpio curl file flex gawk gcc g++ \
    fakeroot git gnupg gzip libelf-dev m4 make patch perl pkg-config python3 python3-pip rsync tar texinfo \
    unzip util-linux xz-utils zlib1g-dev e2fsprogs dosfstools mtools qemu-utils libfl2 \
    && rm -rf /var/lib/apt/lists/*
RUN apt-get update && apt-get install -y --no-install-recommends python3-venv meson ninja-build libarchive-dev libarchive-tools libgpgme-dev libcurl4-openssl-dev libssl-dev zstd xorriso gettext && rm -rf /var/lib/apt/lists/*
