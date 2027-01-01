//! The mods of each game, as the menu shows them. What it does to them is the manager's own code.
use crate::collections::ITEMS;
use crate::music::Source;
use dinput8::games::{GAMES, Game};
use dinput8::overlay::list_dir;
use keyhole_manager::mods::{self, Mod, Res, release};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

/// How many mods fit on the screen.
pub const ROWS: usize = 15;

pub struct Mods {
    /// Where both collections are, if they're there.
    folders: [Option<PathBuf>; 2],
    pub game: &'static Game,
    /// The one that wins is first, like in the manager.
    pub list: Vec<Mod>,
    /// The first one that's on the screen.
    pub top: usize,
    /// How the last action went.
    message: String,
    /// What keeps the mods from working, if anything.
    problem: String,
    /// A download that is running.
    job: Option<Receiver<Res<String>>>,
}

impl Mods {
    /// Starts with the mods of an item in the menu, if it's a game that can have them.
    pub fn new(folders: [Option<PathBuf>; 2], item: usize) -> Self {
        // The archive with a game's music has the name that mods use for the game.
        let id = match ITEMS.get(item).and_then(|i| i.music.as_ref()) {
            Some(Source::Archive(_, id, _)) => *id,
            _ => "",
        };
        let there = |g: &&Game| folders[release(g)].is_some();
        let game = GAMES.iter().filter(there).find(|g| g.id == id).or(GAMES.iter().find(there)).unwrap_or(&GAMES[0]);
        Self { folders, game, list: vec![], top: 0, message: String::new(), problem: String::new(), job: None }
    }

    /// Only games in a folder that's there can be shown.
    fn root(&self) -> PathBuf {
        self.folders[release(self.game)].clone().unwrap_or_default()
    }

