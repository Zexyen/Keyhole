<img src="appimage/keyhole.svg" width="96" alt="Keyhole icon: a keyhole with one slice swapped">

# Keyhole

Proof of concept: mod the Kingdom Hearts games on PC without extracting them. For Linux and Windows.

![The mod manager with a list of Kingdom Hearts II mods, and the description of the selected one next to it](docs/images/manager.png)

| Game | Name in mods | State |
|---|---|---|
| Kingdom Hearts II | `kh2` | Used in the game |
| Kingdom Hearts | `kh1` | Tried in the game with a few texture and model mods |
| Re:Chain of Memories | `recom` | Real mods build without errors, not tried in the game |
| Birth by Sleep | `bbs` | Real mods build without errors, not tried in the game |
| Dream Drop Distance (HD 2.8) | `kh3d` | Untested, written from OpenKH's source |

0.2 Birth by Sleep and Kingdom Hearts III use another engine and are not supported.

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

Download it from the [releases](https://github.com/Zexyen/Keyhole/releases):

- **Linux:** make `Keyhole-x86_64.AppImage` executable and run it. The DLL is inside.
- **Windows:** extract all of `Keyhole-x86_64-windows.zip` to a folder of its own and run `keyhole-manager.exe`. Keep
  `dinput8.dll` and `keyhole-menu.exe` next to it, as those are what it copies into the game folder. The exe isn't
  signed, so Windows may warn about it the first time.

The Windows version has only been tried in Wine so far, not on a real Windows PC.

It looks for the games in your Steam libraries. If one isn't there, choose its folder.

The row at the top switches between the games. Each one has its own mods, with their own order. Dream Drop Distance
is in a separate Steam release, so it has its own game folder and needs its own "Set up".

- "Set up" copies the DLL into the game folder. It also turns off Panacea by adding `.off` to the name of its DLL, which
  is `DBGHELP.dll` on Windows and `version.dll` on Linux.
- If a mod that is on has Lua scripts, "Set up" also downloads
  [LuaBackend](https://github.com/Sirius902/LuaBackend) and configures it. An existing
  `LuaBackend.toml` is kept.
- "Replace the slow game menus with Keyhole's", next to "Set up" and in the settings, installs
  [a smaller menu](#game-menu) in both collections. It's off until you turn it on.
- Mods install from GitHub as `author/repository`. Git is built in.
- The top of the list wins, like in OpenKH. The order is saved in `order.txt` next to the mods, last line wins.
- A mod that says it's for another game isn't installed. Many don't say, so pick the right game first.
- Mods for only KH1, Re:CoM or Birth by Sleep used to be in the same list as KH2's. "Set up" moves them to their own.
  It leaves mods for several games in KH2's list, so install those again for each other game.
- Turning a mod off puts a `_` in front of its folder name.
- "Presets" saves the mods that are on, with their order, under a name. Loading a preset turns every other mod off and
  puts them below the preset's mods. Each game has its own presets, in `presets.txt` next to the mods. A preset
  doesn't contain the mods themselves, so it can't bring back one you removed.
- "Export" next to a preset lets you share it. If all its mods are from GitHub, it copies a short code to the clipboard.
  Otherwise it saves a ZIP with the code and the mods that are only on your computer. Mods from GitHub are always
  downloaded from there, so your own edits to them aren't shared.
- To import a preset, paste the code or choose the ZIP under "Presets". It installs the mods you don't have, turned off,
  and "Load" turns them on. If you already have a mod, yours is kept. Mods can run programs, so only import presets from
  people you trust.

"Play" starts the selected game with your mods, without the collection's launcher. On Linux it uses the Proton
version and prefix the game last used in Steam, so start it from Steam once before. Steam has to be running, and it only
works with the Steam version of the game. Steam Cloud does not sync saves around "Play", only when you start the
game from Steam.

To also have mods when you start the game from Steam on Linux, paste the launch option the manager shows. Windows
doesn't need one.

The manager looks for a new version when it starts. "Update Keyhole" downloads it, replaces the AppImage, or the exe,
`dinput8.dll` and `keyhole-menu.exe` on Windows, and restarts. If "Set up" shows up after that, select it to update the
files in the game folder too. On Linux only the AppImage updates itself, other builds don't.

On screens up to 800 lines, like the Steam Deck's, it uses larger controls for touch. Larger screens get a
denser list with the icons in it.

![The same list with larger controls, on a screen the size of the Steam Deck's](docs/images/steam-deck.png)

"Theme" in the settings switches between light and dark. "System" follows Windows, and on Linux it takes the colors of
your KDE color scheme. If you change the scheme while the manager is open, it updates when you switch to its window. On
Linux without KDE, "System" is dark.

It also works with a controller: D-pad or left stick to move, A to select, B to go back. On a Steam Deck,
add the manager to Steam as a non-Steam game so Steam passes the controls on. Selecting a text field
opens the on-screen keyboard, or press Steam + X.

## Game menu

When you start HD 1.5+2.5 ReMIX or HD 2.8 Final Chapter Prologue from Steam, it first shows a menu to choose a game from.
That menu is a whole copy of the game's engine, so it's slow to open. Keyhole's menu lists the games with the cover of the
selected one next to them, and remembers the last one you started. The covers, button icons and sounds are the original
menu's, read from your game folder. So is the music: it plays what the selected game has on its title screen, and fades
over when you select another one. 0.2 Birth by Sleep keeps its music in an encrypted archive, so that one gets the music
of HD 2.8's original menu. On one Linux PC the original of HD 1.5+2.5 took about 28 seconds to show its list
without skipping the logos, and Keyhole's took about 2.

If you have both collections, either one shows the games of both. When you pick a game from the other collection, Steam
starts that one and the game opens right away. That way Steam still syncs its saves, and on Linux it uses the right Proton
prefix. Both have to be in the same Steam library for this.

It works with a keyboard, a mouse and controllers that Windows or Steam Input treats as an Xbox controller, and shows the
buttons of the one you used last. Quitting a game to the menu brings you back to it. The movies (Re:coded and
χ Back Cover), the credits, the key bindings and the button calibration are part of the original menus, so picking one of
those opens the original.

"Melon Mix" is in the place of the 358/2 Days movie, and starts the real game in
[Melon Mix](https://github.com/vitor251093/KHMelonMix). The movie is still in "Original menu".

1. Select "Melon Mix". The first time, it downloads Melon Mix from its GitHub releases to `Image/melon` in the folder of
   HD 1.5+2.5. That's 127 MB on Linux and 18 MB on Windows.
2. Copy your own dump of the 358/2 Days cartridge to `Image/melon/roms/days.nds`. Keyhole doesn't come with the game and
   can't download it.
3. Select "Melon Mix" again.

- Leaving the menu stops the download, and it starts over the next time.
- It gets v0.9.3, the version this was made for. If there's already a `MelonMix.exe` in `Image/melon`, that one is used. To
  update, replace it with a newer one, and on Linux `MelonMix.AppImage` too.
- Don't replace `KINGDOM HEARTS HD 1.5+2.5 Launcher.exe` like Melon Mix's own guide says, as that's where Keyhole's menu is.
- Quitting Melon Mix closes the collection instead of going back to the menu.

"Settings" changes the display, sound and controller settings that the games share. A change is saved right away and
counts from the next game you start. Each collection has its own settings, so what you change is also passed on to the
other one, the next time that one starts. Settings you don't touch stay different if they were. The menu is as
loud as "Master volume", "Music" and "Sound effects" are set, so turn "Music" down to 0 if you don't want any.

"Mods" has the mods of every game the manager knows, in a list that takes the whole screen. Left and right on "Game" switch
to another game. Changes count from the next time that game starts.

- Select a mod to turn it on or off, and move it with left and right. The higher one wins, like in the manager.
- "Update all" gets the newest version of every mod that came from GitHub.
- "Install" gets the mod whose GitHub link you copied, as there's nowhere to type one. Mods can run programs, so only
  install ones you trust.
- While something is downloading you can't leave the list, as starting a game would stop it halfway.
- "Set up", presets and removing mods are only in the manager. The menu says so when a game needs "Set up".
- On Linux, a mod that is a link to another folder can only be turned on or off in the manager. The menu runs in Proton,
  which would move the folder the link points at.

The menu also looks for a new version of Keyhole when it opens, and says so at the bottom. Update it in the manager, and
then select "Set up" there to update the menu too.

"Ultrawide" in the settings fills screens that aren't 16:9, in every game the menu starts except 0.2 Birth by Sleep. It's off
until you turn it on. It's [KH-Ultrawide](https://github.com/Zexyen/KH-Ultrawide), which is built into Keyhole, so you
don't have to install it as a mod. Its page says what still looks wrong in which game.

- Set "Screen mode" to "Borderless", otherwise the game may not use the whole screen.
- Each collection needs "Set up" in the manager, and the launch option on Linux, like for other mods.
- It changes both collections at once if both have Keyhole's menu. Turning the menu off turns this off too.
- If you have KH-Ultrawide in a game's list of mods, that copy is used there, also when this setting is off.
- Don't use it together with ReFined, which has its own ultrawide support for Kingdom Hearts II.

"Skip intros" takes you straight to the main menu when a game starts, without the logos, the drawings and the movie before
it. It works in every game the menu starts except 0.2 Birth by Sleep, and it's off until you turn it on.

- Each collection needs "Set up" in the manager, and the launch option on Linux, like for other mods.
- It changes both collections at once if both have Keyhole's menu. Turning the menu off turns this off too.
- Without Keyhole's menu, put an empty file called `keyhole-skip-intros.txt` in the game folder to turn it on.
- If nothing is skipped, `keyhole.log` in the game folder says why.

"60 FPS cutscenes" plays the cutscenes that the games draw themselves at 60 FPS, where they normally drop to 30. It works in
every game the menu starts except 0.2 Birth by Sleep, and it's off until you turn it on.

- Set "Frame rate" to "60" or higher, as cutscenes stay at 30 if that's what you chose there. Above 60, only the camera can
  get smoother.
- Movies stay at 30, as that's how they were recorded. Most of Re:Chain of Memories' cutscenes are movies.
- Kingdom Hearts' cutscenes get slightly shorter, about 0.1 seconds at some of the cuts between shots.
- Only the first cutscenes of each game were compared with the original. In Re:Chain of Memories, those were movies
  or already ran at 60, so the setting isn't confirmed to do anything there.
- It needs "Set up" and the launch option like "Skip intros", and turning the menu off turns this off too.
- Without Keyhole's menu, put an empty file called `keyhole-60fps-cutscenes.txt` in the game folder to turn it on.
- Don't use it together with another mod that unlocks the cutscenes, such as ReFined.

About the menu itself:

- It's only for the Steam versions, not for Epic.
- The originals are kept in the game folders with `.original.exe` at the end of their name. Don't delete them, as
  turning the option off puts them back.
- Steam puts the original back when it updates or verifies the game. The manager then shows "Set up" for the games in that
  collection, which installs Keyhole's again.

## Install by hand

1. Copy `dinput8.dll` next to the game's exe. It's in the Windows zip, or in `target/x86_64-pc-windows-gnu/release`
   when you build it.
2. Rename Panacea's DLL so it isn't loaded: `DBGHELP.dll` on Windows, `version.dll` on Linux. Both would try to replace
   the same files. Keyhole starts LuaBackend and plugin DLLs itself.
3. On Linux, use the launch option `WINEDLLOVERRIDES="dinput8=n,b" %command%`.

What was loaded, merged or ignored is written to `keyhole.log` in the game folder.

## Mods

    mods/<mod name>/kh2/obj/P_EX100.mdlx
    mods/<mod name>/kh2/remastered/obj/P_EX100.mdlx/-0.dds

The other games have their own folder of mods inside `mods`, named as in the table at the top. The mods in it look the same:

    mods/kh1/<mod name>/kh1/xa_ex_0010.mdls
    mods/kh1/<mod name>/mod.yml

Mods apply in the order of `order.txt` in the same folder, then the rest alphabetically, and later ones win. Start a folder name with `_` to turn it off.
A folder built by OpenKH's mod manager has this layout, so it can be linked in as one mod.

### OpenKH mods

    mods/<mod name>/mod.yml

Mods with a `mod.yml` work as they are, with no build step and no extracted game. The originals a
recipe asks for are read from the `.pkg` when the game loads the file.

- Game: a `mod.yml` without a `game` is for the game whose folder it's in.
- HD assets: KH1, Re:CoM and Dream Drop Distance find them by name, so mods can add new ones, as in Panacea. In KH1
  the name of a new image has to be its place in the file, such as `-16ecb0.dds`.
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

`src/ultrawide.dll` is a copy of the one in [KH-Ultrawide](https://github.com/Zexyen/KH-Ultrawide). To update it, copy the
new one over it.

On Linux the manager needs the libudev headers. The Windows version is built with MinGW, also from Linux.

    cargo build --release --workspace
    cargo build --release --workspace --target x86_64-pc-windows-gnu
    cargo test --workspace
    appimage/build.sh    # the AppImage and the Windows zip in target, needs Docker, appimagetool and zip
    KEYHOLE_GAME=<game folder> KEYHOLE_NAMES=<file with one path per line> cargo test --release -- --ignored

To release, raise the version in all three `Cargo.toml` files and attach the AppImage and the Windows zip to a GitHub
release tagged `v<version>`. Keep their names, as the updater downloads them by name. It compares the tag with its own
version.

## License

Keyhole's own code is under the [MIT License](LICENSE). Parts are adapted from
[OpenKH](https://github.com/OpenKH/OpenKh), which is under the [Apache License 2.0](licenses/OpenKH.txt).
[NOTICE](NOTICE) lists them. The AppImage and the Windows zip have the licenses of the libraries built into them in their `licenses` folder.
