# How Keyhole works

Keyhole mods the Kingdom Hearts games on PC while the game's archives stay exactly as they were installed. This page
explains what happens between the game asking for a file and getting a modded one, and how that differs from
[OpenKH](https://github.com/OpenKH/OpenKh).

## What the game does

The game's files are in pairs of archives in `Image/dt`, such as `kh2_first.hed` and `kh2_first.pkg`.

- The `.hed` is an index. Each entry is 32 bytes: the MD5 of the file's path, its offset in the `.pkg` and two sizes.
- The `.pkg` holds the files. Each one starts with a small header, then a table of its HD textures and sounds,
  then the file itself, then those HD assets.

To load a file, the game hashes the path, finds the hash in the index, seeks to the offset in the `.pkg` and reads.

## What Keyhole changes

```mermaid
flowchart TD
    A[Game opens a .hed] --> B[Keyhole returns an edited copy of the index]
    B --> C[Game seeks in the .pkg]
    C --> D{Offset past 1 TiB?}
    D -- no --> E[Real archive]
    D -- yes --> F[Keyhole builds the file in memory]
    F --> G[Original from the .pkg]
    F --> H[Files and recipes from your mods]
```

### 1. Hooking the reads

The game loads `dinput8.dll` from its own folder because it uses DirectInput. Keyhole's version passes DirectInput
calls on to the real one, and points four entries of the game's import table at itself: `_sopen_dispatch`,
`_lseeki64`, `_read` and `_close`. The entries are found by name. If one is missing, Keyhole hooks nothing and only
passes DirectInput on.

Code: [`src/hook.rs`](../src/hook.rs)

### 2. Editing the index

When the game opens its first `.hed`, Keyhole lists the files your mods change. The game then reads a copy of the
index from memory, in which every changed file has a made-up offset. The first one is at 1 TiB and the next ones
follow 4 GiB apart, far past the end of any real archive. Files that only exist in a mod are added to the end of
the first index.

Code: [`src/vfs.rs`](../src/vfs.rs)

### 3. Answering the reads

A seek to a normal offset goes to the real archive. A seek to a made-up offset tells Keyhole which file the game wants,
so it builds that file in memory and answers the reads from there.

Files are built when the game asks for them, each time it asks. That's why an edited mod file shows up the next time
the game loads it. The list of mods, their order, each `mod.yml` and the list of files in each mod are read once, so
restart the game after changing those.

### 4. Building a file

Keyhole reads the original from the `.pkg`, then applies each mod from lowest to highest priority
([`src/overlay.rs`](../src/overlay.rs)):

| The mod has | What happens |
|---|---|
| A whole file | It replaces the original, or is merged if a lower mod changed the same file |
| A `mod.yml` recipe | The recipe edits the result so far |
| A copy of another game file | That file is read from the `.pkg` and used instead |
| A file under `raw/` | It's used with the HD assets stored inside it |

**Merging** works on BAR files, the containers most of the game's data is in. Keyhole compares the mod's version with
the original, so it knows which entries the mod really changed, and applies only those. If two mods change the same
stat table and it kept its size, they are merged 4 bytes at a time. If both change the same 4 bytes, or the file can't
be merged, the higher mod wins. Code: [`src/bar.rs`](../src/bar.rs)

**HD assets** are linked to a position in the original file, so they break when a mod makes something before them
longer. Keyhole looks for the original texture's pixels in the modded file and moves the link there. If the
mod changed those pixels and has no HD version, the old HD texture is dropped so it doesn't cover the mod's.

That's how it works for KH2 and Birth by Sleep. KH1, Re:Chain of Memories and Dream Drop Distance go by the asset's
name, so Keyhole does what Panacea does there: a mod's asset replaces the one with the same name or is added, and the
others stay. KH1 also stores the size of the PS2 texture with each image. Keyhole looks it up in a list in the game's
exe when a mod's image no longer fits the size the game has for it.

### When something goes wrong

A recipe that fails is skipped. If a file can't be built, the game gets the original. Both are written to
`keyhole.log` in the game folder.

## The game menu

Steam starts `KINGDOM HEARTS HD 1.5+2.5 ReMIX.exe`, which has no window. It starts the menu,
`KINGDOM HEARTS HD 1.5+2.5 Launcher.exe`, and waits for it to close. Before that the menu writes a number into 4 bytes of
shared memory called `Mare_mem`, which says what to start next. The games do the same when you quit them.

| Number | What starts next |
| --- | --- |
| 0 | The menu, with `-reboot=true` to skip the logos |
| 1 | Kingdom Hearts, with `-reboot=true` when it comes from itself or the theater |
| 2 | Re:Chain of Memories |
| 3 | Kingdom Hearts II |
| 4 | Birth by Sleep |
| 10 | The theater of Kingdom Hearts |
| 256, or nothing written | Nothing, the collection closes |

HD 2.8 works the same way with other names: `KINGDOM HEARTS HD 2.8 Final Chapter Prologue.exe` starts
`KINGDOM HEARTS HD 2.8 Launcher.exe`, and the memory is called `rebellis_mem`. 1 is Dream Drop Distance and 2 is 0.2 Birth
by Sleep.

Keyhole's menu takes the place of the second exe and writes the same numbers, so the rest doesn't notice. For the movies
it starts the original menu and waits for it, and that one writes the number.

For Melon Mix it runs `Image/melon/MelonMix.exe -f Image/melon/roms/days.nds` in the collection's folder, the same as the
launcher that comes with Melon Mix. Nothing is written to the memory, so the collection closes after it. On Linux that exe only
starts the AppImage next to it, and closes before the game does.

A game from the other collection can't be started like that, as it's another game to Steam. The menu writes which one it is
to `keyhole-menu-start.txt` in the folder of the other collection, and opens `steam://rungameid/` with its number. The menu
there finds the file, deletes it and starts the game without showing itself. Changed settings are passed on in
`keyhole-menu-settings.txt`.

The title music comes out of each game's archives, except for Melon Mix and the movies, which have it with the original menu, and
χ Back Cover, which has a video for its title screen. Most of it is Ogg Vorbis inside one of Square Enix's `.scd` files with
only the header scrambled. Which file belongs to which game is in [`menu/src/collections.rs`](../menu/src/collections.rs).

The covers, button icons and sounds come out of `Image/Mare.pkg` and `Image/Launcher28.pkg`, which have the same format as
the games' archives. The settings are in `config1525.dat` and `config28.dat`, in the folder of your Steam account under
`Documents/My Games`. Keyhole only changes the two bytes of the setting you change, and leaves the file alone if it isn't
the version it knows. The places of the settings in it are in [`menu/src/settings.rs`](../menu/src/settings.rs).
"Ultrawide" isn't the game's setting, so it's not in that file. It's on while `keyhole-ultrawide.txt` is in the game
folder, and the DLL then loads the mod that's built into it as a plugin.

"Skip intros" works the same way with `keyhole-skip-intros.txt`. The games can already skip their intro, when you press a
button or come back to the title, so the DLL changes one or two checks in the game's memory to always do that. It finds
them by the bytes of the code around them, and changes nothing if it doesn't find them all. Code:
[`src/intro.rs`](../src/intro.rs)

"60 FPS cutscenes" does the same with `keyhole-60fps-cutscenes.txt`. The games ask for 30 FPS when a cutscene starts, but
they can scale its speed to any frame rate up to 60. The DLL makes them ask for the frame rate from the settings instead.
Code: [`src/cutscenes.rs`](../src/cutscenes.rs)

"Mods" uses the manager's own code for everything it changes, in [`manager/src/mods.rs`](../manager/src/mods.rs). On Linux
the menu runs in Wine, which renames and deletes the folder a link points at instead of the link, so it leaves linked mods
alone.

Code: [`menu/src/main.rs`](../menu/src/main.rs), [`menu/src/modlist.rs`](../menu/src/modlist.rs), [`menu/src/collections.rs`](../menu/src/collections.rs)

## Compared to OpenKH

OpenKH's mod manager normally works in three steps: it extracts the game's files to disk, builds your mods into a `mod`
folder, and its loader, Panacea, makes the game read from that folder. Like Keyhole, this leaves the archives
untouched. The difference is the extraction and the build.

This comparison is based on OpenKH's source and documentation as of 22 December 2026
([`8623094`](https://github.com/OpenKH/OpenKh/tree/8623094673ff9bd1c685c34f1a6afd495f099326)).

| | Keyhole | OpenKH with Panacea |
|---|---|---|
| Extracted game files | None | Needed for mods that change game files. Its setup lists 43 GB for KH2, about 80% of which are HD files you can skip |
| After changing mods or their order | Restart the game | Build again, which empties and refills the `mod` folder, then restart the game |
| After editing a file in a mod | Shows on the next load | Build again. Panacea also has a `dev_path` setting that reads loose files from a folder |
| Two mods with the same whole BAR file | Merged | The higher mod's file replaces the other |
| Two mods with recipes for the same file | Both apply | Both apply |
| How it hooks the game | Four imported functions, found by name | Over 20 functions inside the game, found by byte patterns |

### What you gain

- **Disk space and setup time.** There's nothing to extract, and no second copy of your mods in a build folder.
- **No build to forget.** The game always gets what is in the mods folder now.
- **Fewer conflicts.** Mods that ship a whole `00battle.bin` or `03system.bin` can work together, as long as they change
  different values.
- **Less that a game update can break.** File loading depends on names in the import table and on the archive format, not
  on what the game's compiled code looks like. An update that changes the archive format would still break it. Calling
  plugins every frame depends on more: it's found through a class name in the game.

### What it costs

Keyhole does the work while the game loads instead of once in a build. On one Linux PC with 18 mods, `keyhole check`
built all 2444 changed files in about 3 seconds, or a little over 1 ms per file on average. Loading times inside the game
haven't been measured.

### When to use OpenKH

OpenKH does a lot that Keyhole doesn't:

- The PS2 versions.
- Its support for the other games is used by people. Keyhole's has only been tried in the game with KH2, the README
  [says how far the others are](../README.md#keyhole).
- Its `mod.yml` recipes are what mods are made and tested with. Keyhole has all of the methods and lists, but some have never been tried in the game. The README [says which](../README.md#openkh-mods).
- Optional parts of mod collections, and presets for your mod list.
- Custom music in formats the game can't play itself.
- Tools for making mods. Keyhole can only copy single originals out with `keyhole get`.

OpenKH can also patch the archives directly, without extracting them first. That changes the game's files, so you need
its backup, or a repair through Steam or Epic, to get back to the original game.

Keyhole wouldn't exist without OpenKH. The mod format, the archive decryption and most of the knowledge of the game's
data come from there. [NOTICE](../NOTICE) lists the details.
