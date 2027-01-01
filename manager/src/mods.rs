//! Everything the manager does to the game folder.
use dinput8::games::{GAMES, Game};
use dinput8::overlay::{ORDER, all_mods, enabled, game_dir, list_dir, mod_name, walk};
use dinput8::{plugins, recipe};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::{fs, io, iter};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

pub type Res<T> = Result<T, String>;

pub struct Mod {
    pub dir: PathBuf,
    pub name: String,
    pub on: bool,
    pub title: String,
    pub author: Option<String>,
    /// Its description, or why it does nothing.
    pub about: String,
}

pub fn at<T>(path: &Path, r: io::Result<T>) -> Res<T> {
    r.map_err(|e| format!("{}: {e}", path.display()))
}

/// A crash halfway leaves the old file in place.
pub fn replace(path: &Path, data: &[u8]) -> Res<()> {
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

/// What Steam sells, a folder with one or more of the games in it.
pub struct Release {
    pub app: &'static str,
    folder: &'static str,
    /// What the manager remembers its folder under.
    pub key: &'static str,
}

pub static RELEASES: [Release; 2] = [
    Release { app: "2552430", folder: "KINGDOM HEARTS -HD 1.5+2.5 ReMIX-", key: "game" },
    Release { app: "2552440", folder: "KINGDOM HEARTS HD 2.8 Final Chapter Prologue", key: "game28" },
];

/// Which of `RELEASES` a game is in.
pub fn release(game: &Game) -> usize {
    usize::from(game.id == "kh3d")
}

pub fn is_game(dir: &Path, game: &Game) -> bool {
    dir.join("Image/dt").is_dir() && dir.join(game.exe).is_file()
}

#[cfg(not(windows))]
fn steam_folders() -> [PathBuf; 2] {
    let home = std::env::home_dir().unwrap_or_default();
    [".local/share/Steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"].map(|s| home.join(s))
}

/// Steam can be on any drive, but it writes down where it is each time it runs.
#[cfg(windows)]
fn steam_folders() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows_sys::w;
    let mut path = [0u16; 1024];
    let mut size = size_of_val(&path) as u32;
    let (key, name) = (w!("Software\\Valve\\Steam"), w!("SteamPath"));
    let kind = std::ptr::null_mut();
    let error = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, kind, path.as_mut_ptr().cast(), &mut size) };
    // The size is in bytes, with the zero at the end.
    (error == 0).then(|| std::ffi::OsString::from_wide(&path[..(size as usize / 2).saturating_sub(1)]).into())
}

/// Every Steam on this computer, with its libraries.
pub fn steam() -> impl Iterator<Item = (PathBuf, Vec<PathBuf>)> {
    steam_folders().into_iter().filter_map(|s| {
        let list = fs::read_to_string(s.join("steamapps/libraryfolders.vdf")).ok()?;
        Some((s, values(&list, "path").map(PathBuf::from).collect()))
    })
}

/// Looks through the Steam libraries, so nobody has to browse for the folder with a controller.
pub fn find_game(game: &Game) -> Option<PathBuf> {
    let libraries = steam().flat_map(|(_, l)| l);
    // Joined one by one, so Windows shows it with the same slashes all the way.
    libraries.map(|l| l.join("steamapps").join("common").join(RELEASES[release(game)].folder)).find(|d| is_game(d, game))
}

/// Lines in Steam's files look like `"path"  "D:\\Games"`.
pub fn values(vdf: &str, key: &str) -> impl Iterator<Item = String> {
    let value = move |l: &str| Some(l.trim().strip_prefix(&format!("\"{key}\""))?.trim().trim_matches('"').replace("\\\\", "\\"));
    vdf.lines().filter_map(value)
}

/// A mod's title, author and description, and the games it says it's for.
fn read_about(dir: &Path) -> Res<([Option<String>; 3], Vec<&'static Game>)> {
    let recipe = dir.join("mod.yml");
    if recipe.is_file() {
        return recipe::about(&recipe).map_err(|e| format!("Can't be read: {e}"));
    }
    let games: Vec<_> = GAMES.iter().filter(|g| game_dir(dir, g.id).is_some()).collect();
    if games.is_empty() { Err("Does nothing: it has no mod.yml and no game folder".into()) } else { Ok((Default::default(), games)) }
}

/// The same for a mod in this game's list, or why it does nothing there.
fn about(dir: &Path, game: &Game) -> Res<[Option<String>; 3]> {
    let (about, games) = read_about(dir)?;
    if games.is_empty() || games.iter().any(|g| g.id == game.id) {
        return Ok(about);
    }
    let titles: Vec<_> = games.iter().map(|g| g.title).collect();
    Err(format!("Does nothing for {}: it's a mod for {}", game.title, titles.join(" and ")))
}

/// In the order they apply, so the last one wins.
pub fn list(mods: &Path, game: &Game) -> Res<Vec<Mod>> {
    if !mods.exists() {
        return Ok(vec![]);
    }
    let describe = |dir: PathBuf| {
        let name = mod_name(&dir);
        let (title, author, about) = match about(&dir, game) {
            Ok([title, author, text]) => (title, author, text.unwrap_or_default()),
            Err(e) => (None, None, e),
        };
        Mod { on: enabled(&dir), title: title.unwrap_or_else(|| name.clone()), author, about, name, dir }
    };
    Ok(at(mods, all_mods(mods))?.into_iter().map(describe).collect())
}

pub fn save_order<'a>(mods: &Path, names: impl Iterator<Item = &'a str>) -> Res<()> {
    replace(&mods.join(ORDER), names.map(|n| format!("{n}\n")).collect::<String>().as_bytes())
}

/// Wine renames and deletes the folder a link points at instead of the link.
#[cfg(windows)]
fn is_wine_link(dir: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    let marked = |m: fs::Metadata| m.file_attributes() & REPARSE_POINT != 0;
    // Wine only marks links when it lists the folder they're in. Windows marks them both ways, and handles them well.
    let mut listed = dir.parent().and_then(|p| fs::read_dir(p).ok()).into_iter().flatten().flatten();
    let entry = listed.find(|e| Some(&*e.file_name()) == dir.file_name()).and_then(|e| e.metadata().ok());
    entry.is_some_and(marked) && !dir.symlink_metadata().is_ok_and(marked)
}

#[cfg(not(windows))]
fn is_wine_link(_: &Path) -> bool {
    false
}

fn refuse_wine_link(m: &Mod) -> Res<()> {
    if is_wine_link(&m.dir) { Err(format!("{} is a link, which only the Linux version of the mod manager can change", m.name)) } else { Ok(()) }
}

