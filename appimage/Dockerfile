# The AppImage runs on systems with this Debian's glibc (2.36) or newer, which includes the Steam Deck.
FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends libudev-dev mingw-w64 \
    && rustup target add x86_64-pc-windows-gnu
