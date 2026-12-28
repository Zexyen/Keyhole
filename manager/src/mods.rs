//! Everything the manager does to the game folder.
use dinput8::overlay::{ORDER, all_mods, enabled, mod_name};
use dinput8::{plugins, recipe};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

type Res<T> = Result<T, String>;

pub struct Mod {
    pub dir: PathBuf,
    pub name: String,
    pub on: bool,
    pub title: String,
    pub author: Option<String>,
    /// Its description, or why it does nothing.
    pub about: String,
}

fn at<T>(path: &Path, r: io::Result<T>) -> Res<T> {
    r.map_err(|e| format!("{}: {e}", path.display()))
}

/// A crash halfway leaves the old file in place.
fn replace(path: &Path, data: &[u8]) -> Res<()> {
    let new = path.with_extension("new");
    at(&new, fs::write(&new, data))?;
    at(path, fs::rename(&new, path))
}

fn read(path: &Path) -> Res<Option<Vec<u8>>> {
    match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        r => at(path, r).map(Some),
    }
}

pub fn is_game(dir: &Path) -> bool {
    dir.join("Image/dt").is_dir()
}

/// Looks through the Steam libraries, so nobody has to browse for the folder with a controller.
pub fn find_game() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    let steam = [
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        "C:/Program Files (x86)/Steam".into(),
    ];
    let lists = steam.iter().filter_map(|s| fs::read_to_string(s.join("steamapps/libraryfolders.vdf")).ok());
    lists.flat_map(|l| libraries(&l)).map(|l| l.join("steamapps/common/KINGDOM HEARTS -HD 1.5+2.5 ReMIX-")).find(|g| is_game(g))
}

/// Lines look like `"path"  "D:\\Games"`.
fn libraries(vdf: &str) -> Vec<PathBuf> {
    let path = |l: &str| Some(l.trim().strip_prefix("\"path\"")?.trim().trim_matches('"').replace("\\\\", "\\").into());
    vdf.lines().filter_map(path).collect()
}

fn is_mod(dir: &Path) -> bool {
    dir.join("mod.yml").is_file() || ["kh2", "kh1", "bbs", "recom"].iter().any(|g| dir.join(g).is_dir())
}

/// In the order they apply, so the last one wins.
pub fn list(mods: &Path) -> Res<Vec<Mod>> {
    if !mods.exists() {
        return Ok(vec![]);
    }
    let describe = |dir: PathBuf| {
        let name = mod_name(&dir);
        let recipe = dir.join("mod.yml");
        let (title, author, about) = match recipe::about(&recipe) {
            _ if !is_mod(&dir) => (None, None, "Does nothing: it has no mod.yml and no game folder".into()),
            _ if !recipe.is_file() => (None, None, String::new()),
            Ok([title, author, text]) => (title, author, text.unwrap_or_default()),
            Err(e) => (None, None, format!("Can't be read: {e}")),
        };
        Mod { on: enabled(&dir), title: title.unwrap_or_else(|| name.clone()), author, about, name, dir }
    };
    Ok(at(mods, all_mods(mods))?.into_iter().map(describe).collect())
}

pub fn save_order<'a>(mods: &Path, names: impl Iterator<Item = &'a str>) -> Res<()> {
    replace(&mods.join(ORDER), names.map(|n| format!("{n}\n")).collect::<String>().as_bytes())
}

pub fn set_enabled(m: &Mod, on: bool) -> Res<()> {
    let to = m.dir.with_file_name(if on { m.name.clone() } else { format!("_{}", m.name) });
    // Renaming over a link would silently replace it.
    if to.symlink_metadata().is_ok() {
        return Err(format!("{} already exists", to.display()));
    }
    at(&m.dir, fs::rename(&m.dir, to))
}

/// A linked mod only loses its link.
pub fn remove(m: &Mod) -> Res<()> {
    at(&m.dir, fs::remove_dir_all(&m.dir))
}