pub fn set_enabled(m: &Mod, on: bool) -> Res<()> {
    refuse_wine_link(m)?;
    let to = m.dir.with_file_name(if on { m.name.clone() } else { format!("_{}", m.name) });
    // Renaming over a link would silently replace it.
    if to.symlink_metadata().is_ok() {
        return Err(format!("{} already exists", to.display()));
    }
    at(&m.dir, fs::rename(&m.dir, to))
}

/// The mods that were on when it was saved, in the order they apply.
pub struct Preset {
    pub name: String,
    pub mods: Vec<String>,
}

/// Each preset is a line with its name, then its mods on lines that start with a tab.
const PRESETS: &str = "presets.txt";

pub fn presets(mods: &Path) -> Res<Vec<Preset>> {
    let text = read(&mods.join(PRESETS))?.unwrap_or_default();
    let mut presets: Vec<Preset> = vec![];
    for line in String::from_utf8_lossy(&text).lines() {
        match (line.strip_prefix('\t'), presets.last_mut()) {
            (Some(m), Some(p)) => p.mods.push(m.into()),
            (None, _) if !line.is_empty() => presets.push(Preset { name: line.into(), mods: vec![] }),
            _ => (),
        }
    }
    Ok(presets)
}

fn write_presets(mods: &Path, presets: &[Preset]) -> Res<()> {
    // A game without mods has no folder for them yet.
    at(mods, fs::create_dir_all(mods))?;
    let text = |p: &Preset| format!("{}\n{}", p.name, p.mods.iter().map(|m| format!("\t{m}\n")).collect::<String>());
    replace(&mods.join(PRESETS), presets.iter().map(text).collect::<String>().as_bytes())
}

/// Replaces the preset that already has this name.
pub fn save_preset(mods: &Path, name: &str, list: &[Mod]) -> Res<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name for the preset".into());
    }
    let on = list.iter().filter(|m| m.on).map(|m| m.name.clone()).collect();
    let new = Preset { name: name.into(), mods: on };
    let mut presets = presets(mods)?;
    match presets.iter_mut().find(|p| p.name == name) {
        Some(p) => *p = new,
        None => presets.push(new),
    }
    write_presets(mods, &presets)
}

pub fn delete_preset(mods: &Path, name: &str) -> Res<()> {
    let mut presets = presets(mods)?;
    presets.retain(|p| p.name != name);
    write_presets(mods, &presets)
}

/// Turns on only the preset's mods, in its order. The rest go below them. Mods that are gone are an error, after the others are on.
pub fn load_preset(mods: &Path, preset: &Preset, list: &[Mod]) -> Res<String> {
    let place = |m: &Mod| preset.mods.iter().position(|n| *n == m.name);
    let mut order: Vec<_> = list.iter().collect();
    // None sorts first, and the last mod wins.
    order.sort_by_key(|m| place(m));
    save_order(mods, order.iter().map(|m| &m.name[..]))?;
    for m in list {
        let on = place(m).is_some();
        if m.on != on {
            set_enabled(m, on)?;
        }
    }
    let gone: Vec<_> = preset.mods.iter().filter(|n| list.iter().all(|m| m.name != **n)).map(|n| &n[..]).collect();
    let done = format!("Loaded {}", preset.name);
    if gone.is_empty() { Ok(done) } else { Err(format!("{done}, but these mods are not installed: {}", gone.join(", "))) }
}

/// What to send someone so they can import a preset.
pub struct Export {
    /// `keyhole|game|name|mod|mod...`. A mod with a slash is on GitHub, the others are only in the ZIP.
    /// It's all on one line, as a text field turns pasted line breaks into spaces.
    pub code: String,
    /// The mods GitHub doesn't have. With none of these the code is enough.
    local: Vec<(String, PathBuf)>,
}

impl Export {
    pub fn needs_zip(&self) -> bool {
        !self.local.is_empty()
    }
}

/// `author/repository` for a mod that was cloned from GitHub.
fn source(dir: &Path) -> Option<String> {
    let git = git2::Repository::open(dir).ok()?;
    let origin = git.find_remote("origin").ok()?;
    let url = origin.url().ok()?;
    let (author, name) = repo(url.strip_prefix("https://github.com/")?)?;
    Some(format!("{author}/{name}"))
}

pub fn export(game: &Game, preset: &Preset, list: &[Mod]) -> Res<Export> {
    if preset.mods.is_empty() {
        return Err(format!("{} has no mods to share", preset.name));
    }
    let mut code = format!("keyhole|{}|{}", game.id, preset.name.replace('|', " "));
    let mut local = vec![];
    for name in &preset.mods {
        let m = list.iter().find(|m| m.name == *name);
        let m = m.ok_or(format!("{} was not exported: {name} is not installed", preset.name))?;
        let entry = source(&m.dir).unwrap_or_else(|| {
            local.push((name.clone(), m.dir.clone()));
            name.clone()
        });
        if entry.contains('|') {
            return Err(format!("{} was not exported: rename the folder {name}, it can't have a | in it", preset.name));
        }
        code += &format!("|{entry}");
    }
    Ok(Export { code, local })
}

/// The file in the ZIP that has the code. The mods are in `mods/` next to it.
const CODE: &str = "preset.txt";

pub fn write_zip(to: &Path, export: &Export) -> Res<()> {
    let mut files = vec![];
    for (name, dir) in &export.local {
        at(dir, walk(dir, &format!("mods/{name}"), &mut files))?;
    }
    // Git's folder can have a login in it, and nobody needs the history.
    files.retain(|(rel, _)| rel.split('/').all(|part| part != ".git"));
    let new = to.with_extension("new");
    let write = || -> zip::result::ZipResult<()> {
        let mut zip = ZipWriter::new(io::BufWriter::new(File::create(&new)?));
        zip.start_file(CODE, SimpleFileOptions::default())?;
        io::Write::write_all(&mut zip, export.code.as_bytes())?;
        for (rel, path) in &files {
            let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
            let mut file = File::open(path).map_err(named)?;
            // The format needs to know up front when a file is 4 GB or more.
            let large = file.metadata()?.len() >= u32::MAX.into();
            zip.start_file(rel, SimpleFileOptions::default().large_file(large))?;
            io::copy(&mut file, &mut zip).map_err(named)?;
        }
        io::Write::flush(&mut zip.finish()?)?;
        Ok(())
    };
    let done = write().map_err(|e| format!("The preset was not exported: {e}")).and_then(|()| at(to, fs::rename(&new, to)));
    done.inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}

