#!/bin/sh
# Builds target/Keyhole-x86_64.AppImage and target/Keyhole-x86_64-windows.zip. Needs Docker, appimagetool and zip.
set -eu
cd "$(dirname "$0")/.."
out=target/appimage
dir=$out/Keyhole.AppDir
win=$out/windows
docker build -t keyhole-build appimage
mkdir -p "$out/cargo"
docker run --rm -u "$(id -u):$(id -g)" -v "$PWD:/src" -w /src \
    -e CARGO_HOME="/src/$out/cargo" -e CARGO_TARGET_DIR="/src/$out/build" -e LIBZ_SYS_STATIC=1 keyhole-build sh -ec '
    cargo build --locked --release -p keyhole-manager
    cargo build --locked --release -p keyhole --lib -p keyhole-manager -p keyhole-menu --bins --target x86_64-pc-windows-gnu
    # The license files of everything built in, including the C libraries and fonts inside crates.
    rm -rf "$0" && mkdir -p "$0"
    {
        cargo tree --locked -p keyhole-manager -e normal,build --prefix none --format "{p} | {l} | {r}"
        cargo tree --locked -p keyhole-manager -e normal,build --prefix none --format "{p} | {l} | {r}" --target x86_64-pc-windows-gnu
        cargo tree --locked -p keyhole-menu -e normal,build --prefix none --format "{p} | {l} | {r}" --target x86_64-pc-windows-gnu
    } | sed "s/ (\*)$//" | grep -v "^keyhole" | sort -u > "$0/crates.txt"
    while read -r name version _; do
        cd "$CARGO_HOME"/registry/src/*/"$name-${version#v}"
        mkdir "$0/$name-${version#v}"
        find . -type f \( -iname "licen[sc]e*" -o -iname "copying*" -o -iname "copyright*" -o -iname "notice*" \
            -o -iname "unlicense*" -o -iname "OFL*" -o -iname "UFL*" \) -exec cp --parents -t "$0/$name-${version#v}" {} +
    done < "$0/crates.txt"' "/src/$out/licenses"
rm -rf "$dir" "$win"
# The manager looks for the DLL and the game menu next to itself.
install -D -t "$dir/usr/bin" "$out/build/release/keyhole-manager" "$out/build/x86_64-pc-windows-gnu/release/dinput8.dll" \
    "$out/build/x86_64-pc-windows-gnu/release/keyhole-menu.exe"
install -m 644 -t "$dir" appimage/keyhole.desktop appimage/keyhole.svg LICENSE NOTICE
install -D -m 644 -t "$dir/licenses" licenses/OpenKH.txt
cp -r "$out/licenses" "$dir/licenses/crates"
ln -s usr/bin/keyhole-manager "$dir/AppRun"
# The updater looks for these three names in the zip.
install -D -t "$win" "$out/build/x86_64-pc-windows-gnu/release/keyhole-manager.exe" "$out/build/x86_64-pc-windows-gnu/release/dinput8.dll" \
    "$out/build/x86_64-pc-windows-gnu/release/keyhole-menu.exe"
cp -r "$dir/LICENSE" "$dir/NOTICE" "$dir/licenses" "$win"
rm -f target/Keyhole-x86_64-windows.zip
(cd "$win" && zip -qr ../../Keyhole-x86_64-windows.zip .)
ARCH=x86_64 appimagetool "$dir" "$out/new.AppImage"
# Moved, because an AppImage that is running can't be written to.
mv "$out/new.AppImage" target/Keyhole-x86_64.AppImage