/// Author and repository from `author/repo` or a GitHub link.
fn repo(input: &str) -> Option<(&str, &str)> {
    let s = input.trim().trim_end_matches('/');
    let s = s.strip_prefix("https://github.com/").unwrap_or(s);
    let (author, name) = s.strip_suffix(".git").unwrap_or(s).split_once('/')?;
    let ok = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (ok(author) && ok(name)).then_some((author, name))
}

fn git(dir: &Path, args: &[&str]) -> Res<String> {
    let mut c = Command::new("git");
    // Git asks for a login when a repository does not exist, and nobody would see the question.
    c.arg("-C").arg(dir).args(args).env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "").env("GCM_INTERACTIVE", "never").env("LC_ALL", "C");
    Ok(String::from_utf8_lossy(&run(c, "Git is not installed, get it from https://git-scm.com")?).into_owned())
}

fn run(mut c: Command, missing: &str) -> Res<Vec<u8>> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    let out = c.output().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => missing.into(),
        _ => format!("{}: {e}", c.get_program().display()),
    })?;
    if out.status.success() { Ok(out.stdout) } else { Err(String::from_utf8_lossy(&out.stderr).trim().into()) }
}

pub fn install(mods: &Path, input: &str) -> Res<String> {
    let (author, name) = repo(input).ok_or("Type a mod as author/repository, or paste its GitHub link")?;
    install_from(mods, &format!("https://github.com/{author}/{name}"), &format!("{author}-{name}"))
}

fn install_from(mods: &Path, url: &str, name: &str) -> Res<String> {
    at(mods, fs::create_dir_all(mods))?;
    let mut names: Vec<String> = at(mods, all_mods(mods))?.iter().map(|d| mod_name(d)).collect();
    if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return Err(format!("{name} is already installed"));
    }
    // The game ignores names starting with a dot, so it never sees half a download.
    let tmp = mods.join(".installing");
    if tmp.exists() {
        at(&tmp, fs::remove_dir_all(&tmp))?;
    }
    git(mods, &["clone", "--depth=1", "--recurse-submodules", "--shallow-submodules", "--", url, ".installing"])?;
    if !is_mod(&tmp) {
        at(&tmp, fs::remove_dir_all(&tmp))?;
        return Err(format!("{url} is not a mod: it has no mod.yml and no game folder"));
    }
    at(&tmp, fs::rename(&tmp, mods.join(name)))?;
    names.push(name.into());
    save_order(mods, names.iter().map(String::as_str))?;
    Ok(format!("Installed {name}"))
}

/// Pulls every mod that came from git. Mods with local edits that clash are left alone and reported.
pub fn update_all(mods: &Path) -> Res<String> {
    let (mut updated, mut failed) = (vec![], vec![]);
    for dir in at(mods, all_mods(mods))?.iter().filter(|d| d.join(".git").exists()) {
        match git(dir, &["pull", "--ff-only", "--recurse-submodules"]) {
            Ok(out) if out.contains("Already up to date") => (),
            Ok(_) => updated.push(mod_name(dir)),
            Err(e) => failed.push(format!("{}: {e}", mod_name(dir))),
        }
    }
    let done = if updated.is_empty() { "No updates".into() } else { format!("Updated {}", updated.join(", ")) };
    if failed.is_empty() { Ok(done) } else { Err(format!("{done}. Failed:\n{}", failed.join("\n"))) }
}

fn has(data: &[u8], text: &str) -> bool {
    data.windows(text.len()).any(|w| w == text.as_bytes())
}

fn active_panacea(game: &Path) -> Res<bool> {
    Ok(read(&game.join("version.dll"))?.is_some_and(|d| has(&d, "Panacea")))
}

