<img src="appimage/keyhole.svg" width="96" alt="Keyhole icon: a keyhole with one slice swapped">

# Keyhole

Proof of concept: mod Kingdom Hearts II (PC) without extracting it.

## How it works

The game finds files by scanning a `.hed` index, then reads them from a `.pkg` with four C runtime
calls: open, seek, read and close. `dinput8.dll` redirects those four calls. The game gets an index
where modded files point past the end of the real `.pkg`, and reads out there are answered from your
mod folder. Everything else comes from the untouched archives.

- No game file is extracted, patched or copied. Remove the DLL and the game is vanilla.
- The hooks are found by name in the import table, so there are no game version offsets to update.
- When several mods ship the same BAR file, such as `00battle.bin`, each one is compared with the
  original and only its changes are applied.
- HD textures are re-attached when a mod moves the data they point at.
- A mod file is re-read each time the game loads it, so edits show up on the next load.

[How Keyhole works](docs/how-it-works.md) has the details and a comparison with OpenKH.

## Plugins and Lua scripts

The DLL also does Panacea's other job, so `version.dll` is not needed for these. It is a rewrite based on
[OpenKH's Panacea](https://github.com/OpenKH/OpenKh/tree/master/OpenKh.Research.Panacea).

- DLLs a mod puts in `dll/` are loaded. Their `OnInit` and `OnFrame` are called.
- `LuaBackend.dll` in the game folder is started. Scripts mods put in `scripts/` are added to it: their
  folder goes into the game's `scripts` list in `LuaBackend.toml`.
- Files under `raw/`, stored the way the archives store them, replace the game's.

Plugins and scripts are copied to `keyhole/<game>` in the game folder at each start, so edit them in the mod.
They run as programs on your computer, so only install mods you trust.

Not taken over from Panacea: custom music in formats the game can't play, quick launch, the console
window and crash dumps.

## Mod manager

On Linux, run `Keyhole-x86_64.AppImage`, which has the DLL inside. Otherwise put `keyhole-manager` and
`dinput8.dll` in the same folder and run the manager. It looks for the game in
your Steam libraries. If it isn't there, choose the game folder.

- "Set up" copies the DLL into the game folder and renames Panacea's `version.dll` to `version.dll.off`.
- If a mod that is on has Lua scripts, "Set up" also downloads
  [LuaBackend](https://github.com/Sirius902/LuaBackend) and configures it. An existing
  `LuaBackend.toml` is kept.
- Mods install from GitHub as `author/repository`. Git is built in.
- The top of the list wins, like in OpenKH. The order is saved in `mods/order.txt`, last line wins.
- Turning a mod off puts a `_` in front of its folder name.

"Play" starts Kingdom Hearts II with your mods, without the collection's launcher. On Linux it uses the Proton
version and prefix the game last used in Steam, so start it from Steam once before. Steam has to be running, and it only
works with the Steam version of the game. Steam Cloud does not sync saves around "Play", only when you start the
game from Steam.

To also have mods when you start the game from Steam on Linux, paste the launch option the manager shows.

The AppImage looks for a new version when it starts. "Update Keyhole" downloads it, replaces the AppImage and
restarts. If "Set up" shows up after that, select it to update the DLL in the game folder too. Other builds don't
update themselves.

On screens up to 800 lines, like the Steam Deck's, it uses larger controls for touch. Larger screens get a
denser list with the icons in it.

It also works with a controller: D-pad or left stick to move, A to select, B to go back. On a Steam Deck,
add the manager to Steam as a non-Steam game so Steam passes the controls on. Selecting a text field
opens the on-screen keyboard, or press Steam + X.

## Install by hand

1. Copy `target/x86_64-pc-windows-gnu/release/dinput8.dll` next to the game's exe.
2. Rename `version.dll` (Panacea) so it isn't loaded. Both would try to replace the same files.
   Keyhole starts LuaBackend and plugin DLLs itself.
3. On Linux, use the launch option `WINEDLLOVERRIDES="dinput8=n,b" %command%`.

What was loaded, merged or ignored is written to `keyhole.log` in the game folder.

## Mods

    mods/<mod name>/kh2/obj/P_EX100.mdlx
    mods/<mod name>/kh2/remastered/obj/P_EX100.mdlx/-0.dds

Mods apply in the order of `mods/order.txt`, then the rest alphabetically, and later ones win. Start a folder name with `_` to turn it off.
A folder built by OpenKH's mod manager has this layout, so it can be linked in as one mod.

### OpenKH mods

    mods/<mod name>/mod.yml

Mods with a `mod.yml` work as they are, with no build step and no extracted game. The originals a
recipe asks for are read from the `.pkg` when the game loads the file.

- Order: OpenKH's list puts the winning mod first, here the last name wins. The mod manager
  shows the winner on top. Without it, number the folders from the bottom of that list to the top
  (`01 ...`, `02 ...`).
- Methods: `copy`, `binarc`, `listpatch`, `synthpatch`, `kh2msg`, `areadatascript`, `areadataspawn`,
  `spawnpoint`, `bdscript`, `imgd`, `imgz` and `fac`, with `bar`, `imd` and `imz` as other names. Also `bbsarc`
  for Birth by Sleep and `kh1ardresource` for KH1.
- `listpatch` has every list OpenKH has:
  - Tried with real mods: `trsr`, `item`, `fmlv`, `lvup`, `bons`, `plrp`, `enmp`, `przt`, `cmd`, `objentry`,
    `localset`, `libretto`.
  - Compared with what OpenKH builds, but not tried in the game: `arif`, `atkp`, `btlv`, `fmab`, `jigsaw`, `limt`,
    `lvpm`, `magc`, `memt`, `place`, `prty`, `shop`, `sklt`, `slct`, `soundinfo`, `sstm`, `vtbl`, `went`. The same
    goes for `synthpatch` (`recipe`, `condition`, `level`), `fac`, swizzled, 16 colour and truecolour images,
    Japanese and Turkish text, `bbsarc` and `kh1ardresource`.
- `prty` finds characters by their number in this release. OpenKH counts differently after `SoraLM`, so for Donald
  and everyone after him the two change different entries. `DonaldLM` has no entry and is skipped.
- PNGs need sides that are a power of two, up to 1024. Swizzled ones need a width that divides by 128, and a height
  that divides by 64, or by 128 with 16 colours.
- Anything that can't be applied is skipped and named in `keyhole.log`.
- Files this release of the game does not have, such as `msg/jp`, are skipped and counted there.
- Optional parts of a mod collection are left out, there is nowhere to turn them on.
- Lua scripts need `LuaBackend.dll` and `LuaBackend.toml` in the game folder. The manager installs them.

## Tools

    keyhole get <game folder> kh2 out 00battle.bin obj/P_EX100.mdlx    copy single originals out
    keyhole check <game folder> kh2 [mods folder]                      build every override, list problems

## Build and test

On Linux the manager needs the libudev headers.

    cargo build --release --workspace
    cargo build --release --workspace --target x86_64-pc-windows-gnu
    cargo test --workspace
    appimage/build.sh    # target/Keyhole-x86_64.AppImage, needs Docker and appimagetool
    KEYHOLE_GAME=<game folder> KEYHOLE_NAMES=<file with one path per line> cargo test --release -- --ignored

To release, raise the version in both `Cargo.toml` files and attach the AppImage to a GitHub release tagged `v<version>`.
The updater compares that tag with its own version.

## License

Keyhole's own code is under the [MIT License](LICENSE). Parts are adapted from
[OpenKH](https://github.com/OpenKH/OpenKh), which is under the [Apache License 2.0](licenses/OpenKH.txt).
[NOTICE](NOTICE) lists them. The AppImage has the licenses of the libraries built into it in its `licenses` folder.
