//! The games that share the engine and archive format Keyhole knows.

pub struct Game {
    /// What archives, mods and OpenKH call it. OpenKH spells one of them `Recom`.
    pub id: &'static str,
    pub title: &'static str,
    pub exe: &'static str,
}

const fn game(id: &'static str, title: &'static str, exe: &'static str) -> Game {
    Game { id, title, exe }
}

pub static GAMES: [Game; 5] = [
    game("kh1", "Kingdom Hearts", "KINGDOM HEARTS FINAL MIX.exe"),
    game("recom", "Re:Chain of Memories", "KINGDOM HEARTS Re_Chain of Memories.exe"),
    game("kh2", "Kingdom Hearts II", "KINGDOM HEARTS II FINAL MIX.exe"),
    game("bbs", "Birth by Sleep", "KINGDOM HEARTS Birth by Sleep FINAL MIX.exe"),
    game("kh3d", "Dream Drop Distance", "KINGDOM HEARTS Dream Drop Distance.exe"),
];
