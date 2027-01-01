//! Takes the place of a collection's own game menu, which is a whole copy of the game's engine and slow to start.
//! The exe that Steam starts, such as `KINGDOM HEARTS HD 1.5+2.5 ReMIX.exe`, starts it, waits for it to close, and then
//! starts the game whose number it left in shared memory. When that game closes with a 0 there, this menu is started again.
#![windows_subsystem = "windows"]
#![cfg_attr(not(windows), allow(dead_code))]

mod art;
mod collections;
mod modlist;
mod music;
mod pad;
#[cfg(windows)]
mod places;
#[cfg(windows)]
mod player;
mod settings;
mod sound;
#[cfg(windows)]
mod window;

/// A crash halfway leaves the old file in place.
fn replace(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let new = path.with_extension("new");
    std::fs::write(&new, data)?;
    std::fs::rename(new, path)
}

#[cfg(windows)]
fn main() {
    use collections::{COLLECTIONS, ITEMS, MELON, ORIGINAL, QUIT, leave_start, neighbor, take_start};
    use std::{env, fs, process::Command};
    let Some((home, memory)) = COLLECTIONS.iter().enumerate().find_map(|(i, c)| Some((i, window::shared_memory(c.memory)?))) else {
        return window::error("Start the collection from Steam. This menu can't start games by itself.");
    };
    let exe = env::current_exe().unwrap_or_default();
    let here = exe.parent().unwrap_or(&exe);
    let other = neighbor(here, home);
    // The manager also recognizes this exe by the name of this file.
    let last = here.join("keyhole-menu.txt");
    let place = take_start(here, home).inspect(|_| window::update_settings(home, here)).or_else(|| {
        let place = fs::read_to_string(&last).ok().and_then(|p| p.trim().parse().ok());
        window::choose(home, here, other.clone(), place.unwrap_or(0))
    });
    let Some(item) = place.and_then(|p| ITEMS.get(p)).filter(|i| i.code != QUIT) else { return };
    let place = place.unwrap_or_default();
    // Not remembering the game is no reason to not start it.
    let _ = fs::write(last, place.to_string());
    if let Some(home) = item.home.filter(|h| *h != home) {
        // Steam has to start the other collection, as it syncs the saves, and on Linux they're in a prefix of its own.
        let asked = other.ok_or("it's gone".into()).and_then(|o| leave_start(&o, place).map_err(|e| e.to_string()));
        if let Err(e) = asked.and_then(|()| window::open(&format!("steam://rungameid/{}", COLLECTIONS[home].app))) {
            window::error(&format!("{} did not start: {e}", item.title));
        }
        return;
    }
    if item.code == MELON {
        let [melon, rom] = keyhole_manager::mods::MELON_FILES;
        // It looks for the collection's movies, and on Linux for its AppImage, from the folder it's started in.
        if let Err(e) = Command::new(here.join(melon)).args(["-f", rom]).current_dir(here).status() {
            window::error(&format!("Melon Mix did not start: {e}"));
        }
        return;
    }
    if item.code != ORIGINAL {
        return window::write(memory, item.code);
    }
    // It writes to the shared memory itself. HD 2.8 passes on the language, and the last argument skips the company logos.
    let reboot = "-reboot=true";
    let passed = env::args_os().skip(1).filter(|a| a != reboot);
    if let Err(e) = Command::new(exe.with_extension("original.exe")).args(passed).arg(reboot).status() {
        window::error(&format!("The original menu did not start: {e}"));
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The menu only runs next to the game, build it with --target x86_64-pc-windows-gnu");
}
