//! Turns loose files in mods/<mod>/<game>/ and OpenKH recipes into archive entries, built in memory when the game asks.
use crate::bar;
use crate::pkg::{Archives, Asset, Hash, Original, bad, hash, i32_at, read_entry, write_entry};
use crate::plugins::is_plugin;
use crate::recipe::{self, Change};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

const OFFSET_BITS: i32 = 0x1fff_ffff;

pub struct Slot {
    pub path: String,
    pub hash: Hash,
    pub is_new: bool,
    /// Lowest priority first.
    pub changes: Vec<Change>,
    /// HD asset name, such as `-0.dds` or `se/limit/se407`, and the mod file replacing it.
    pub hd: Vec<(String, PathBuf)>,
}

pub struct Overlay {
    pub archives: Archives,
    pub slots: Vec<Slot>,
}

pub(crate) fn walk(dir: &Path, rel: &str, found: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let rel = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        if p.is_dir() {
            walk(&p, &rel, found)?;
        } else {
            found.push((rel, p));
        }
    }
    Ok(())
}

/// One mod name per line, in the order they apply. Written by the mod manager.
pub const ORDER: &str = "order.txt";

fn folder(dir: &Path) -> String {
    dir.file_name().unwrap().to_string_lossy().into_owned()
}

/// A leading `_` turns a mod off.
pub fn enabled(dir: &Path) -> bool {
    !folder(dir).starts_with('_')
}

/// The folder name a mod has while it is on.
pub fn mod_name(dir: &Path) -> String {
    folder(dir).trim_start_matches('_').into()
}

/// Every mod, on or off, in the order they apply, so later ones win. Mods missing from the order file
/// come last, alphabetically. Names starting with `.` are not mods.
pub fn all_mods(mods: &Path) -> io::Result<Vec<PathBuf>> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(mods)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| !folder(p).starts_with('.') && p.is_dir())
        .collect();
    let order = match fs::read(mods.join(ORDER)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        order => order?,
    };
    let order = String::from_utf8_lossy(&order);
    dirs.sort_by_cached_key(|p| {
        let name = mod_name(p);
        (order.lines().position(|l| l == name).unwrap_or(usize::MAX), name.to_lowercase())
    });
    Ok(dirs)
}

pub fn mod_dirs(mods: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(all_mods(mods)?.into_iter().filter(|p| enabled(p)).collect())
}

/// Every (game path, change) in a mod, or `None` if the folder is not a mod for this game.
pub(crate) fn files(dir: &Path, game: &str, log: &dyn Fn(&str)) -> io::Result<Option<Vec<(String, Change)>>> {
    let recipe = dir.join("mod.yml");
    if recipe.is_file() {
        return Ok(Some(recipe::read(&recipe, game, log).unwrap_or_else(|e| {
            log(&format!("mod {} skipped: {e}", dir.display()));
            vec![]
        })));
    }
    if !dir.join(game).is_dir() {
        return Ok(None);
    }
    let mut files = Vec::new();
    walk(&dir.join(game), "", &mut files)?;
    Ok(Some(files.into_iter().map(|(rel, p)| (rel, Change::File(p))).collect()))
}