/// Takes one mod out of an exported ZIP. Anyone can make one of those, so nothing in it gets to pick a place outside `to`.
fn unpack(zip: &mut ZipArchive<File>, name: &str, to: &Path) -> Res<()> {
    at(to, fs::create_dir_all(to))?;
    let inside = Path::new("mods").join(name);
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| format!("{name}: {e}"))?;
        let Some(path) = file.enclosed_name().filter(|_| file.is_file()) else { continue };
        let Ok(rel) = path.strip_prefix(&inside) else { continue };
        if rel.components().any(|c| !matches!(c, Component::Normal(n) if n != ".git")) {
            continue;
        }
        let path = to.join(rel);
        at(&path, fs::create_dir_all(path.parent().unwrap()))?;
        at(&path, File::create(&path).and_then(|mut out| io::copy(&mut file, &mut out)))?;
    }
    Ok(())
}

/// Whether a mod from someone else's ZIP can have this as its folder name.
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '_'])
        && !name.contains(|c: char| c.is_control() || "/\\:".contains(c))
        // Those are the other games' lists.
        && GAMES.iter().all(|g| g.id == "kh2" || !g.id.eq_ignore_ascii_case(name))
}

pub fn import_zip(mods: &Path, game: &Game, path: &Path) -> Res<String> {
    let broken = |e: &dyn std::fmt::Display| format!("{} is not an exported preset: {e}", path.display());
    let mut zip = ZipArchive::new(at(path, File::open(path))?).map_err(|e| broken(&e))?;
    let mut code = String::new();
    zip.by_name(CODE).map_err(|e| broken(&e))?.take(1 << 20).read_to_string(&mut code).map_err(|e| broken(&e))?;
    import(mods, game, &code, Some(zip))
}

/// Installs the mods that are missing, turned off, and adds the preset. What's on now stays as it is until the preset is loaded.
pub fn import(mods: &Path, game: &Game, code: &str, mut zip: Option<ZipArchive<File>>) -> Res<String> {
    let mut parts = code.trim().split('|');
    let (Some("keyhole"), Some(id), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
        return Err("This is not a preset code. They start with keyhole|".into());
    };
    if id != game.id {
        let title = GAMES.iter().find(|g| g.id == id).map_or(id, |g| g.title);
        return Err(format!("This preset is for {title}. Switch to that game and import it again"));
    }
    // A line break or tab would end up as something else in presets.txt.
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err("This preset code has no name in it".into());
    }
    let (mut ids, mut kept, mut failed) = (vec![], vec![], vec![]);
    for entry in parts {
        let github = repo(entry);
        if github.is_none() && !safe_name(entry) {
            failed.push(format!("{entry:?} is not a mod"));
            continue;
        }
        let id = github.map_or(entry.into(), |(author, name)| format!("{author}-{name}"));
        at(mods, fs::create_dir_all(mods))?;
        // Someone who cloned it by hand can have it under another name.
        let same = |d: &PathBuf| mod_name(d).eq_ignore_ascii_case(&id) || github.is_some() && source(d).is_some_and(|s| s.eq_ignore_ascii_case(entry));
        if let Some(dir) = at(mods, all_mods(mods))?.iter().find(|d| same(d)) {
            if github.is_none() {
                kept.push(mod_name(dir));
            }
            ids.push(mod_name(dir));
            continue;
        }
        let installed = match (github, &mut zip) {
            (Some(_), _) => install(mods, game, entry),
            (None, Some(zip)) => place(mods, game, &id, |tmp| unpack(zip, entry, tmp)),
            (None, None) => Err("it's not on GitHub, ask for the ZIP".into()),
        };
        match installed {
            Ok(_) => at(mods, fs::rename(mods.join(&id), mods.join(format!("_{id}"))))?,
            Err(e) => failed.push(format!("{id}: {e}")),
        }
        ids.push(id);
    }
    let mut presets = presets(mods)?;
    // Importing the same one again is how to retry a failed download, but another preset with this name has to stay.
    let free = |n: &String| presets.iter().all(|p| p.name != *n || p.mods == ids);
    let name = iter::once(name.clone()).chain((2..).map(|i| format!("{name} ({i})"))).find(free).unwrap();
    presets.retain(|p| p.name != name);
    presets.push(Preset { name: name.clone(), mods: ids });
    write_presets(mods, &presets)?;
    let mut done = format!("Imported {name}. Load it to turn its mods on");
    if !kept.is_empty() {
        done += &format!(". You already had these, so yours were kept: {}", kept.join(", "));
    }
    if failed.is_empty() { Ok(done) } else { Err(format!("{done}. Failed:\n{}", failed.join("\n"))) }
}

/// A linked mod only loses its link.
pub fn remove(m: &Mod) -> Res<()> {
    refuse_wine_link(m)?;
    at(&m.dir, fs::remove_dir_all(&m.dir))
}

/// Author and repository from `author/repo` or a GitHub link.
pub fn repo(input: &str) -> Option<(&str, &str)> {
    let s = input.trim().trim_end_matches('/');
    let s = s.strip_prefix("https://github.com/").unwrap_or(s);
    let (author, name) = s.strip_suffix(".git").unwrap_or(s).split_once('/')?;
    let ok = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (ok(author) && ok(name)).then_some((author, name))
}

fn git<T>(r: Result<T, git2::Error>) -> Res<T> {
    r.map_err(|e| match e.code() {
        // GitHub asks for a login when a repository does not exist.
        git2::ErrorCode::Auth => "this repository does not exist or is private".into(),
        _ => e.message().into(),
    })
}

fn fetch_options(depth: i32) -> git2::FetchOptions<'static> {
    let mut proxy = git2::ProxyOptions::new();
    proxy.auto();
    let mut o = git2::FetchOptions::new();
    o.proxy_options(proxy).depth(depth);
    o
}

fn clone(url: &str, to: &Path) -> Result<(), git2::Error> {
    // Folders on this computer can't be cloned without their history.
    let depth = if url.starts_with("https:") { 1 } else { 0 };
    update_submodules(&git2::build::RepoBuilder::new().fetch_options(fetch_options(depth)).clone(url, to)?)
}

fn update_submodules(repo: &git2::Repository) -> Result<(), git2::Error> {
    for mut s in repo.submodules()? {
        // With their history, because a mod can use a commit that is not the newest.
        s.update(true, Some(git2::SubmoduleUpdateOptions::new().fetch(fetch_options(0))))?;
        update_submodules(&s.open()?)?;
    }
    Ok(())
}

