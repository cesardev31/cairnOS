FROM debian:trixie-slim@sha256:ab3b3c8c5159eebfca4376430132d53c4d425f869c765ecbe47177a030da575d

ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    PATH=/opt/build-tools/bin:/opt/cargo/bin:$PATH

# 1. Instalar todos los paquetes del sistema en una sola capa
RUN apt-get update && apt-get install -y --no-install-recommends \
    # Toolchain base y utilidades de disco/kernel
    bash bc bison build-essential bzip2 ca-certificates cpio curl file flex gawk gcc g++ \
    fakeroot git gnupg gzip libelf-dev m4 make patch perl pkg-config python3 python3-venv \
    rsync tar texinfo unzip util-linux xz-utils zlib1g-dev e2fsprogs dosfstools mtools \
    qemu-utils libfl2 \
    # Portales / Flatpak
    gettext bubblewrap \
    # Herramientas gráficas (Mesa / LLVM / SPIR-V)
    libexpat1-dev llvm-19-dev clang-19 libclang-19-dev libclang-cpp19-dev \
    libllvmspirvlib-19-dev spirv-tools spirv-headers \
    # Dependencias para makepkg / repo-add (pacman)
    libarchive-dev libarchive-tools libgpgme-dev libcurl4-openssl-dev libssl-dev zstd \
    # Generación de ISO híbrida
    xorriso \
    && rm -rf /var/lib/apt/lists/*

# 2. Instalar Rust y añadir rust-src (limpiando cachés temporales de rustup)
RUN mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" \
    && chmod 755 /opt "$RUSTUP_HOME" "$CARGO_HOME" \
    && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1 \
    && rustup component add rust-src \
    && rm -rf "$RUSTUP_HOME/downloads" "$RUSTUP_HOME/tmp"

# 3. Crear entorno virtual e instalar todas las herramientas de Python en una sola capa
RUN python3 -m venv /opt/build-tools \
    && /opt/build-tools/bin/pip install --no-cache-dir \
    meson==1.12.1 \
    ninja==1.13.2 \
    Mako==1.4.3 \
    MarkupSafe==3.0.4 \
    PyYAML==6.0.4 \
    packaging==26.4 \
    setuptools==84.2.1 \
    pyparsing==3.3.4

WORKDIR /work