impl Overlay {
    pub fn load(archives: Archives, mods: &Path, game: &str, log: &dyn Fn(&str)) -> io::Result<Self> {
        let mut by_path: BTreeMap<String, (Vec<Change>, Vec<(String, PathBuf)>)> = BTreeMap::new();
        let mut assets = Vec::new();
        for dir in mod_dirs(mods)? {
            let Some(found) = files(&dir, game, log)? else {
                log(&format!("mod {} skipped: it has no mod.yml and no {game} folder", dir.display()));
                continue;
            };
            let (all, mut absent) = (found.len(), 0);
            for (rel, change) in found {
                if is_plugin(&rel) {
                    continue;
                }
                if let (Some(r), Change::File(p)) = (rel.strip_prefix("raw/"), &change) {
                    by_path.entry(r.into()).or_default().0.push(Change::Raw(p.clone()));
                    continue;
                }
                match (rel.strip_prefix("remastered/"), &change) {
                    (Some(r), Change::File(p)) => assets.push((r.to_string(), p.clone())),
                    // Files copied from the game bring their own HD assets along.
                    (Some(_), Change::Internal(_)) => (),
                    // Recipes name every language, but each release only has some of them.
                    (_, Change::Recipe(_)) if !archives.has(&hash(&rel)) && !by_path.contains_key(&rel) => absent += 1,
                    (_, Change::Internal(from)) if !archives.has(&hash(from)) => absent += 1,
                    _ => by_path.entry(rel).or_default().0.push(change),
                }
            }
            log(&format!("mod {}: {all} files", dir.display()));
            if absent > 0 {
                log(&format!("  {absent} of them edit files this release of the game does not have"));
            }
        }
        for (rel, p) in assets {
            // Asset names can contain slashes, so the owner is whichever parent is a real file.
            let owner = rel
                .match_indices('/')
                .map(|(i, _)| &rel[..i])
                .find(|o| archives.has(&hash(o)) || by_path.get(*o).is_some_and(|f| !f.0.is_empty()));
            match owner {
                Some(o) => {
                    let name = rel[o.len() + 1..].to_string();
                    by_path.entry(o.to_string()).or_default().1.push((name, p));
                }
                None => log(&format!("skipped HD asset {rel}: its file is not in the game or in a mod")),
            }
        }
        let mut slots = Vec::new();
        let mut new = 0;
        for (path, (changes, hd)) in by_path {
            let hash = hash(&path);
            let is_new = !archives.has(&hash);
            new += is_new as usize;
            slots.push(Slot { path, hash, is_new, changes, hd });
        }
        log(&format!("{new} files are not in the archives, so only new content can load them"));
        Ok(Self { archives, slots })
    }

    pub fn build(&self, slot: &Slot, log: &dyn Fn(&str)) -> io::Result<Vec<u8>> {
        let mut orig = self.archives.read(&slot.hash)?;
        let mut data: Option<Vec<u8>> = None;
        let game_file = |p: &str| {
            let found = self.archives.read(&hash(p)).map_err(|e| e.to_string())?;
            found.map(|o| o.data).ok_or_else(|| format!("{p} is not in the game"))
        };
        for c in &slot.changes {
            data = Some(match c {
                Change::File(f) => {
                    let next = fs::read(f)?;
                    match (&data, &orig) {
                        (Some(cur), Some(o)) => match bar::merge(&o.data, cur, &next) {
                            Some(m) => {
                                log(&format!("merged {} into {}", f.display(), slot.path));
                                m
                            }
                            None => next,
                        },
                        _ => next,
                    }
                }
                Change::Raw(f) => {
                    let raw = read_entry(&mut fs::File::open(f)?, 0)?;
                    orig.insert(raw).data.clone()
                }
                Change::Internal(from) => {
                    orig = self.archives.read(&hash(from))?;
                    orig.as_ref().ok_or_else(|| bad("the file it copies is not in the game"))?.data.clone()
                }
                Change::Recipe(r) => {
                    let cur = data.as_deref().or(orig.as_ref().map(|o| &o.data[..])).unwrap_or(&[]);
                    match r.apply(cur, &game_file, log) {
                        Ok(d) => d,
                        Err(e) => {
                            log(&format!("{}: recipe skipped: {e}", slot.path));
                            continue;
                        }
                    }
                }
            });
        }
        let data = match (data, &orig) {
            (Some(d), _) => d,
            (None, Some(o)) => o.data.clone(),
            (None, None) => return Err(bad("nothing to load")),
        };
        let assets = attach(slot, orig.as_ref(), &data, log)?;
        write_entry(&Original { data, assets, date: orig.map_or(0, |o| o.date) })
    }
}