/// Whether there was anything new. Local edits that clash with it are an error and stay as they are.
fn pull(dir: &Path) -> Result<bool, git2::Error> {
    let repo = git2::Repository::open(dir)?;
    let mut head = repo.head()?;
    let name = head.name()?.to_string();
    let remote = repo.branch_upstream_remote(&name)?;
    repo.find_remote(remote.as_str()?)?.fetch(&[] as &[&str], Some(&mut fetch_options(0)), None)?;
    let new = repo.find_reference(repo.branch_upstream_name(&name)?.as_str()?)?.peel_to_commit()?;
    let (analysis, _) = repo.merge_analysis(&[&repo.find_annotated_commit(new.id())?])?;
    if analysis.is_up_to_date() {
        return Ok(false);
    }
    if !analysis.is_fast_forward() {
        return Err(git2::Error::from_str("its history no longer matches the one on GitHub, remove it and install it again"));
    }
    repo.checkout_tree(new.as_object(), Some(git2::build::CheckoutBuilder::new().safe()))?;
    head.set_target(new.id(), "pull")?;
    update_submodules(&repo)?;
    Ok(true)
}

pub fn install(mods: &Path, game: &Game, input: &str) -> Res<String> {
    let (author, name) = repo(input).ok_or("Type a mod as author/repository, or paste its GitHub link")?;
    install_from(mods, game, &format!("https://github.com/{author}/{name}"), &format!("{author}-{name}"))
}

fn names(mods: &Path) -> Res<Vec<String>> {
    at(mods, fs::create_dir_all(mods))?;
    Ok(at(mods, all_mods(mods))?.iter().map(|d| mod_name(d)).collect())
}

fn install_from(mods: &Path, game: &Game, url: &str, name: &str) -> Res<String> {
    place(mods, game, name, |tmp| git(clone(url, tmp)).map(|_| ()))
}

/// Installs the mod that `fill` puts in the folder it gets.
fn place(mods: &Path, game: &Game, name: &str, fill: impl FnOnce(&Path) -> Res<()>) -> Res<String> {
    let mut names = names(mods)?;
    if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return Err(format!("{name} is already installed"));
    }
    // The game ignores names starting with a dot, so it never sees half a download.
    let tmp = mods.join(".installing");
    if tmp.exists() {
        at(&tmp, fs::remove_dir_all(&tmp))?;
    }
    fill(&tmp)?;
    if let Err(e) = about(&tmp, game) {
        at(&tmp, fs::remove_dir_all(&tmp))?;
        return Err(format!("{name} was not installed. {e}"));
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
        match git(pull(dir)) {
            Ok(false) => (),
            Ok(true) => updated.push(mod_name(dir)),
            Err(e) => failed.push(format!("{}: {e}", mod_name(dir))),
        }
    }
    let done = if updated.is_empty() { "No updates".into() } else { format!("Updated {}", updated.join(", ")) };
    if failed.is_empty() { Ok(done) } else { Err(format!("{done}. Failed:\n{}", failed.join("\n"))) }
}

fn has(data: &[u8], text: &str) -> bool {
    data.windows(text.len()).any(|w| w == text.as_bytes())
}

