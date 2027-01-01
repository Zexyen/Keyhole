//! The settings all games of a collection share, which both collections keep in the same way. They read the file again each time one starts.
use crate::{collections, replace};
use dinput8::plugins::{CUTSCENES, SKIP_INTROS, ULTRAWIDE, is_on, turn};
use std::path::{Path, PathBuf};

pub enum Kind {
    /// The values there are, and what to call them.
    List(&'static [(&'static str, i16)]),
    /// The lowest and highest number.
    Number(i16, i16),
    /// In steps of 0.1, where 0 is 1.0.
    Speed,
    /// Two numbers next to each other.
    Size,
    /// One of Keyhole's own, and what to call it when it's on. It's not in the file, so it has no place there.
    Own(&'static str, &'static str),
}

pub struct Setting {
    pub name: &'static str,
    /// Where it is in the file.
    at: usize,
    kind: Kind,
}

const fn setting(name: &'static str, at: usize, kind: Kind) -> Setting {
    Setting { name, at, kind }
}

const MODE: usize = 0x18;
const SIZE: usize = 0x1a;
const FILTER: usize = 0x24;
const STRENGTH: usize = 0x26;
const MASTER: usize = 0x28;
const MUSIC: usize = 0x2a;
const EFFECTS: usize = 0x2c;
const ICONS: usize = 0x30;
const CONFIRM: usize = 0x32;
const BORDERLESS: i16 = 1;
const WINDOWED: i16 = 2;

/// Found in the original's own code for its defaults, and by changing the file and looking at what the original shows.
pub const SETTINGS: [Setting; 18] = [
    setting("Screen mode", MODE, Kind::List(&[("Fullscreen", 0), ("Borderless", BORDERLESS), ("Windowed", WINDOWED)])),
    setting("Resolution", SIZE, Kind::Size),
    setting("Ultrawide", 0, Kind::Own(ULTRAWIDE, "On, except Re:CoM")),
    setting("Skip intros", 0, Kind::Own(SKIP_INTROS, "On")),
    setting("Frame rate", 0x1e, Kind::List(&[("30", 0), ("60", 1), ("120", 2), ("Unlocked", 3)])),
    setting("60 FPS cutscenes", 0, Kind::Own(CUTSCENES, "On")),
    setting("V-Sync", 0x22, Kind::List(&[("Off", 0), ("On", 1)])),
    setting("Brightness", 0x20, Kind::Number(-50, 50)),
    setting("Color filter", FILTER, Kind::List(&[("Off", 0), ("Protanopia", 1), ("Deuteranopia", 2), ("Tritanopia", 3)])),
    setting("Filter strength", STRENGTH, Kind::Number(1, 10)),
    setting("Master volume", MASTER, Kind::Number(0, 10)),
    setting("Music", MUSIC, Kind::Number(0, 10)),
    setting("Sound effects", EFFECTS, Kind::Number(0, 10)),
    setting("Voices", 0x2e, Kind::Number(0, 10)),
    setting("Confirm button", CONFIRM, Kind::List(&[("A / Cross", 0), ("B / Circle", 1)])),
    setting("Button icons", ICONS, Kind::List(&[("Xbox", 1), ("PlayStation", 2), ("Generic", 3)])),
    setting("Keyboard layout", 0x34, Kind::List(&[("QWERTY", 0), ("AZERTY", 1), ("QWERTZ", 2)])),
    setting("Mouse sensitivity", 0x38, Kind::Speed),
];

pub struct Config {
    path: PathBuf,
    /// The game folder.
    here: PathBuf,
    data: Vec<u8>,
    /// What the screen can show, from small to large.
    sizes: Vec<(i16, i16)>,
    screen: (i16, i16),
    /// The other collection, whose menu gets the same changes.
    pub other: Option<PathBuf>,
}

impl Config {
    /// Nothing if the file isn't there yet, or isn't the version this knows.
    pub fn open(path: PathBuf, here: PathBuf, mut sizes: Vec<(i16, i16)>, screen: (i16, i16)) -> Option<Self> {
        let data = std::fs::read(&path).ok()?;
        // The list of what a screen can show doesn't always have the size it's using.
        sizes.push(screen);
        sizes.retain(|s| s.0 >= 1280 && s.1 >= 720);
        sizes.sort();
        sizes.dedup();
        (data.len() == 508 && data.starts_with(b"SET-\x08\0\0\0\xfc\x01\0\0")).then_some(Self { path, here, data, sizes, screen, other: None })
    }

    /// Takes over what was changed in the other collection's menu.
    pub fn update(&mut self, here: &Path) -> Result<(), String> {
        let known = |at: &usize| SETTINGS.iter().any(|s| s.at == *at && !matches!(s.kind, Kind::Own(..))) || *at == SIZE + 2;
        let before = self.data.clone();
        for (at, value) in collections::read_changes(here).into_iter().filter(|(at, _)| known(at)) {
            self.set(at, value);
        }
        if self.data != before {
            self.save(before)?;
        }
        collections::forget_changes(here);
        Ok(())
    }