impl Overlay {
    /// Unpacked size of a file the game's index does not list.
    pub fn new_size(&self, slot: &Slot) -> io::Result<i32> {
        match slot.changes.last() {
            Some(Change::File(p)) => Ok(fs::metadata(p)?.len() as i32),
            _ => i32_at(&self.build(slot, &|_| ())?, 0).ok_or_else(|| bad("empty file")),
        }
    }
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

fn offset(target: i32) -> i32 {
    target & OFFSET_BITS
}

/// Rebuilds the HD table for `data` from the mod's textures and the originals that still have a home.
fn attach(slot: &Slot, orig: Option<&Original>, data: &[u8], log: &dyn Fn(&str)) -> io::Result<Vec<Asset>> {
    let originals = orig.map_or(&[][..], |o| &o.assets);
    let mut hd: BTreeMap<String, &(String, PathBuf)> = BTreeMap::new();
    for file in &slot.hd {
        hd.insert(stem(&file.0).to_lowercase(), file);
    }
    let load = |(name, p): &(String, PathBuf), target: i32| -> io::Result<Asset> {
        let stored = fs::read(p)?;
        Ok(Asset { name: name.clone(), target, size: stored.len(), packed: false, stored })
    };
    let mut out: Vec<Asset> = Vec::new();

    // `-3.dds` means the 4th texture in file order when the file is the mod's own. Otherwise it
    // means whatever the game calls `-3`, which the loop over the originals handles.
    let new = bar::textures(data);
    let positional = hd.keys().filter(|k| k.starts_with('-')).count();
    let changed = orig.is_none_or(|o| o.data != data);
    let game_uses_dashes = originals.iter().any(|a| a.name.starts_with('-'));
    let same_order = || {
        let old = bar::textures(&orig.unwrap().data);
        old.iter().map(|t| offset(*t)).eq(originals.iter().map(|a| offset(a.target)))
    };
    if changed && positional > 0 && (!game_uses_dashes || positional == new.len() || same_order()) {
        for (i, target) in new.iter().enumerate() {
            if let Some(p) = hd.remove(&format!("-{i}")) {
                out.push(load(p, *target)?);
            }
        }
    }
    let positional_end = out.len();
    for a in originals {
        let moved = if a.target < 0 {
            Some(a.target)
        } else {
            bar::relocate(&orig.unwrap().data, data, offset(a.target) as usize)
                .map(|n| n as i32 | (a.target & !OFFSET_BITS))
        };
        if let Some(t) = moved
            && t >= 0
            && let Some(taken) = out[..positional_end].iter_mut().find(|x| offset(x.target) == offset(t))
        {
            taken.target = t;
            continue;
        }
        match (moved, hd.remove(&stem(&a.name).to_lowercase())) {
            (Some(t), Some(p)) => out.push(load(p, t)?),
            (Some(t), None) => out.push(Asset { target: t, ..a.clone() }),
            // The mod repainted this texture but ships HD art for it, so its old place is the best guess.
            (None, Some(p)) => out.push(load(p, a.target)?),
            (None, None) => log(&format!("{}: {} dropped, the mod changed that texture", slot.path, a.name)),
        }
    }
    for (name, file) in &hd {
        // Sounds such as `se/obj/se503` belong to the whole file, not to a texture.
        if name.starts_with("se/") {
            out.push(load(file, -1)?);
            continue;
        }
        log(&format!("{}: HD asset {name} matches no texture, ignored", slot.path));
    }
    renumber(&mut out, positional_end);
    Ok(out)
}

/// The game takes a texture's slot from the digits ending its name, and a repeat overwrites the first.
/// Moves originals off the numbers the mod's first `fixed` textures use.
fn renumber(assets: &mut [Asset], fixed: usize) {
    let digits = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let numbers: Vec<Option<usize>> = assets.iter().map(|a| stem(&a.name)[digits(stem(&a.name))..].parse().ok()).collect();
    let mut used: Vec<usize> = numbers.iter().flatten().copied().collect();
    for (i, a) in assets.iter_mut().enumerate().skip(fixed) {
        if a.target >= 0 && numbers[i].is_some() && numbers[..fixed].contains(&numbers[i]) {
            let free = (0..).find(|n| !used.contains(n)).unwrap();
            used.push(free);
            let (s, ext) = a.name.split_at(stem(&a.name).len());
            a.name = format!("{}{free}{ext}", &s[..digits(s)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_originals_leave_the_mods_numbers_alone() {
        let asset = |name: &str| Asset { name: name.into(), target: 0, size: 0, packed: false, stored: vec![] };
        let mut a = ["-0.dds", "-1.dds", "US_x1.png", "US_x7.png", "FR_x7.png"].map(asset);
        renumber(&mut a, 2);
        assert_eq!(a.map(|a| a.name), ["-0.dds", "-1.dds", "US_x2.png", "US_x7.png", "FR_x7.png"]);
    }
}
