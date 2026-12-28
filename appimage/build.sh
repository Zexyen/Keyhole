#!/bin/sh
# Builds target/Keyhole-x86_64.AppImage. Needs Docker and appimagetool.
set -eu
cd "$(dirname "$0")/.."
out=target/appimage
dir=$out/Keyhole.AppDir
docker build -t keyhole-build appimage
mkdir -p "$out/cargo"
docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/src" -w /src \
    -e CARGO_HOME="/src/$out/cargo" -e CARGO_TARGET_DIR="/src/$out/build" -e LIBZ_SYS_STATIC=1 keyhole-build sh -ec '
    cargo build --locked --release -p keyhole-manager
    cargo build --locked --release -p keyhole --lib --target x86_64-pc-windows-gnu'
rm -rf "$dir"
# The manager looks for the DLL next to itself.
install -D -t "$dir/usr/bin" "$out/build/release/keyhole-manager" "$out/build/x86_64-pc-windows-gnu/release/dinput8.dll"
install -m 644 -t "$dir" appimage/keyhole.desktop appimage/keyhole.svg LICENSE
ln -s usr/bin/keyhole-manager "$dir/AppRun"
ARCH=x86_64 appimagetool "$dir" "$out/new.AppImage"
# Moved, because an AppImage that is running can't be written to.
mv "$out/new.AppImage" target/Keyhole-x86_64.AppImage