    fn save(&mut self, before: Vec<u8>) -> Result<(), String> {
        replace(&self.path, &self.data).map_err(|e| {
            self.data = before;
            format!("The setting was not saved: {}: {e}", self.path.display())
        })
    }

    fn get(&self, at: usize) -> i16 {
        i16::from_le_bytes([self.data[at], self.data[at + 1]])
    }

    fn set(&mut self, at: usize, value: i16) {
        self.data[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    /// How loud the games play their sound effects, from 0 to 1.
    pub fn volume(&self) -> f32 {
        self.loudness(EFFECTS)
    }

    /// The same for their music.
    pub fn music(&self) -> f32 {
        self.loudness(MUSIC)
    }

    fn loudness(&self, of: usize) -> f32 {
        [MASTER, of].iter().map(|at| self.get(*at).clamp(0, 10) as f32 / 10.0).product()
    }

    pub fn swapped(&self) -> bool {
        self.get(CONFIRM) == 1
    }

    /// Which of the three kinds of controller icons to show.
    pub fn icons(&self) -> usize {
        self.get(ICONS).clamp(1, 3) as usize - 1
    }

    /// A window has to be lower than the screen, like in the original.
    fn choices(&self) -> Vec<(i16, i16)> {
        let windowed = self.get(MODE) == WINDOWED;
        let fits = |s: &(i16, i16)| !windowed || s.0 <= self.screen.0 && s.1 < self.screen.1;
        self.sizes.iter().copied().filter(fits).collect()
    }

    pub fn value(&self, of: &Setting) -> String {
        let now = self.get(of.at);
        match of.kind {
            Kind::List(list) => list.iter().find(|v| v.1 == now).map_or("Unknown", |v| v.0).into(),
            Kind::Number(..) if of.at == STRENGTH && self.get(FILTER) == 0 => "Off".into(),
            Kind::Number(..) => now.to_string(),
            Kind::Speed => format!("{:.1}", 1.0 + now as f32 / 10.0),
            Kind::Size if self.get(MODE) == BORDERLESS => "Same as the screen".into(),
            Kind::Size => format!("{now} x {}", self.get(of.at + 2)),
            Kind::Own(file, on) => if is_on(&self.here, file) { on } else { "Off" }.into(),
        }
    }

    /// Moves a setting one step forward or back and saves it. Says whether anything changed.
    pub fn change(&mut self, of: &Setting, forward: bool) -> Result<bool, String> {
        let before = self.data.clone();
        let now = self.get(of.at);
        let step = if forward { 1 } else { -1 };
        let next = |place: Option<usize>, len: usize| place.map_or(0, |p| (p + if forward { 1 } else { len - 1 }) % len);
        match of.kind {
            Kind::List(list) => self.set(of.at, list[next(list.iter().position(|v| v.1 == now), list.len())].1),
            Kind::Number(..) if of.at == STRENGTH && self.get(FILTER) == 0 => (),
            Kind::Number(low, high) => self.set(of.at, now.saturating_add(step).clamp(low, high)),
            Kind::Speed => self.set(of.at, now.saturating_add(step).clamp(0, 40)),
            Kind::Own(file, _) => {
                let on = !is_on(&self.here, file);
                for folder in [&self.here].into_iter().chain(&self.other) {
                    turn(folder, file, on).map_err(|e| format!("The setting was not saved: {}: {e}", folder.display()))?;
                }
                return Ok(true);
            }
            Kind::Size if self.get(MODE) == BORDERLESS => (),
            Kind::Size => {
                let choices = self.choices();
                if !choices.is_empty() {
                    self.resize(choices[next(choices.iter().position(|s| *s == self.size()), choices.len())]);
                }
            }
        }
        if of.at == MODE && self.get(MODE) != BORDERLESS {
            let choices = self.choices();
            if let Some(largest) = choices.last().filter(|_| !choices.contains(&self.size())) {
                self.resize(*largest);
            }
        }
        if self.data == before {
            return Ok(false);
        }
        // A screen mode only makes sense with a size that fits it.
        let moved = |at: &usize| self.data[*at..at + 2] != before[*at..at + 2] || of.at == MODE && [SIZE, SIZE + 2].contains(at);
        let changes: Vec<_> = (MODE..before.len()).step_by(2).filter(moved).map(|at| (at, self.get(at))).collect();
        self.save(before)?;
        if let Some(other) = &self.other {
            collections::leave_changes(other, &changes).map_err(|e| format!("The setting was only saved for this collection: {}: {e}", other.display()))?;
        }
        Ok(true)
    }

    fn size(&self) -> (i16, i16) {
        (self.get(SIZE), self.get(SIZE + 2))
    }

    fn resize(&mut self, size: (i16, i16)) {
        self.set(SIZE, size.0);
        self.set(SIZE + 2, size.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_saves_only_that_setting() {
        let path = std::env::temp_dir().join(format!("keyhole-settings-{}.dat", std::process::id()));
        let mut file = vec![0xee; 508];
        file[..12].copy_from_slice(b"SET-\x08\0\0\0\xfc\x01\0\0");
        for (at, value) in [(MODE, BORDERLESS), (SIZE, 3440), (SIZE + 2, 1440), (0x1e, 3), (0x20, 50), (FILTER, 0), (STRENGTH, 1), (MASTER, 5), (EFFECTS, 10), (0x38, 20)] {
            file[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        std::fs::write(&path, &file).unwrap();
        let sizes = vec![(1920, 1080), (1280, 720), (1920, 1080), (640, 480)];
        let home = path.with_extension("home");
        std::fs::create_dir_all(&home).unwrap();
        let open = || Config::open(path.clone(), home.clone(), sizes.clone(), (3440, 1440));
        let by = |name: &str| SETTINGS.iter().find(|s| s.name == name).unwrap();
        let mut c = open().unwrap();
        assert_eq!(c.volume(), 0.5);

        // Lists wrap around, numbers stop, and some do nothing until another setting is on.
        assert_eq!(c.change(by("Frame rate"), true), Ok(true));
        assert_eq!(c.value(by("Frame rate")), "30");
        for (name, shows) in [("Brightness", "50"), ("Resolution", "Same as the screen"), ("Filter strength", "Off")] {
            assert_eq!(c.change(by(name), true), Ok(false));
            assert_eq!(c.value(by(name)), shows);
        }
        c.change(by("Mouse sensitivity"), false).unwrap();
        assert_eq!(c.value(by("Mouse sensitivity")), "2.9");
        file[0x1e] = 0;
        file[0x38] = 19;
        assert_eq!(std::fs::read(&path).unwrap(), file);

        c.change(by("Screen mode"), false).unwrap();
        c.change(by("Resolution"), false).unwrap();
        c.change(by("Resolution"), true).unwrap();
        assert_eq!(c.value(by("Resolution")), "3440 x 1440", "the screen's own size");
        c.change(by("Screen mode"), false).unwrap();
        assert_eq!(c.value(by("Resolution")), "1920 x 1080", "a window that fits");
        c.change(by("Resolution"), true).unwrap();
        assert_eq!(open().unwrap().value(by("Resolution")), "1280 x 720");

        // The other collection takes over only what was changed here, and nothing that isn't a setting.
        let here = path.with_extension("menu");
        std::fs::create_dir_all(&here).unwrap();
        c.other = Some(here.clone());
        c.change(by("Music"), true).unwrap();
        c.change(by("Screen mode"), true).unwrap();
        // These aren't in the file, so they're turned on in the other collection right away.
        let saved = std::fs::read(&path).unwrap();
        for (name, file) in [("Ultrawide", ULTRAWIDE), ("Skip intros", SKIP_INTROS), ("60 FPS cutscenes", CUTSCENES)] {
            assert_eq!(c.value(by(name)), "Off");
            assert_eq!(c.change(by(name), true), Ok(true));
            assert!(c.value(by(name)).starts_with("On") && is_on(&home, file) && is_on(&here, file));
            c.change(by(name), false).unwrap();
            assert!(!is_on(&home, file) && !is_on(&here, file) && std::fs::read(&path).unwrap() == saved);
        }
        std::fs::remove_dir_all(&home).unwrap();
        let passed = collections::read_changes(&here);
        assert!(passed.contains_key(&MODE) && passed.contains_key(&0x2a) && passed.len() < 5, "{passed:?}");
        let theirs = path.with_extension("theirs");
        std::fs::write(&theirs, &file).unwrap();
        collections::leave_changes(&here, &[(0, 7), (0x100, 7), (9999, 7)]).unwrap();
        let mut o = Config::open(theirs.clone(), here.clone(), sizes.clone(), (3440, 1440)).unwrap();
        o.update(&here).unwrap();
        for name in ["Music", "Screen mode", "Resolution"] {
            assert_eq!(o.value(by(name)), c.value(by(name)));
        }
        assert_eq!(o.value(by("Mouse sensitivity")), "2.9");
        assert_eq!(std::fs::read(&theirs).unwrap()[0x100], 0xee);
        assert!(collections::read_changes(&here).is_empty());
        std::fs::remove_dir_all(&here).unwrap();
        std::fs::remove_file(&theirs).unwrap();

        // Another version could have its settings somewhere else.
        file[4] = 9;
        std::fs::write(&path, &file).unwrap();
        assert!(open().is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(open().is_none());
    }
}
