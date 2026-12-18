FROM debian:trixie-slim@sha256:ab3b3c8c5159eebfca4376430132d53c4d425f869c765ecbe47177a030da575d
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    bash bc bison build-essential bzip2 ca-certificates cpio curl file flex gawk gcc g++ \
    fakeroot git gnupg gzip libelf-dev m4 make patch perl pkg-config python3 python3-pip rsync tar texinfo \
    unzip util-linux xz-utils zlib1g-dev e2fsprogs dosfstools mtools qemu-utils libfl2 \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
RUN mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" && chmod 755 /opt "$RUSTUP_HOME" "$CARGO_HOME" \
    && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1
ENV PATH=/opt/cargo/bin:$PATH
WORKDIR /work
# gettext traduce los metadatos y bubblewrap lo comprueba el portal al configurarse.
RUN apt-get update && apt-get install -y --no-install-recommends gettext bubblewrap \
    && rm -rf /var/lib/apt/lists/*
# Herramientas del builder para recetas gráficas; no se instalan en el sysroot.
RUN apt-get update && apt-get install -y --no-install-recommends \
    python3-venv libexpat1-dev llvm-19-dev clang-19 libclang-19-dev libclang-cpp19-dev \
    libllvmspirvlib-19-dev spirv-tools spirv-headers && rm -rf /var/lib/apt/lists/*
RUN python3 -m venv /opt/build-tools && /opt/build-tools/bin/pip install --no-cache-dir \
    meson==1.12.1 ninja==1.13.2 Mako==1.4.3 MarkupSafe==3.0.4 \
    PyYAML==6.0.4 packaging==26.4 setuptools==84.2.1
ENV PATH=/opt/build-tools/bin:$PATH
RUN rustup component add rust-src
# pacman nativo para makepkg y repo-add (build_package_manager.py tools); no entra en la imagen.
RUN apt-get update && apt-get install -y --no-install-recommends \
    libarchive-dev libarchive-tools libgpgme-dev libcurl4-openssl-dev libssl-dev zstd \
    && rm -rf /var/lib/apt/lists/*
# pyparsing genera los analizadores de variantes de Flatpak.
RUN /opt/build-tools/bin/pip install --no-cache-dir pyparsing==3.3.4
# xorriso arma la ISO híbrida del medio de instalación (build_usb.py); no entra en la imagen.
RUN apt-get update && apt-get install -y --no-install-recommends xorriso \
    && rm -rf /var/lib/apt/lists/*
