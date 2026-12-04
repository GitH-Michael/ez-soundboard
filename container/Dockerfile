# Dev container for ez-soundboard: Rust (pinned in rust-toolchain.toml), PipeWire, WirePlumber, Xvfb and the
# audio/X11 development packages. Every build and check runs in here (see AGENTS.md).
FROM debian:13

ARG RUST_TOOLCHAIN=1.100.0

RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        ca-certificates curl git build-essential pkg-config clang libclang-dev \
        libasound2-dev libpipewire-0.3-dev libspa-0.2-dev libdbus-1-dev \
        libx11-dev libxcursor-dev libxrandr-dev libxi-dev libxkbcommon-dev libxkbcommon-x11-0 \
        libxcb1-dev libxdo-dev libwayland-dev libgl1-mesa-dev libegl1-mesa-dev libgl1-mesa-dri \
        libfontconfig1-dev \
        pipewire pipewire-bin wireplumber pipewire-pulse \
        xvfb xauth x11-utils xdotool imagemagick procps psmisc strace \
        fontconfig fonts-ipafont-gothic \
        gcc-mingw-w64-x86-64-posix binutils-mingw-w64-x86-64 wine wine64 zip \
        lintian \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    PATH=/opt/cargo/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal \
        --default-toolchain "$RUST_TOOLCHAIN" --component rustfmt,clippy \
        --target x86_64-pc-windows-gnu \
    && cargo install --locked cargo-deb --version 3.8.0 \
    && rm -rf /opt/cargo/registry /opt/cargo/git \
    && chmod -R a+rwX /opt/rustup /opt/cargo

# The registry cache is mounted at /cargo-home; the toolchain stays in /opt/cargo.
ENV CARGO_HOME=/cargo-home \
    CARGO_TARGET_DIR=/target \
    LIBGL_ALWAYS_SOFTWARE=1

# The Windows build (scripts/windows.sh): cross-compiled with MinGW, its tests run under
# Wine. The Wine prefix lives in the build-output folder so it is set up once per checkout.
ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc-posix \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine \
    WINEPREFIX=/target/wine \
    WINEDEBUG=-all \
    WINEDLLOVERRIDES=mscoree,mshtml=

WORKDIR /src