/// The file Panacea is loaded from. OpenKH installs it under the first name on Windows and the second on Linux.
fn active_panacea(game: &Path) -> Res<Option<&'static str>> {
    for name in ["DBGHELP.dll", "version.dll"] {
        if read(&game.join(name))?.is_some_and(|d| has(&d, "Panacea")) {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// Whether the game folder's own Keyhole has to be replaced. Fails if the DLL there is something else.
fn dll_outdated(game: &Path, ours: Option<&[u8]>) -> Res<bool> {
    match read(&game.join("dinput8.dll"))? {
        None => Ok(true),
        Some(d) if !has(&d, "keyhole.log") => {
            Err("dinput8.dll in the game folder belongs to another mod, move it away to use Keyhole".into())
        }
        // The newest thing the manager counts on is that each game has its own list.
        Some(d) => Ok(ours.map_or(!has(&d, "Dream Drop Distance"), |o| o != d)),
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

/// The first file whose name starts with `name`. Only for the zips Keyhole downloads, which are all deflated.
pub fn unzip(zip: &[u8], name: &str) -> Res<Vec<u8>> {
    let mut at = 0;
    while let Some(h) = zip.get(at..at + 30).filter(|h| h.starts_with(b"PK\x03\x04")) {
        let int = |o: usize, n: usize| h[o..o + n].iter().rev().fold(0, |v, b| v << 8 | *b as usize);
        let (names, size) = (at + 30, int(18, 4));
        let data = names + int(26, 2) + int(28, 2);
        if zip[names..].starts_with(name.as_bytes()) {
            let mut out = Vec::new();
            let read = flate2::read::DeflateDecoder::new(zip.get(data..data + size).unwrap_or_default()).read_to_end(&mut out);
            return read.map(|_| out).map_err(|e| format!("{name}: {e}"));
        }
        at = data + size;
    }
    Err(format!("{name} is not in the download"))
}

pub fn http() -> ureq::Agent {
    ureq::Agent::config_builder().https_only(true).timeout_global(Some(std::time::Duration::from_secs(900))).build().into()
}

pub fn download(url: &str) -> Result<Vec<u8>, ureq::Error> {
    // More than ureq's 10 MB, as Melon Mix's AppImage is 127 MB.
    http().get(url).call()?.body_mut().with_config().limit(200 << 20).read_to_vec()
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
    let zip = download(LUA_URL).map_err(|e| format!("LuaBackend was not downloaded: {e}"))?;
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

// Not the latest one, as the files it needs and how it's started have changed between versions. Update all of these together.
const MELON_URL: &str = "https://github.com/vitor251093/KHMelonMix/releases/download/v0.9.3";
const MELON_WINDOWS: (&str, &str) = ("MelonMix-windows-x86_64.zip", "9e9b8c6978dbb0b1e39b3c350de012aabe597d1037306eb4d31037b861facec5");
const MELON_LINUX: (&str, &str) = ("MelonMix-appimage-x86_64.zip", "17e6aa24876f16d052408dd5483233931129f6ad85c8356f0ed7c3617f16e725");
/// Its exe and the game's ROM, where Melon Mix's own guide puts them in the collection's folder.
pub const MELON_FILES: [&str; 2] = ["Image/melon/MelonMix.exe", "Image/melon/roms/days.nds"];

/// Downloads Melon Mix, which is under the GPL like LuaBackend. The ROM has to come from the person's own cartridge.
pub fn install_melon(game: &Path, linux: bool) -> Res<()> {
    let (file, sha256) = if linux { MELON_LINUX } else { MELON_WINDOWS };
    let data = download(&format!("{MELON_URL}/{file}")).map_err(|e| format!("Melon Mix was not downloaded: {e}"))?;
    if format!("{:x}", Sha256::digest(&data)) != sha256 {
        return Err("Melon Mix was not installed: the download is not the expected file".into());
    }
    let broken = |e: &dyn std::fmt::Display| format!("Melon Mix was not installed: {e}");
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|e| broken(&e))?;
    let [exe, rom] = MELON_FILES.map(|f| game.join(f));
    let roms = rom.parent().unwrap();
    at(roms, fs::create_dir_all(roms))?;
    // The exe goes last, as it being there is what says that the rest is too.
    for name in ["MelonMix.AppImage", "MelonMix.exe"].into_iter().skip(usize::from(!linux)) {
        let mut out = vec![];
        zip.by_name(name).map_err(|e| broken(&e))?.read_to_end(&mut out).map_err(|e| broken(&e))?;
        replace(&exe.with_file_name(name), &out)?;
    }
    Ok(())
}

/// The collections' own game menus.
const MENUS: [&str; 2] = ["KINGDOM HEARTS HD 1.5+2.5 Launcher.exe", "KINGDOM HEARTS HD 2.8 Launcher.exe"];

/// Where the menu is, and where the original goes. Keyhole's takes its name, and starts the original for the movies.
/// The original being in its other place is what says that Keyhole's menu is wanted.
fn menu_paths(game: &Path) -> Option<(PathBuf, PathBuf)> {
    let paths = |name| (game.join(name), game.join(name).with_extension("original.exe"));
    MENUS.into_iter().map(paths).find(|(menu, original)| menu.is_file() || original.is_file())
}

fn is_our_menu(exe: &[u8]) -> bool {
    has(exe, "keyhole-menu.txt")
}

/// Whether this is a game folder that Keyhole's menu works in. Epic's version starts its games in another way.
pub fn can_have_menu(game: &Path) -> bool {
    game.join("steam_api64.dll").is_file() && menu_paths(game).is_some()
}

pub fn has_menu(game: &Path) -> bool {
    menu_paths(game).is_some_and(|(_, original)| original.is_file())
}

/// Steam puts the original back when it updates or verifies the game.
fn menu_outdated(game: &Path, ours: Option<&[u8]>) -> Res<bool> {
    match menu_paths(game) {
        Some((menu, original)) if original.is_file() && ours.is_some() => Ok(read(&menu)?.as_deref() != ours),
        _ => Ok(false),
    }
}

pub fn add_menu(game: &Path, ours: &[u8]) -> Res<()> {
    let missing = "The original game menu is missing, verify the game's files in Steam first";
    let (menu, original) = menu_paths(game).ok_or(missing)?;
    match read(&menu)? {
        Some(d) if is_our_menu(&d) => (),
        Some(_) => at(&menu, fs::rename(&menu, &original))?,
        None => (),
    }
    if !original.is_file() {
        return Err(missing.into());
    }
    replace(&menu, ours).inspect_err(|_| {
        // Without any menu the collection doesn't start.
        if !menu.exists() {
            let _ = fs::rename(&original, &menu);
        }
    })
}

pub fn remove_menu(game: &Path) -> Res<()> {
    let (menu, original) = menu_paths(game).ok_or("The game menu is missing, verify the game's files in Steam")?;
    // Only Keyhole's menu can turn these off again.
    for setting in [plugins::ULTRAWIDE, plugins::SKIP_INTROS, plugins::CUTSCENES] {
        at(game, plugins::turn(game, setting, false))?;
    }
    // Steam may have put a newer one back already.
    if read(&menu)?.is_some_and(|d| !is_our_menu(&d)) {
        return at(&original, fs::remove_file(&original));
    }
    at(&original, fs::rename(&original, &menu))
}

/// Adds or removes the menu in every one of these game folders. It has the games of all the folders it's in.
pub fn set_menus(games: &[PathBuf], ours: Option<&[u8]>, on: bool) -> Res<()> {
    for game in games.iter().filter(|g| has_menu(g) != on) {
        if on { add_menu(game, ours.ok_or("keyhole-menu.exe is not next to the manager")?)? } else { remove_menu(game)? }
    }
    Ok(())
}

/// Set up, but the game has never started with Keyhole, which writes the log. From Steam on Linux that takes a launch option.
pub fn never_ran(game: &Path) -> bool {
    game.join("dinput8.dll").exists() && !game.join("keyhole.log").exists()
}

/// What "Set up" has to fix, if anything.
pub fn problem(game: &Path, ours: Option<&[u8]>, menu: Option<&[u8]>) -> Res<Option<&'static str>> {
    Ok(if dll_outdated(game, ours)? {
        Some("Keyhole is missing from the game folder or out of date")
    } else if active_panacea(game)?.is_some() {
        Some("OpenKH's Panacea is active and would replace the same files")
    } else if needs_lua(game)? {
        Some("Some of your mods have Lua scripts, which need LuaBackend. Set up downloads it from GitHub")
    } else if menu_outdated(game, menu)? {
        Some("Keyhole's game menu is out of date, or Steam has put the original one back")
    } else {
        None
    })
}

/// Every game used to share the list that's now KH2's. Moves the mods that are only for another game to its own.
fn split_list(mods: &Path) -> Res<()> {
    for dir in at(mods, all_mods(mods))? {
        let Ok((_, games)) = read_about(&dir) else { continue };
        let [game] = games[..] else { continue };
        // A relative link would point nowhere from another folder.
        if game.id == "kh2" || dir.read_link().is_ok_and(|to| to.is_relative()) || is_wine_link(&dir) {
            continue;
        }
        let list = list_dir(mods, game.id);
        let mut names = names(&list)?;
        if names.contains(&mod_name(&dir)) {
            continue;
        }
        at(&dir, fs::rename(&dir, list.join(dir.file_name().unwrap())))?;
        names.push(mod_name(&dir));
        save_order(&list, names.iter().map(String::as_str))?;
    }
    Ok(())
}

pub fn set_up(game: &Path, ours: Option<&[u8]>, menu: Option<&[u8]>) -> Res<()> {
    let outdated = dll_outdated(game, ours)?;
    if outdated && ours.is_none() {
        return Err("dinput8.dll is not next to the manager, so there is nothing to install".into());
    }
    while let Some(name) = active_panacea(game)? {
        let (from, to) = (game.join(name), game.join(format!("{name}.off")));
        if to.exists() {
            return Err(format!("{} already exists, delete one of the two", to.display()));
        }
        at(&from, fs::rename(&from, to))?;
    }
    if outdated {
        replace(&game.join("dinput8.dll"), ours.unwrap())?;
    }
    at(game, fs::create_dir_all(game.join("mods")))?;
    split_list(&game.join("mods"))?;
    if let Some(menu) = menu.filter(|_| has_menu(game)) {
        add_menu(game, menu)?;
    }
    // Last, so being offline does not keep the other mods from working.
    if needs_lua(game)? { install_lua(game) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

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
            list(&self.0, &GAMES[2]).unwrap().into_iter().map(|m| (m.name, m.on)).collect()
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
        let l = list(&t.0, &GAMES[2]).unwrap();
        assert_eq!((&l[2].title[..], l[2].author.as_deref(), &l[2].about[..]), ("First", Some("Me"), "Hi"));
        set_enabled(&l[0], true).unwrap();
        set_enabled(&l[1], false).unwrap();
        assert_eq!(t.names(), named(&[("c", true), ("B", false), ("a", true)]));
        let loaded = dinput8::overlay::mod_dirs(&t.0).unwrap();
        assert_eq!(loaded, [t.0.join("c"), t.0.join("a")]);
        t.put("_a/kh2/x", "");
        assert!(set_enabled(&l[2], false).is_err(), "must not replace another folder");
    }

    #[test]
    fn presets_bring_back_mods_and_their_order() {
        let t = Tmp::new("presets");
        for m in ["a", "b", "_c"] {
            t.put(&format!("{m}/kh2/x"), "");
        }
        let all = || list(&t.0, &GAMES[2]).unwrap();
        let load = |i: usize| load_preset(&t.0, &presets(&t.0).unwrap()[i], &all());
        save_preset(&t.0.join("bbs"), "Vanilla", &[]).unwrap();
        assert!(presets(&t.0).unwrap().is_empty() && save_preset(&t.0, " ", &all()).is_err());
        save_order(&t.0, ["b", "c", "a"].into_iter()).unwrap();
        save_preset(&t.0, " My pack ", &all()).unwrap();
        save_preset(&t.0, "None", &[]).unwrap();

        load(1).unwrap();
        assert!(all().iter().all(|m| !m.on));
        save_order(&t.0, ["a", "b", "c"].into_iter()).unwrap();
        set_enabled(&all()[2], true).unwrap();
        t.put("later/kh2/x", "");
        assert_eq!(load(0).unwrap(), "Loaded My pack");
        assert_eq!(t.names(), named(&[("c", false), ("later", false), ("b", true), ("a", true)]));

        remove(&all()[2]).unwrap();
        assert!(load(0).unwrap_err().ends_with("not installed: b"));
        assert_eq!(t.names(), named(&[("c", false), ("later", false), ("a", true)]));
        save_preset(&t.0, "My pack", &all()).unwrap();
        assert_eq!((presets(&t.0).unwrap().len(), load(0)), (2, Ok("Loaded My pack".into())), "the old one is replaced");
        delete_preset(&t.0, "My pack").unwrap();
        assert_eq!(presets(&t.0).unwrap()[0].name, "None");
    }

    #[test]
    fn presets_can_be_shared() {
        let (t, other) = (Tmp::new("export"), Tmp::new("import"));
        for m in ["hub", "own", "last"] {
            t.put(&format!("{m}/kh2/x"), m);
        }
        t.put("own/part/.git", "secret");
        let git = git2::Repository::init(t.0.join("hub")).unwrap();
        git.remote("origin", "https://github.com/me/Hub.git").unwrap();
        // The login in this one must not get out.
        let git = git2::Repository::init(t.0.join("own")).unwrap();
        git.remote("origin", "https://me:token@github.com/me/own").unwrap();
        let all = |t: &Tmp| list(&t.0, &GAMES[2]).unwrap();
        let export = |mods: &[&str]| {
            let preset = Preset { name: "My | pack".into(), mods: mods.iter().map(|m| m.to_string()).collect() };
            super::export(&GAMES[2], &preset, &all(&t))
        };
        assert!(export(&[]).is_err() && export(&["gone"]).is_err());
        let code = export(&["hub"]).unwrap();
        assert_eq!((&code.code[..], code.needs_zip()), ("keyhole|kh2|My   pack|me/Hub", false));
        let zip = export(&["own", "hub", "last"]).unwrap();
        assert!(zip.needs_zip());
        let file = other.0.join("pack.zip");
        write_zip(&file, &zip).unwrap();
        assert!(!other.0.join("pack.new").exists());
        let names: Vec<_> = ZipArchive::new(File::open(&file).unwrap()).unwrap().file_names().map(|n| n.unwrap().into_owned()).collect();
        assert_eq!(names.len(), 3, "{names:?}");

        // Already there under another name and turned off, so nothing is downloaded.
        other.put("_mine/kh2/x", "");
        git2::Repository::init(other.0.join("_mine")).unwrap().remote("origin", "https://github.com/me/hub").unwrap();
        other.put("last/kh2/x", "theirs");
        save_preset(&other.0, "My pack", &[]).unwrap();
        assert!(import_zip(&other.0, &GAMES[3], &file).unwrap_err().contains("Kingdom Hearts II"));
        for _ in 0..2 {
            assert!(import_zip(&other.0, &GAMES[2], &file).unwrap().contains("kept"));
            let p = presets(&other.0).unwrap();
            assert_eq!((p.len(), &p[1].name[..], &p[1].mods[..]), (2, "My pack (2)", &["own", "mine", "last"].map(String::from)[..]));
        }
        assert_eq!(fs::read(other.0.join("_own/kh2/x")).unwrap(), b"own");
        assert_eq!(fs::read(other.0.join("last/kh2/x")).unwrap(), b"theirs");
        load_preset(&other.0, &presets(&other.0).unwrap()[1], &all(&other)).unwrap();
        assert_eq!(other.names(), named(&[("own", true), ("mine", true), ("last", true)]));
    }

    #[test]
    fn a_shared_preset_stays_in_its_folder() {
        let t = Tmp::new("evil");
        let (mods, file) = (t.0.join("mods"), t.0.join("evil.zip"));
        let mut zip = ZipWriter::new(File::create(&file).unwrap());
        let code = "keyhole|kh2|a\n\tb|ok|..|../up|bbs|_x|C:x|";
        for (name, data) in [(CODE, code), ("mods/ok/kh2/x", ""), ("mods/ok/../../../up", ""), ("mods/ok/../up", ""), ("mods/ok/.git/config", "")] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            io::Write::write_all(&mut zip, data.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        assert_eq!(import_zip(&mods, &GAMES[2], &file).unwrap_err().lines().count(), 7);
        let p = presets(&mods).unwrap();
        assert_eq!((p.len(), &p[0].name[..], &p[0].mods[..]), (1, "a b", &["ok".to_string()][..]));
        let inside = |dir: &Path| {
            let mut names: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        assert_eq!(inside(&t.0), ["evil.zip", "mods"]);
        assert_eq!(inside(&mods), ["_ok", ORDER, PRESETS]);
        assert_eq!(inside(&mods.join("_ok")), ["kh2"]);
        for bad in ["", "me/mod", "keyhole", "keyhole|kh2", "keyhole|kh2| "] {
            assert!(import(&mods, &GAMES[2], bad, None).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_game_has_its_own_list() {
        let t = Tmp::new("lists");
        let [kh1, _, kh2, bbs, _] = &GAMES;
        t.put("mods/a/mod.yml", "game: KH1");
        t.put("mods/_b/kh1/x", "");
        t.put("mods/both/kh1/x", "");
        t.put("mods/both/kh2/x", "");
        t.put("mods/pack/mod.yml", "isCollection: true\nassets:\n- {name: x, game: kh1}\n- {name: y, game: bbs}");
        t.put("mods/unsaid/mod.yml", "title: Unsaid");
        t.put("mods/same/mod.yml", "game: bbs");
        t.put("mods/bbs/same/mod.yml", "title: Mine");
        let mods = t.0.join("mods");
        save_order(&mods, ["b", "a"].into_iter()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("bbs/same", mods.join("link")).unwrap();
        split_list(&mods).unwrap();
        split_list(&mods).unwrap();
        let of = |game: &Game| list(&list_dir(&mods, game.id), game).unwrap();
        let names = |game| of(game).into_iter().map(|m| (m.name, m.on)).filter(|m| m.0 != "link").collect::<Vec<_>>();
        assert_eq!(names(kh1), named(&[("b", false), ("a", true)]), "in the order they had");
        assert_eq!(names(kh2), named(&[("both", true), ("pack", true), ("same", true), ("unsaid", true)]));
        assert_eq!(of(bbs)[0].title, "Mine", "nothing is replaced");
        #[cfg(unix)]
        assert!(mods.join("link/mod.yml").is_file());

        let about = |name: &str| of(kh2).into_iter().find(|m| m.name == name).unwrap().about;
        assert_eq!(about("pack"), "Does nothing for Kingdom Hearts II: it's a mod for Kingdom Hearts and Birth by Sleep");
        assert!(about("both").is_empty() && about("unsaid").is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn removing_a_linked_mod_keeps_its_files() {
        let (t, real) = (Tmp::new("links"), Tmp::new("target"));
        real.put("mod.yml", "title: Linked");
        std::os::unix::fs::symlink(&real.0, t.0.join("x")).unwrap();
        remove(&list(&t.0, &GAMES[2]).unwrap()[0]).unwrap();
        assert!(t.names().is_empty() && real.0.join("mod.yml").is_file());
    }

    #[test]
    fn steam_libraries() {
        let vdf = "\"0\"\n{\n\t\"path\"\t\t\"/mnt/My Games\"\n\t\"label\"\t\"\"\n\t\"path\"\t\t\"D:\\\\Steam\"\n}";
        assert_eq!(values(vdf, "path").collect::<Vec<_>>(), ["/mnt/My Games", "D:\\Steam"]);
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
        let part = Tmp::new("part");
        let run = |dir: &Path, args: &[&str]| assert!(Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success());
        let commit_in = |dir: &Path| {
            run(dir, &["init", "-q"]);
            run(dir, &["add", "."]);
            run(dir, &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-qm", "x"]);
        };
        let commit = || commit_in(&src.0);
        part.put("p.txt", "1");
        commit_in(&part.0);
        let url = format!("file://{}", src.0.display());
        src.put("notes.txt", "");
        commit();
        assert!(install_from(&t.0, &GAMES[2], &url, "a-mod").is_err());
        assert!(t.names().is_empty() && !t.0.join(".installing").exists());
        src.put("mod.yml", "game: Recom");
        commit();
        let wrong = install_from(&t.0, &GAMES[2], &url, "a-mod").unwrap_err();
        assert!(wrong.contains("it's a mod for Re:Chain of Memories") && t.names().is_empty(), "{wrong}");
        src.put("mod.yml", "title: One");
        run(&src.0, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", &part.0.display().to_string(), "part"]);
        commit();
        t.put("z/kh2/x", "");
        install_from(&t.0, &GAMES[2], &url, "a-mod").unwrap();
        assert_eq!(t.names(), named(&[("z", true), ("a-mod", true)]), "a new mod wins");
        assert!(install_from(&t.0, &GAMES[2], &url, "A-Mod").is_err());
        assert_eq!(update_all(&t.0).unwrap(), "No updates");
        src.put("mod.yml", "title: Two");
        part.put("p.txt", "2");
        commit_in(&part.0);
        run(&src.0.join("part"), &["pull", "-q"]);
        commit();
        t.put("a-mod/mod.yml", "title: Mine");
        assert!(update_all(&t.0).is_err());
        assert_eq!(list(&t.0, &GAMES[2]).unwrap()[1].title, "Mine", "local edits are kept");
        t.put("a-mod/mod.yml", "title: One");
        assert_eq!(update_all(&t.0).unwrap(), "Updated a-mod");
        assert_eq!(list(&t.0, &GAMES[2]).unwrap()[1].title, "Two");
        assert_eq!(fs::read(t.0.join("a-mod/part/p.txt")).unwrap(), b"2");
        assert_eq!(update_all(&t.0).unwrap(), "No updates");
    }

    /// Needs the internet.
    #[test]
    #[ignore]
    fn installs_from_github() {
        let t = Tmp::new("github");
        install(&t.0, &GAMES[2], "shananas/AutoBoosts").unwrap();
        let repo = git2::Repository::open(t.0.join("shananas-AutoBoosts")).unwrap();
        assert!(repo.is_shallow());
        assert_eq!(update_all(&t.0).unwrap(), "No updates");
        let shared = Preset { name: "Shared".into(), mods: vec!["shananas-AutoBoosts".into()] };
        let code = export(&GAMES[2], &shared, &list(&t.0, &GAMES[2]).unwrap()).unwrap().code;
        let friend = Tmp::new("friend");
        import(&friend.0, &GAMES[2], &code, None).unwrap();
        assert_eq!(friend.names(), named(&[("shananas-AutoBoosts", false)]), "off until the preset is loaded");
        // The same mod as someone would have it who installed it long ago.
        let dir = t.0.join("shananas-AutoBoosts");
        let newest = repo.head().unwrap().target();
        let run = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&dir).args(args).status().unwrap().success());
        fs::remove_dir_all(&dir).unwrap();
        fs::create_dir(&dir).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&["remote", "add", "origin", "https://github.com/shananas/AutoBoosts"]);
        run(&["config", "branch.main.remote", "origin"]);
        run(&["config", "branch.main.merge", "refs/heads/main"]);
        run(&["fetch", "-q", "--depth=1", "origin", "5f9fa7f7f3985ff4e2411809583a9a781a9b49a7"]);
        run(&["reset", "-q", "--hard", "FETCH_HEAD"]);
        assert_eq!(update_all(&t.0).unwrap(), "Updated shananas-AutoBoosts");
        assert_eq!(git2::Repository::open(&dir).unwrap().head().unwrap().target(), newest);
        run(&["diff", "--quiet", "HEAD"]);
        let missing = install(&t.0, &GAMES[2], "shananas/no-such-mod-here").unwrap_err();
        assert!(missing.contains("does not exist"), "{missing}");
    }

    #[test]
    fn set_up_replaces_only_our_dll_and_parks_panacea() {
        let t = Tmp::new("setup");
        let ours = Some(&b"keyhole.log Dream Drop Distance v2"[..]);
        assert!(problem(&t.0, ours, None).unwrap().is_some());
        assert!(set_up(&t.0, None, None).is_err());
        t.put("dinput8.dll", "someone else's");
        assert!(problem(&t.0, ours, None).is_err() && set_up(&t.0, ours, None).is_err());
        t.put("dinput8.dll", "keyhole.log v1");
        t.put("version.dll", "a Panacea build");
        t.put("DBGHELP.dll", "a Panacea build");
        assert!(problem(&t.0, None, None).unwrap().is_some());
        set_up(&t.0, ours, None).unwrap();
        assert_eq!(problem(&t.0, ours, None), Ok(None));
        assert_eq!(problem(&t.0, None, None), Ok(None));
        for name in ["version.dll", "DBGHELP.dll"] {
            assert!(t.0.join(format!("{name}.off")).is_file() && !t.0.join(name).exists());
        }
        assert!(never_ran(&t.0));

        // LuaBackend is only asked for by mods with scripts, and one that is already there is used.
        t.put("mods/a/kh2/scripts/a.lua", "");
        assert!(problem(&t.0, ours, None).unwrap().unwrap().contains("LuaBackend"));
        t.put("LuaBackend.toml", "mine");
        t.put("DBGHELP.dll", "reads LuaBackend.toml");
        set_up(&t.0, ours, None).unwrap();
        assert_eq!(problem(&t.0, ours, None), Ok(None));
        assert!(t.0.join("LuaBackend.dll").is_file() && !t.0.join("DBGHELP.dll").exists());
        assert_eq!(fs::read(t.0.join("LuaBackend.toml")).unwrap(), b"mine");
    }

    #[test]
    fn the_original_menu_is_never_lost() {
        MENUS.into_iter().for_each(keeps_the_original);
    }

    fn keeps_the_original(name: &str) {
        let t = Tmp::new(name);
        let (v1, v2) = (&b"keyhole-menu.txt v1"[..], &b"keyhole-menu.txt v2"[..]);
        let dll = Some(&b"keyhole.log"[..]);
        let menu = || fs::read(t.0.join(name)).unwrap();
        t.put("dinput8.dll", "keyhole.log");
        assert!(add_menu(&t.0, v1).is_err() && !t.0.join(name).exists(), "nothing to keep");
        t.put(name, "original");
        assert!(!can_have_menu(&t.0), "Epic");
        t.put("steam_api64.dll", "");
        assert!(can_have_menu(&t.0) && !has_menu(&t.0));
        set_up(&t.0, dll, Some(v1)).unwrap();
        assert_eq!(menu(), b"original", "only installed when asked for");

        // Twice, as the second time must not take Keyhole's menu for the original.
        for _ in 0..2 {
            add_menu(&t.0, v1).unwrap();
            assert!(has_menu(&t.0) && menu() == v1);
        }
        assert_eq!(problem(&t.0, dll, Some(v1)), Ok(None));
        assert_eq!(problem(&t.0, dll, None), Ok(None));
        assert!(problem(&t.0, dll, Some(v2)).unwrap().is_some());
        set_up(&t.0, dll, Some(v2)).unwrap();
        assert_eq!(menu(), v2);

        // Steam updated the game, so its new menu is the one to keep.
        t.put(name, "original 2");
        assert!(problem(&t.0, dll, Some(v2)).unwrap().is_some());
        set_up(&t.0, dll, Some(v2)).unwrap();
        assert_eq!(menu(), v2);
        let settings = [plugins::ULTRAWIDE, plugins::SKIP_INTROS, plugins::CUTSCENES];
        settings.iter().for_each(|s| plugins::turn(&t.0, s, true).unwrap());
        remove_menu(&t.0).unwrap();
        assert!(!has_menu(&t.0) && menu() == b"original 2");
        assert!(!settings.iter().any(|s| plugins::is_on(&t.0, s)), "nothing else could turn them off");

        let (games, here) = ([t.0.clone()], || has_menu(&t.0));
        assert!(set_menus(&games, None, true).is_err() && !here());
        for on in [true, true, false, false, true] {
            set_menus(&games, Some(v2), on).unwrap();
            assert_eq!(here(), on);
        }
        t.put(name, "original 3");
        remove_menu(&t.0).unwrap();
        assert!(!has_menu(&t.0) && menu() == b"original 3");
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

    /// Needs the internet.
    #[test]
    #[ignore]
    fn downloads_melon_mix() {
        for (linux, files) in [(false, &["MelonMix.exe", "roms"][..]), (true, &["MelonMix.AppImage", "MelonMix.exe", "roms"])] {
            let t = Tmp::new(&format!("melon-{linux}"));
            install_melon(&t.0, linux).unwrap();
            let folder = t.0.join("Image/melon");
            let mut names: Vec<_> = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            assert_eq!(names, files);
            assert!(fs::read(folder.join("MelonMix.exe")).unwrap().starts_with(b"MZ"));
            assert!(!linux || fs::read(folder.join("MelonMix.AppImage")).unwrap().get(8..11) == Some(b"AI\x02"));
        }
    }
}