/// Whether the game folder's own Keyhole has to be replaced. Fails if the DLL there is something else.
fn dll_outdated(game: &Path, ours: Option<&[u8]>) -> Res<bool> {
    match read(&game.join("dinput8.dll"))? {
        None => Ok(true),
        Some(d) if !has(&d, "keyhole.log") => {
            Err("dinput8.dll in the game folder belongs to another mod, move it away to use Keyhole".into())
        }
        Some(d) => Ok(ours.map_or(!has(&d, ORDER), |o| o != d)),
    }
}

// Downloaded instead of shipped, because its license is the GPL. Update both together.
const LUA_URL: &str = "https://github.com/Sirius902/LuaBackend/releases/download/v1.9.1-hook/DBGHELP.zip";
const LUA_SHA256: &str = "61889ff6f7af080d9f65db8c5ded8e3521311999aaa23e2b62d9cf172d818fd0";

fn needs_lua(game: &Path) -> Res<bool> {
    let missing = ["LuaBackend.dll", "LuaBackend.toml"].iter().any(|f| !game.join(f).is_file());
    let mods = game.join("mods");
    Ok(missing && mods.is_dir() && at(&mods, plugins::has_scripts(&mods))?)
}

/// One file of the release, whose zip has no surprises because its hash is known.
fn unzip(zip: &[u8], name: &str) -> Res<Vec<u8>> {
    let mut at = 0;
    while let Some(h) = zip.get(at..at + 30).filter(|h| h.starts_with(b"PK\x03\x04")) {
        let int = |o: usize, n: usize| h[o..o + n].iter().rev().fold(0, |v, b| v << 8 | *b as usize);
        let (names, size) = (at + 30, int(18, 4));
        let data = names + int(26, 2) + int(28, 2);
        if zip[names..].starts_with(name.as_bytes()) {
            let mut out = Vec::new();
            let read = flate2::read::DeflateDecoder::new(&zip[data..data + size]).read_to_end(&mut out);
            return read.map(|_| out).map_err(|e| format!("{name}: {e}"));
        }
        at = data + size;
    }
    Err(format!("{name} is not in the download"))
}

fn install_lua(game: &Path) -> Res<()> {
    let (dll, toml) = (game.join("LuaBackend.dll"), game.join("LuaBackend.toml"));
    // LuaBackend's own instructions put it here. Two copies would run every script twice.
    let own = game.join("DBGHELP.dll");
    if !dll.exists() && read(&own)?.is_some_and(|d| has(&d, "LuaBackend.toml")) {
        at(&own, fs::rename(&own, &dll))?;
    }
    if dll.exists() && toml.exists() {
        return Ok(());
    }
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--proto", "=https", "--connect-timeout", "20", "--max-time", "300", LUA_URL]);
    let zip = run(c, "curl is not installed, it is needed to download LuaBackend").map_err(|e| format!("LuaBackend was not downloaded: {e}"))?;
    if format!("{:x}", Sha256::digest(&zip)) != LUA_SHA256 {
        return Err("LuaBackend was not installed: the download is not the expected file".into());
    }
    if !toml.exists() {
        let mut config = String::from_utf8_lossy(&unzip(&zip, "LuaBackend.toml")?).into_owned();
        // The file is made for Epic. Steam's version of the game keeps its documents somewhere else.
        if game.join("steam_api64.dll").exists() {
            config = config.replace("game_docs = \"KINGDOM", "game_docs = \"My Games/KINGDOM");
        }
        replace(&toml, config.as_bytes())?;
    }
    if !dll.exists() {
        replace(&dll, &unzip(&zip, "DBGHELP.dll")?)?;
    }
    Ok(())
}

/// Set up, but the game has never started with Keyhole, which writes the log. On Linux that takes a launch option.
pub fn never_ran(game: &Path) -> bool {
    game.join("dinput8.dll").exists() && !game.join("keyhole.log").exists()
}

