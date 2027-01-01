//! The games this menu has, from both collections. Those are separate on Steam, and each starts its own copy of the menu.
use crate::art::Frame;
use crate::music::Source;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

/// Their own menus work the same way, so only what's listed here differs.
pub struct Collection {
    /// Its number on Steam, and the folder Steam installs it in.
    pub app: &'static str,
    pub folder: &'static str,
    /// The shared memory that the number of the next game is written to.
    pub memory: &'static str,
    /// What the original menu is called while this one has its name.
    original: &'static str,
    /// The archive with the original menu's files.
    pub archive: &'static str,
    /// Where the pictures are in their files.
    pub frame: Frame,
    /// Its folder in "My Games", and the settings in there.
    pub documents: &'static str,
    pub config: &'static str,
}

pub static COLLECTIONS: [Collection; 2] = [
    Collection {
        app: "2552430",
        folder: "KINGDOM HEARTS -HD 1.5+2.5 ReMIX-",
        memory: "Mare_mem",
        original: "KINGDOM HEARTS HD 1.5+2.5 Launcher.original.exe",
        archive: "mare",
        // Without the soft edge around the picture.
        frame: Frame { left: 16, top: 44, width: 1262, height: 920, cover: 692 },
        documents: "KINGDOM HEARTS HD 1.5+2.5 ReMIX",
        config: "config1525.dat",
    },
    Collection {
        app: "2552440",
        folder: "KINGDOM HEARTS HD 2.8 Final Chapter Prologue",
        memory: "rebellis_mem",
        original: "KINGDOM HEARTS HD 2.8 Launcher.original.exe",
        archive: "launcher28",
        // Only the part right of the logo, which would be cut off.
        frame: Frame { left: 640, top: 26, width: 736, height: 716, cover: 538 },
        documents: "KINGDOM HEARTS HD 2.8 Final Chapter Prologue",
        config: "config28.dat",
    },
];

pub struct Cover {
    /// The name of the picture in the game's files.
    pub name: &'static str,
    /// A color that goes with it on a dark background.
    pub color: u32,
    /// Where the part starts that is shown when there's no room for all of it.
    pub from: usize,
}

pub struct Item {
    pub title: &'static str,
    /// What to know before picking it.
    pub note: &'static str,
    /// The number that starts it.
    pub code: i32,
    /// What it's listed under.
    pub heading: &'static str,
    /// Which of `COLLECTIONS` a game is in.
    pub home: Option<usize>,
    pub cover: Option<Cover>,
    /// What plays on its title screen.
    pub music: Option<Source>,
}

/// The movies are part of the original menu, so that one has to run for them. Never written to the shared memory.
pub const ORIGINAL: i32 = -1;
/// Opens the settings in this menu, so it isn't a number either.
pub const SETTINGS: i32 = -2;
/// The same for the mods.
pub const MODS: i32 = -3;
/// Melon Mix isn't part of the collection, so this menu starts it itself.
pub const MELON: i32 = -4;
/// What's in the shared memory until something else is written, and closes the collection.
pub const QUIT: i32 = 256;

const HD15: (usize, &str) = (0, "HD 1.5 ReMIX");
const HD25: (usize, &str) = (0, "HD 2.5 ReMIX");
const HD28: (usize, &str) = (1, "HD 2.8 Final Chapter Prologue");