    fn folder(&self) -> PathBuf {
        list_dir(&self.root().join("mods"), self.game.id)
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Reads what is really on disk.
    pub fn reload(&mut self) {
        self.list.clear();
        match mods::list(&self.folder(), self.game) {
            Ok(list) => self.list = list.into_iter().rev().collect(),
            Err(e) => self.message = e,
        }
        self.top = self.top.min(self.list.len().saturating_sub(ROWS));
        self.problem = match mods::problem(&self.root(), None, None) {
            Ok(None) => String::new(),
            Ok(Some(p)) => format!("{p}. Open Keyhole's mod manager and select \"Set up\"."),
            Err(e) => e,
        };
    }

    pub fn open(&mut self) {
        self.message.clear();
        self.reload();
    }

    /// The text below the list.
    pub fn text(&self) -> &str {
        let none = if self.list.is_empty() { "No mods for this game yet. Copy a mod's GitHub link, and then select \"Install\"." } else { "" };
        [&self.message, &self.problem, none].into_iter().find(|t| !t.is_empty()).unwrap_or_default()
    }

    /// Another line was selected, so this is no longer about what's selected.
    pub fn forget_message(&mut self) {
        if !self.busy() {
            self.message.clear();
        }
    }

    /// Scrolls to a mod. Says whether that moved the others.
    pub fn show(&mut self, i: usize) -> bool {
        let top = self.top.clamp((i + 1).saturating_sub(ROWS), i);
        std::mem::replace(&mut self.top, top) != top
    }

    pub fn change_game(&mut self, forward: bool) {
        if self.busy() {
            return;
        }
        let there: Vec<_> = GAMES.iter().filter(|g| self.folders[release(g)].is_some()).collect();
        let Some(at) = there.iter().position(|g| g.id == self.game.id) else { return };
        self.game = there[(at + if forward { 1 } else { there.len() - 1 }) % there.len()];
        self.top = 0;
        self.open();
    }

    pub fn toggle(&mut self, i: usize) {
        let Some(m) = self.list.get(i).filter(|_| !self.busy()) else { return };
        let done = mods::set_enabled(m, !m.on);
        self.reload();
        self.message = done.err().unwrap_or_default();
    }

    /// Moves a mod one place, and returns where it is now. Higher up wins.
    pub fn shift(&mut self, i: usize, down: bool) -> Option<usize> {
        let to = if down { i + 1 } else { i.checked_sub(1)? };
        if self.busy() || i.max(to) >= self.list.len() {
            return None;
        }
        self.list.swap(i, to);
        if let Err(e) = mods::save_order(&self.folder(), self.list.iter().rev().map(|m| &m.name[..])) {
            self.list.swap(i, to);
            self.message = e;
            return None;
        }
        Some(to)
    }

    fn start(&mut self, message: String, work: impl FnOnce() -> Res<String> + Send + 'static) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || tx.send(work()));
        (self.message, self.job) = (message, Some(rx));
    }

    pub fn update(&mut self) {
        let folder = self.folder();
        // A game without mods has no folder for them yet.
        if !self.list.is_empty() {
            self.start("Looking for updates...".into(), move || mods::update_all(&folder));
        }
    }

    /// There's nowhere to type in this menu, so the mod comes from the clipboard.
    pub fn install(&mut self, copied: &str) {
        let Some((author, name)) = mods::repo(copied) else {
            if !self.busy() {
                self.message = "Copy the link of a mod on GitHub first, and then select this again.".into();
            }
            return;
        };
        let (folder, game, repo) = (self.folder(), self.game, format!("{author}/{name}"));
        self.start(format!("Installing {repo}..."), move || mods::install(&folder, game, &repo));
    }

    /// Whether a download just ended.
    pub fn finished(&mut self) -> bool {
        let result = match self.job.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return false,
            Some(Err(TryRecvError::Disconnected)) => Err("The download stopped unexpectedly".into()),
            Some(Ok(result)) => result,
        };
        self.job = None;
        self.reload();
        self.message = result.unwrap_or_else(|e| e);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn mods_are_switched_and_moved_on_disk() {
        let root = std::env::temp_dir().join(format!("keyhole-modlist-{}", std::process::id()));
        for i in 10..30 {
            fs::create_dir_all(root.join(format!("mods/m{i}/kh2"))).unwrap();
        }
        fs::create_dir_all(root.join("mods/bbs/other/bbs")).unwrap();
        fs::write(root.join("dinput8.dll"), "keyhole.log Dream Drop Distance").unwrap();
        let open = |item| {
            let mut m = Mods::new([Some(root.clone()), None], item);
            m.open();
            m
        };
        assert_eq!(open(4).game.id, "bbs");
        // Melon Mix, a game that isn't there, and something that isn't a game.
        for item in [2, 6, 9, 99] {
            assert_eq!(open(item).game.id, "kh1");
        }

        let mut m = open(3);
        let names = |m: &Mods| m.list.iter().take(3).map(|m| (m.name.clone(), m.on)).collect::<Vec<_>>();
        let named = |names: [(&str, bool); 3]| names.map(|(n, on)| (n.to_string(), on)).to_vec();
        assert_eq!(names(&m), named([("m29", true), ("m28", true), ("m27", true)]));
        assert_eq!((m.shift(0, false), m.shift(19, true)), (None, None), "already at the end");
        assert_eq!((m.shift(0, true), m.shift(2, false)), (Some(1), Some(1)));
        m.toggle(1);
        for m in [&m, &open(3)] {
            assert_eq!(names(m), named([("m28", true), ("m27", false), ("m29", true)]));
        }
        m.toggle(1);
        assert!(m.list[1].on && m.text().is_empty(), "{}", m.text());
        m.toggle(99);

        assert!(!m.show(ROWS - 1) && m.show(ROWS) && m.top == 1);
        assert!(m.show(19) && m.top == 20 - ROWS && !m.show(19) && m.show(0) && m.top == 0);

        m.install("not a link");
        assert!(!m.busy() && m.text().contains("Copy the link"));
        m.forget_message();
        assert!(m.text().is_empty());

        // Nothing can change while a download is running.
        let (go, wait) = channel::<()>();
        m.start("Working".into(), move || wait.recv().map(|()| "Done".into()).map_err(|e| e.to_string()));
        m.toggle(0);
        m.change_game(true);
        m.forget_message();
        assert!(m.shift(0, true).is_none() && !m.finished() && m.text() == "Working");
        assert!(m.list[0].on && m.game.id == "kh2");
        go.send(()).unwrap();
        while !m.finished() {
            thread::yield_now();
        }
        assert!(m.text() == "Done" && !m.busy());

        // The games of the other collection are left out, and it goes around.
        m.change_game(true);
        assert!(m.game.id == "bbs" && m.list.len() == 1);
        m.change_game(true);
        assert!(m.game.id == "kh1" && m.text().contains("No mods"));
        m.change_game(false);
        assert_eq!(m.game.id, "bbs");
        fs::remove_file(root.join("dinput8.dll")).unwrap();
        m.open();
        assert!(m.text().contains("Set up"));
        fs::remove_dir_all(&root).unwrap();
    }
}