/// What stops mods from loading, if anything.
pub fn problem(game: &Path, ours: Option<&[u8]>) -> Res<Option<&'static str>> {
    Ok(if dll_outdated(game, ours)? {
        Some("Keyhole is missing from the game folder or out of date")
    } else if active_panacea(game)? {
        Some("Panacea (version.dll) is active and would replace the same files")
    } else if needs_lua(game)? {
        Some("Some of your mods have Lua scripts, which need LuaBackend. Set up downloads it from GitHub")
    } else {
        None
    })
}

pub fn set_up(game: &Path, ours: Option<&[u8]>) -> Res<()> {
    let outdated = dll_outdated(game, ours)?;
    if outdated && ours.is_none() {
        return Err("dinput8.dll is not next to the manager, so there is nothing to install".into());
    }
    if active_panacea(game)? {
        let (from, to) = (game.join("version.dll"), game.join("version.dll.off"));
        if to.exists() {
            return Err(format!("{} already exists, delete one of the two", to.display()));
        }
        at(&from, fs::rename(&from, to))?;
    }
    if outdated {
        replace(&game.join("dinput8.dll"), ours.unwrap())?;
    }
    at(game, fs::create_dir_all(game.join("mods")))?;
    // Last, so being offline does not keep the other mods from working.
    if needs_lua(game)? { install_lua(game) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("keyhole-{name}-{}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn put(&self, rel: &str, data: &str) {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, data).unwrap();
        }
        fn names(&self) -> Vec<(String, bool)> {
            list(&self.0).unwrap().into_iter().map(|m| (m.name, m.on)).collect()
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn named(names: &[(&str, bool)]) -> Vec<(String, bool)> {
        names.iter().map(|(n, on)| (n.to_string(), *on)).collect()
    }

    #[test]
    fn order_and_switches_are_what_the_game_loads() {
        let t = Tmp::new("order");
        t.put("a/mod.yml", "title: First\noriginalAuthor: Me\ndescription: Hi");
        t.put("B/kh2/x", "");
        t.put("_c/kh2/x", "");
        t.put(".installing/kh2/x", "");
        assert_eq!(t.names(), named(&[("a", true), ("B", true), ("c", false)]));
        save_order(&t.0, ["c", "B"].into_iter()).unwrap();
        assert_eq!(t.names(), named(&[("c", false), ("B", true), ("a", true)]));
        let l = list(&t.0).unwrap();
        assert_eq!((&l[2].title[..], l[2].author.as_deref(), &l[2].about[..]), ("First", Some("Me"), "Hi"));
        set_enabled(&l[0], true).unwrap();
        set_enabled(&l[1], false).unwrap();
        assert_eq!(t.names(), named(&[("c", true), ("B", false), ("a", true)]));
        let loaded = dinput8::overlay::mod_dirs(&t.0).unwrap();
        assert_eq!(loaded, [t.0.join("c"), t.0.join("a")]);
        t.put("_a/kh2/x", "");
        assert!(set_enabled(&l[2], false).is_err(), "must not replace another folder");
    }

    #[cfg(unix)]
    #[test]
    fn removing_a_linked_mod_keeps_its_files() {
        let (t, real) = (Tmp::new("links"), Tmp::new("target"));
        real.put("mod.yml", "title: Linked");
        std::os::unix::fs::symlink(&real.0, t.0.join("x")).unwrap();
        remove(&list(&t.0).unwrap()[0]).unwrap();
        assert!(t.names().is_empty() && real.0.join("mod.yml").is_file());
    }

    #[test]
    fn steam_libraries() {
        let vdf = "\"0\"\n{\n\t\"path\"\t\t\"/mnt/My Games\"\n\t\"label\"\t\"\"\n\t\"path\"\t\t\"D:\\\\Steam\"\n}";
        assert_eq!(libraries(vdf), [PathBuf::from("/mnt/My Games"), PathBuf::from("D:\\Steam")]);
    }

    #[test]
    fn repository_names() {
        for s in ["me/a.mod", " https://github.com/me/a.mod/ ", "https://github.com/me/a.mod.git"] {
            assert_eq!(repo(s), Some(("me", "a.mod")));
        }
        for s in ["", "me", "me/", "me/..", "-u/x", "me/a/b", "https://example.com/me/a", "me/a b"] {
            assert_eq!(repo(s), None, "{s}");
        }
    }

    #[test]
    fn installs_and_updates_from_git() {
        let (t, src) = (Tmp::new("install"), Tmp::new("source"));
        let commit = || {
            let run = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&src.0).args(args).status().unwrap().success());
            run(&["init", "-q"]);
            run(&["add", "."]);
            run(&["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-qm", "x"]);
        };
        let url = format!("file://{}", src.0.display());
        src.put("notes.txt", "");
        commit();
        assert!(install_from(&t.0, &url, "a-mod").is_err());
        assert!(t.names().is_empty() && !t.0.join(".installing").exists());
        src.put("mod.yml", "title: One");
        commit();
        t.put("z/kh2/x", "");
        install_from(&t.0, &url, "a-mod").unwrap();
        assert_eq!(t.names(), named(&[("z", true), ("a-mod", true)]), "a new mod wins");
        assert!(install_from(&t.0, &url, "A-Mod").is_err());
        assert_eq!(update_all(&t.0).unwrap(), "No updates");
        src.put("mod.yml", "title: Two");
        commit();
        assert_eq!(update_all(&t.0).unwrap(), "Updated a-mod");
        assert_eq!(list(&t.0).unwrap()[1].title, "Two");
    }

    #[test]
    fn set_up_replaces_only_our_dll_and_parks_panacea() {
        let t = Tmp::new("setup");
        let ours = Some(&b"keyhole.log order.txt v2"[..]);
        assert!(problem(&t.0, ours).unwrap().is_some());
        assert!(set_up(&t.0, None).is_err());
        t.put("dinput8.dll", "someone else's");
        assert!(problem(&t.0, ours).is_err() && set_up(&t.0, ours).is_err());
        t.put("dinput8.dll", "keyhole.log v1");
        t.put("version.dll", "a Panacea build");
        assert!(problem(&t.0, None).unwrap().is_some());
        set_up(&t.0, ours).unwrap();
        assert_eq!(problem(&t.0, ours), Ok(None));
        assert_eq!(problem(&t.0, None), Ok(None));
        assert!(t.0.join("version.dll.off").is_file() && !t.0.join("version.dll").exists());
        assert!(never_ran(&t.0));

        // LuaBackend is only asked for by mods with scripts, and one that is already there is used.
        t.put("mods/a/kh2/scripts/a.lua", "");
        assert!(problem(&t.0, ours).unwrap().unwrap().contains("LuaBackend"));
        t.put("LuaBackend.toml", "mine");
        t.put("DBGHELP.dll", "reads LuaBackend.toml");
        set_up(&t.0, ours).unwrap();
        assert_eq!(problem(&t.0, ours), Ok(None));
        assert!(t.0.join("LuaBackend.dll").is_file() && !t.0.join("DBGHELP.dll").exists());
        assert_eq!(fs::read(t.0.join("LuaBackend.toml")).unwrap(), b"mine");
    }

    /// Needs the internet.
    #[test]
    #[ignore]
    fn downloads_lua_backend() {
        let t = Tmp::new("lua");
        t.put("steam_api64.dll", "");
        install_lua(&t.0).unwrap();
        let toml = fs::read_to_string(t.0.join("LuaBackend.toml")).unwrap();
        assert_eq!(toml.lines().filter(|l| l.starts_with("game_docs = \"My Games/KINGDOM")).count(), 5);
        assert!(plugins::add_scripts(&toml, "kh2", Path::new("Z:/x")).is_some());
        assert_eq!(fs::read(t.0.join("LuaBackend.dll")).unwrap().len(), 935424);
    }
}
