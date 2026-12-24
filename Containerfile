# Rust for Windows programs, built on Linux with mingw-w64. Used by build.ps1.
FROM docker.io/library/rust:1.100.1-slim-bookworm
RUN apt-get update \
 && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 \
 && rm -rf /var/lib/apt/lists/* \
 && rustup component add rustfmt clippy \
 && rustup target add x86_64-pc-windows-gnu
ENV CARGO_BUILD_TARGET=x86_64-pc-windows-gnu
WORKDIR /work/pedal-desktop