const fn game(of: (usize, &'static str), title: &'static str, code: i32, name: &'static str, color: u32, from: usize, music: Source) -> Item {
    let note = match code {
        ORIGINAL => "Movie",
        MELON => "358/2 Days",
        _ => "",
    };
    Item { title, note, code, heading: of.1, home: Some(of.0), cover: Some(Cover { name, color, from }), music: Some(music) }
}

const fn other(title: &'static str, note: &'static str, code: i32) -> Item {
    Item { title, note, code, heading: "", home: None, cover: None, music: None }
}

use Source::{Archive, Video};

/// The music was found by recording the title screens and comparing that with every music file there is.
pub static ITEMS: [Item; 13] = [
    game(HD15, "Kingdom Hearts Final Mix", 1, "khfm", 0x5b93f0, 0, Archive("dt", "kh1", 0x35281b8f20c5dceacb454c9b290cc704)),
    game(HD15, "Re:Chain of Memories", 2, "recom", 0xc9ccd6, 0, Archive("dt", "recom", 0x3563dea629b730768b66b3e2080ed80b)),
    game(HD15, "Melon Mix", MELON, "days", 0xf08468, 0, Archive("", "mare", 0x0b028309da680073f268ee0833b2aa19)),
    game(HD25, "Kingdom Hearts II Final Mix", 3, "kh2", 0x3da5ff, 0, Archive("dt", "kh2", 0x27b3433d15a9cced2ee6bd02332227fd)),
    game(HD25, "Birth by Sleep Final Mix", 4, "bbs", 0x7fd0f5, 0, Archive("dt", "bbs", 0x55d5cc65bf1bdb7c6a53b3d6f6abb72c)),
    game(HD25, "Re:coded", ORIGINAL, "recoded", 0xf2b544, 0, Archive("", "mare", 0xd06ac941694b08eb9594080f7e9fb95d)),
    // The original reuses names of pictures from the other collection.
    game(HD28, "Dream Drop Distance", 1, "kh2", 0xf0705f, 110, Archive("dt", "kh3d", 0x3e6d6c41e4d8762214fdccdbe2b9e529)),
    // Its own music is in an encrypted archive, so this is what the original menu of HD 2.8 plays.
    game(HD28, "0.2 Birth by Sleep", 2, "bbs", 0x6fa8ff, 20, Archive("", "launcher28", 0x4cc8486c5da1537542b29cd30666d355)),
    game(HD28, "\u{3c7} Back Cover", ORIGINAL, "recoded", 0xb59cf5, 60, Video("STEAM/KH3D/Launcher/MOVIE/key_title01.mp4")),
    other("Mods", "", MODS),
    other("Settings", "", SETTINGS),
    other("Original menu", "Key bindings, credits", ORIGINAL),
    other("Quit", "", QUIT),
];

/// Says which game to start, in the folder of its collection, as Steam can't pass that on without asking.
const START: &str = "keyhole-menu-start.txt";
/// Settings that were changed in the other collection's menu, as lines with a place in the file and its new value.
const CHANGES: &str = "keyhole-menu-settings.txt";

/// The other collection's folder, if this menu is installed there too.
// shortcut: only looks next to this collection, have the manager write down the folder if people split them over two Steam libraries.
pub fn neighbor(here: &Path, home: usize) -> Option<PathBuf> {
    let other = &COLLECTIONS[1 - home];
    let folder = here.parent()?.join(other.folder);
    folder.join(other.original).is_file().then_some(folder)
}

pub fn leave_start(folder: &Path, item: usize) -> io::Result<()> {
    fs::write(folder.join(START), item.to_string())
}

/// The game that the other menu asked for. If Steam took too long or never started, it's from some other day.
pub fn take_start(here: &Path, home: usize) -> Option<usize> {
    let path = here.join(START);
    let age = fs::metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    let item: Option<usize> = fs::read_to_string(&path).ok().and_then(|t| t.trim().parse().ok());
    fs::remove_file(&path).ok()?;
    item.filter(|i| age < Duration::from_secs(600) && ITEMS.get(*i).is_some_and(|i| i.home == Some(home)))
}

/// Adds to what the other menu hasn't picked up yet.
pub fn leave_changes(folder: &Path, changes: &[(usize, i16)]) -> io::Result<()> {
    let mut all = read_changes(folder);
    all.extend(changes.iter().copied());
    fs::write(folder.join(CHANGES), all.iter().map(|(at, value)| format!("{at} {value}\n")).collect::<String>())
}

pub fn read_changes(here: &Path) -> BTreeMap<usize, i16> {
    let text = fs::read_to_string(here.join(CHANGES)).unwrap_or_default();
    let change = |l: &str| l.split_once(' ').and_then(|(at, value)| Some((at.parse().ok()?, value.parse().ok()?)));
    text.lines().filter_map(change).collect()
}

pub fn forget_changes(here: &Path) {
    let _ = fs::remove_file(here.join(CHANGES));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_menus_pass_things_on_once() {
        let library = std::env::temp_dir().join(format!("keyhole-neighbor-{}", std::process::id()));
        let [a, b] = [0, 1].map(|i| library.join(COLLECTIONS[i].folder));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        assert_eq!(neighbor(&a, 0), None, "its menu is still the original");
        fs::write(b.join(COLLECTIONS[1].original), "").unwrap();
        assert_eq!(neighbor(&a, 0), Some(b.clone()));
        assert_eq!(neighbor(&b, 1), None);

        assert_eq!(take_start(&b, 1), None);
        leave_start(&b, 6).unwrap();
        assert_eq!(take_start(&b, 1), Some(6));
        assert_eq!(take_start(&b, 1), None, "only once");
        // A game from the wrong collection would send it back and forth, and the others aren't games.
        for wrong in [0, 9, 99] {
            leave_start(&b, wrong).unwrap();
            assert_eq!(take_start(&b, 1), None);
        }
        leave_start(&b, 6).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(601);
        fs::File::options().write(true).open(b.join(START)).unwrap().set_modified(old).unwrap();
        assert_eq!(take_start(&b, 1), None, "too old");
        assert!(!b.join(START).exists());

        leave_changes(&b, &[(0x18, 1), (0x20, -5)]).unwrap();
        leave_changes(&b, &[(0x18, 2)]).unwrap();
        assert_eq!(read_changes(&b), BTreeMap::from([(0x18, 2), (0x20, -5)]));
        forget_changes(&b);
        assert!(read_changes(&b).is_empty());
        fs::remove_dir_all(&library).unwrap();
    }
}
