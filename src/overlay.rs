//! Turns loose files in a mod's <game> folder and OpenKH recipes into archive entries, built in memory when the game asks.
use crate::bar;
use crate::games::GAMES;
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
    /// HD asset name, such as `-0.dds` or `se/limit/se407`, and what replaces it. Lowest priority first.
    pub hd: Vec<(String, HdSource)>,
}

pub enum HdSource {
    /// The mod ships the asset.
    File(PathBuf),
    /// Use one of the game's own: the file it belongs to, then its name.
    Internal(String, String),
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

/// Where a game's mods are. KH2's are in the mods folder itself, because it was the only one with a list at first.
pub fn list_dir(mods: &Path, game: &str) -> PathBuf {
    if game == "kh2" { mods.into() } else { mods.join(game) }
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
/// come last, alphabetically. Names starting with `.` are not mods, and neither are the other games' lists.
pub fn all_mods(mods: &Path) -> io::Result<Vec<PathBuf>> {
    let is_list = |p: &Path| GAMES.iter().any(|g| g.id != "kh2" && folder(p).eq_ignore_ascii_case(g.id));
    let mut dirs: Vec<PathBuf> = fs::read_dir(mods)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| !folder(p).starts_with('.') && !is_list(p) && p.is_dir())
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

/// The folder with a mod's loose files for a game. OpenKH builds Re:CoM's as `Recom`.
pub fn game_dir(dir: &Path, game: &str) -> Option<PathBuf> {
    let mut inside = fs::read_dir(dir).ok()?.filter_map(|e| Some(e.ok()?.path()));
    inside.find(|p| folder(p).eq_ignore_ascii_case(game) && p.is_dir())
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
    let Some(loose) = game_dir(dir, game) else { return Ok(None) };
    let mut files = Vec::new();
    walk(&loose, "", &mut files)?;
    Ok(Some(files.into_iter().map(|(rel, p)| (rel, Change::File(p))).collect()))
}

/// Splits an HD path into its file and asset name. Asset names can contain slashes, so the file is
/// whichever parent exists.
fn split_hd(rel: &str, exists: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let at = rel.match_indices('/').map(|(i, _)| i).find(|i| exists(&rel[..*i]))?;
    Some((rel[..at].into(), rel[at + 1..].into()))
}

impl Overlay {
    pub fn load(archives: Archives, mods: &Path, game: &str, log: &dyn Fn(&str)) -> io::Result<Self> {
        let mut by_path: BTreeMap<String, (Vec<Change>, Vec<(String, HdSource)>)> = BTreeMap::new();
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
                    (Some(r), Change::File(p)) => assets.push((r.to_string(), HdSource::File(p.clone()))),
                    (Some(r), Change::Internal(from)) => {
                        let from = from.strip_prefix("remastered/");
                        match from.and_then(|f| split_hd(f, |o| archives.has(&hash(o)))) {
                            Some((owner, name)) => assets.push((r.to_string(), HdSource::Internal(owner, name))),
                            None => absent += 1,
                        }
                    }
                    // Recipes name every language, but each release only has some of them.
                    (_, Change::Recipe(r)) if !r.is_whole() && !archives.has(&hash(&rel)) && !by_path.contains_key(&rel) => absent += 1,
                    (_, Change::Internal(from)) if !archives.has(&hash(from)) => absent += 1,
                    _ => by_path.entry(rel).or_default().0.push(change),
                }
            }
            log(&format!("mod {}: {all} files", dir.display()));
            if absent > 0 {
                log(&format!("  {absent} of them use files this release of the game does not have"));
            }
        }
        for (rel, source) in assets {
            let exists = |o: &str| archives.has(&hash(o)) || by_path.get(o).is_some_and(|f| !f.0.is_empty());
            match split_hd(&rel, exists) {
                Some((owner, name)) => by_path.entry(owner).or_default().1.push((name, source)),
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
        if game == "kh1" && archives.sizes.is_empty() {
            log("textures of another size may look wrong: this version of the game is not supported");
        }
        Ok(Self { archives, slots })
    }

    pub fn build(&self, slot: &Slot, log: &dyn Fn(&str)) -> io::Result<Vec<u8>> {
        let mut orig = self.archives.read(&slot.hash)?;
        let mut data: Option<Vec<u8>> = None;
        let mut copied = false;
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
                    copied = false;
                    orig.insert(raw).data.clone()
                }
                Change::Internal(from) => {
                    orig = self.archives.read(&hash(from))?;
                    copied = true;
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
        let originals = orig.as_ref().map_or(&[][..], |o| &o.assets);
        let hd = self.hd(slot, originals, copied, log)?;
        let assets = match self.by_name() {
            true => self.attach_by_name(slot, hd, originals, log),
            false => attach(slot, hd, orig.as_ref(), &data, log),
        };
        write_entry(&Original { data, assets, date: orig.map_or(0, |o| o.date) })
    }

    /// These games go by the full name of an HD asset. The others go by its place in the file.
    fn by_name(&self) -> bool {
        ["kh1", "recom", "kh3d"].contains(&&self.archives.game[..])
    }

    /// The HD assets mods put on `slot`, by lowercase name, without extension if that doesn't matter. Their targets are not final.
    fn hd(&self, slot: &Slot, originals: &[Asset], copied: bool, log: &dyn Fn(&str)) -> io::Result<BTreeMap<String, Asset>> {
        let key = |name: &str| if self.by_name() { name.to_lowercase() } else { stem(name).to_lowercase() };
        let file = |path: &str| path.rsplit('/').next().unwrap().to_string();
        let mut out = BTreeMap::new();
        for (name, source) in slot.hd.iter().rev() {
            // `name`, changed to the one the original numbered like `other` has.
            let numbered = |other: &str| {
                let same = |o: &&Asset| o.target >= 0 && number(&o.name).is_some() && number(&o.name) == number(other);
                let found = originals.iter().filter(same).max_by_key(|o| o.name.starts_with('-'));
                found.map_or(name.clone(), |o| format!("{}{}", stem(&o.name), &name[stem(name).len()..]))
            };
            let mut name = name.clone();
            // A file copied from another brings that one's names, such as `US_mu0command_2dd0.png`.
            if copied && !self.by_name() && !name.starts_with("se/") && !originals.iter().any(|o| key(&o.name) == key(&name)) {
                name = numbered(&name);
            }
            if out.contains_key(&key(&name)) {
                continue;
            }
            let asset = match source {
                HdSource::File(p) => {
                    let stored = fs::read(p)?;
                    Asset { name, target: 0, size: stored.len(), packed: false, stored }
                }
                HdSource::Internal(owner, wanted) => {
                    let assets = self.archives.read(&hash(owner))?.map_or(vec![], |o| o.assets);
                    let Some(a) = assets.into_iter().find(|a| a.name.eq_ignore_ascii_case(wanted)) else {
                        log(&format!("{}: {name} not replaced, {owner} has no HD asset {wanted}", slot.path));
                        continue;
                    };
                    // Mods number effect textures in Panacea's order, not the game's. When the image comes
                    // from the same file, in any language, its number there is the game's.
                    if name.starts_with('-') && !wanted.starts_with('-') && file(owner) == file(&slot.path) {
                        name = numbered(wanted);
                    }
                    Asset { name, ..a }
                }
            };
            out.entry(key(&asset.name)).or_insert(asset);
        }
        Ok(out)
    }

    /// Does what Panacea does for these games: a mod's asset replaces the one with its name or is added, and
    /// the game's others stay, because nothing in the file says where they belong.
    fn attach_by_name(&self, slot: &Slot, mut hd: BTreeMap<String, Asset>, originals: &[Asset], log: &dyn Fn(&str)) -> Vec<Asset> {
        const PLACE: i32 = 0xff_ffff;
        let kh1 = self.archives.game == "kh1";
        let replace = |a: &Asset| match hd.remove(&a.name.to_lowercase()) {
            Some(p) if kh1 && a.target != -1 && !self.keeps_number(a, &p) => {
                let target = self.size_number(&p).map_or(a.target, |n| a.target & PLACE | n);
                Asset { target, ..p }
            }
            Some(p) => Asset { target: a.target, ..p },
            None => a.clone(),
        };
        let mut out: Vec<Asset> = originals.iter().map(replace).collect();
        for (name, p) in hd {
            let target = if !kh1 {
                originals.last().map_or(-1, |a| a.target)
            } else if let Some(at) = kh1_place(&name) {
                // Only images have a place, so models such as `-11030.cvbl` go by name alone.
                if name.ends_with(".dds") || name.ends_with(".png") { at & PLACE | self.size_number(&p).unwrap_or(0) } else { -1 }
            } else {
                log(&format!("{}: HD asset {name} matches nothing in the file, ignored", slot.path));
                continue;
            };
            if kh1 && target != -1 {
                out.retain(|a| a.target == -1 || a.target & PLACE != target & PLACE);
            }
            out.push(Asset { target, ..p });
        }
        out
    }

    /// Whether KH1's own size number still suits an image a mod replaces. Keep it whenever it fits, as a face and its
    /// blink image have to be scaled the same. I gave Sora half-size ones with the number looked up again like Panacea
    /// does, and his whole head went gray on every blink.
    fn keeps_number(&self, old: &Asset, new: &Asset) -> bool {
        let ps2 = self.archives.sizes.get((old.target as u32 >> 24) as usize);
        let fits = |[h, w]: [i32; 2]| ps2.is_some_and(|[y, x]| [1, 2, 4, 8].iter().any(|s| y * s == h && x * s == w));
        dds_size(new).is_none_or(fits) || dds_size(new) == dds_size(old)
    }

    /// KH1 keeps a number for the PS2 texture's size in a target's top byte, and scales the HD one by it.
    /// Tries the scales in Panacea's order, because most of the game's textures are 4 times as large.
    fn size_number(&self, a: &Asset) -> Option<i32> {
        let [h, w] = dds_size(a)?;
        let number = |scale: &i32| self.archives.sizes.iter().position(|[y, x]| y * scale == h && x * scale == w);
        Some((([4, 2, 8, 1].iter().find_map(number)? as u32) << 24) as i32)
    }

    /// Unpacked size of a file the game's index does not list.
    pub fn new_size(&self, slot: &Slot) -> io::Result<i32> {
        match slot.changes.last() {
            Some(Change::File(p)) => Ok(fs::metadata(p)?.len() as i32),
            _ => i32_at(&self.build(slot, &|_| ())?, 0).ok_or_else(|| bad("empty file")),
        }
    }
}

/// Height and width.
fn dds_size(a: &Asset) -> Option<[i32; 2]> {
    let d = a.unpack().ok().filter(|d| d.starts_with(b"DDS "))?;
    Some([i32_at(&d, 12)?, i32_at(&d, 16)?])
}

/// KH1 names an image after its place in the file, so `-16ecb0.dds` is at 0x16ecb0.
fn kh1_place(name: &str) -> Option<i32> {
    i32::from_str_radix(stem(name).strip_prefix('-')?, 16).ok()
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Where the digits ending a name without extension start.
fn digits(stem: &str) -> usize {
    stem.trim_end_matches(|c: char| c.is_ascii_digit()).len()
}

fn number(name: &str) -> Option<usize> {
    stem(name)[digits(stem(name))..].parse().ok()
}

fn offset(target: i32) -> i32 {
    target & OFFSET_BITS
}

/// Rebuilds the HD table for `data` from the mod's textures and the originals that still have a home.
fn attach(
    slot: &Slot,
    mut hd: BTreeMap<String, Asset>,
    orig: Option<&Original>,
    data: &[u8],
    log: &dyn Fn(&str),
) -> Vec<Asset> {
    let originals = orig.map_or(&[][..], |o| &o.assets);
    let mut out: Vec<Asset> = Vec::new();
    let relocate = |a: &Asset| {
        let old = &orig.unwrap().data;
        // KH1 numbers some assets past the end of the file, and those aren't places in it.
        if a.target < 0 || offset(a.target) as usize >= old.len() {
            return Some(a.target);
        }
        let to = bar::relocate(old, data, offset(a.target) as usize)?;
        Some(to as i32 | (a.target & !OFFSET_BITS))
    };
    let moved: Vec<Option<i32>> = originals.iter().map(relocate).collect();
    // Mods also copy a file's assets onto themselves. Those are in place already.
    if moved.iter().all(Option::is_some) {
        hd.retain(|k, p| !originals.iter().any(|a| stem(&a.name).to_lowercase() == *k && a.stored == p.stored));
    }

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
                out.push(Asset { target: *target, ..p });
            }
        }
    }
    let positional_end = out.len();
    for (a, moved) in originals.iter().zip(moved) {
        if let Some(t) = moved
            && t >= 0
            && let Some(taken) = out[..positional_end].iter_mut().find(|x| offset(x.target) == offset(t))
        {
            taken.target = t;
            continue;
        }
        match (moved, hd.remove(&stem(&a.name).to_lowercase())) {
            (Some(t), Some(p)) => out.push(Asset { target: t, ..p }),
            (Some(t), None) => out.push(Asset { target: t, ..a.clone() }),
            // The mod repainted this texture but ships HD art for it, so its old place is the best guess.
            (None, Some(p)) => out.push(Asset { target: a.target, ..p }),
            (None, None) => log(&format!("{}: {} dropped, the mod changed that texture", slot.path, a.name)),
        }
    }
    for (name, p) in hd {
        // Sounds such as `se/obj/se503` belong to the whole file, not to a texture.
        if name.starts_with("se/") {
            out.push(Asset { target: -1, ..p });
            continue;
        }
        log(&format!("{}: HD asset {name} matches no texture, ignored", slot.path));
    }
    renumber(&mut out, positional_end);
    out
}

/// The game takes a texture's slot from the digits ending its name, and a repeat overwrites the first.
/// Moves originals off the numbers the mod's first `fixed` textures use.
fn renumber(assets: &mut [Asset], fixed: usize) {
    let numbers: Vec<Option<usize>> = assets.iter().map(|a| number(&a.name)).collect();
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

    #[test]
    fn some_games_find_hd_assets_by_name() {
        let dds = |h: i32, w: i32| [&b"DDS     "[..], &[0; 4], &h.to_le_bytes(), &w.to_le_bytes()].concat();
        let asset = |name: &str, target, stored: Vec<u8>| Asset { name: name.into(), target, size: stored.len(), packed: false, stored };
        let slot = Slot { path: "x".into(), hash: hash("x"), is_new: false, changes: vec![], hd: vec![] };
        let attached = |game: &str, originals: &[Asset], mods: &[Asset]| {
            let mut archives = Archives::open(&std::env::temp_dir(), game).unwrap();
            archives.sizes = vec![[128, 128], [128, 256], [256, 256], [256, 512]];
            let hd = mods.iter().map(|a| (a.name.to_lowercase(), a.clone())).collect();
            let out = Overlay { archives, slots: vec![] }.attach_by_name(&slot, hd, originals, &|_| ());
            out.into_iter().map(|a| (a.name, a.target, a.stored.len())).collect::<Vec<_>>()
        };
        let row = |name: &str, target: i32, len: usize| (name.to_string(), target, len);

        let game = [asset("a_tm2.dds", 7, vec![0; 2]), asset("B.ABCL", 9, vec![0; 2])];
        let got = attached("recom", &game, &[asset("A_TM2.dds", 0, vec![0; 3]), asset("b.abcb", 0, vec![0; 3])]);
        assert_eq!(got, [row("A_TM2.dds", 7, 3), row("B.ABCL", 9, 2), row("b.abcb", 9, 3)]);

        // Twice the PS2 size, although four times a smaller one would fit too.
        let game = [asset("-1c3.dds", 0x20001c3, dds(512, 512)), asset("-1c4.dds", 0x1c4, dds(512, 512)), asset("-0.cvbl", -1, vec![0; 2])];
        let same = attached("kh1", &game, &[asset("-1c3.dds", 0, dds(512, 512))]);
        assert_eq!(same[0], row("-1c3.dds", 0x20001c3, 20), "same size, same number");
        let large = [asset("-1c0.dds", 0x20001c0, dds(1024, 1024))];
        let half = attached("kh1", &large, &[asset("-1c0.dds", 0, dds(512, 512))]);
        assert_eq!(half, [row("-1c0.dds", 0x20001c0, 20)], "still twice the PS2 size, same number");
        let new = [asset("-1c3.dds", 0, dds(512, 1024)), asset("-1C4.png", 0, vec![0; 3]), asset("-9.cvbl", 0, vec![0; 3]), asset("odd.dds", 0, vec![])];
        let want = [row("-1c3.dds", 0x10001c3, 20), row("-0.cvbl", -1, 2), row("-1C4.png", 0x1c4, 3), row("-9.cvbl", -1, 3)];
        assert_eq!(attached("kh1", &game, &new), want);
    }

    #[test]
    fn copies_hd_assets_from_the_games_own_files() {
        let root = std::env::temp_dir().join(format!("keyhole-hd-{}", std::process::id()));
        let put = |rel: &str, d: &[u8]| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, d).unwrap();
        };
        // Each asset's contents say which file and asset it is.
        let game: &[(&str, &[(&str, i32)])] = &[
            ("al.2dd", &[("US_al_2dd0.png", 0), ("US_al_2dd1.png", 16)]),
            ("tr.2dd", &[("US_tr_2dd0.png", 0), ("US_tr_2dd1.png", 16)]),
            ("fr/al.2dd", &[("FR_al_2dd0.png", 0), ("FR_al_2dd1.png", 16)]),
            ("obj/W.a.us", &[("-0.dds", 0), ("se/obj/se500", -1)]),
            ("obj/X.a.us", &[("-0.dds", 0), ("se/obj/se500", -1)]),
        ];
        let (mut hed, mut pkg) = (vec![], vec![]);
        for (path, assets) in game {
            let asset = |(name, target): &(&str, i32)| {
                let stored = format!("{path} {name}").into_bytes();
                Asset { name: name.to_string(), target: *target, size: stored.len(), packed: false, stored }
            };
            let assets = assets.iter().map(asset).collect();
            hed.extend(hash(path));
            hed.extend((pkg.len() as u64).to_le_bytes());
            hed.extend([0; 8]);
            pkg.extend(write_entry(&Original { data: path.as_bytes().to_vec(), assets, date: 0 }).unwrap());
        }
        put("dt/kh2_first.hed", &hed);
        put("dt/kh2_first.pkg", &pkg);

        // Builds `path` with these (target, source) copies from the game, one mod for each list.
        let build = |path: &str, mods: &[&[(&str, &str)]]| {
            let _ = fs::remove_dir_all(root.join("mods"));
            for (i, copies) in mods.iter().enumerate() {
                let mut yaml = "assets:\n".to_string();
                for (to, from) in *copies {
                    let kind = if *from == "own.png" { "" } else { ", type: internal" };
                    yaml += &format!("- {{name: {to}, method: copy, source: [{{name: {from}{kind}}}]}}\n");
                }
                put(&format!("mods/{i}/mod.yml"), yaml.as_bytes());
                put(&format!("mods/{i}/own.png"), b"own");
            }
            let log = std::cell::RefCell::new(String::new());
            let add = |m: &str| *log.borrow_mut() += &format!("{m}\n");
            let archives = Archives::open(&root.join("dt"), "kh2").unwrap();
            let overlay = Overlay::load(archives, &root.join("mods"), "kh2", &add).unwrap();
            let assets = overlay.slots.iter().find(|s| s.path == path).map_or(vec![], |slot| {
                let built = overlay.build(slot, &add).unwrap();
                read_entry(&mut io::Cursor::new(built), 0).unwrap().assets
            });
            let assets = assets.into_iter().map(|a| (a.name, a.target, String::from_utf8(a.stored).unwrap()));
            (assets.collect::<Vec<_>>(), log.into_inner())
        };
        let row = |name: &str, target: i32, from: &str| (name.to_string(), target, from.to_string());
        let (al0, al1) = ("remastered/al.2dd/US_al_2dd0.png", "remastered/al.2dd/US_al_2dd1.png");
        let (tr0, tr1) = ("remastered/tr.2dd/US_tr_2dd0.png", "remastered/tr.2dd/US_tr_2dd1.png");
        let kept = row("US_al_2dd0.png", 0, "al.2dd US_al_2dd0.png");

        // Another file's image, and another of the same file's.
        let (got, _) = build("al.2dd", &[&[(al1, tr1)]]);
        assert_eq!(got, [kept.clone(), row("US_al_2dd1.png", 16, "tr.2dd US_tr_2dd1.png")]);
        let (got, _) = build("al.2dd", &[&[(al1, al0)]]);
        assert_eq!(got, [kept.clone(), row("US_al_2dd1.png", 16, "al.2dd US_al_2dd0.png")]);

        // The last mod wins, whether the image is its own or the game's.
        let (got, _) = build("al.2dd", &[&[(al1, "own.png")], &[(al1, tr1)]]);
        assert_eq!(got[1].2, "tr.2dd US_tr_2dd1.png");
        let (got, _) = build("al.2dd", &[&[(al1, tr1)], &[(al1, "own.png")]]);
        assert_eq!(got[1].2, "own");

        // The file is copied too, so its assets have the other file's names.
        let copied = [row("US_tr_2dd0.png", 0, "tr.2dd US_tr_2dd0.png"), row("US_tr_2dd1.png", 16, "tr.2dd US_tr_2dd1.png")];
        let (got, log) = build("al.2dd", &[&[("al.2dd", "tr.2dd"), (al0, tr0)]]);
        assert_eq!(got, copied);
        assert!(!log.contains("ignored"), "{log}");
        let (got, _) = build("al.2dd", &[&[("al.2dd", "tr.2dd"), (al0, tr0)], &[(al0, "own.png")]]);
        assert_eq!(got, [row("US_tr_2dd0.png", 0, "own"), copied[1].clone()]);

        let (fr, own) = ("remastered/fr/al.2dd/FR_al_2dd1.png", "own.png");
        let (got, _) = build("fr/al.2dd", &[&[("fr/al.2dd", "al.2dd"), (fr, own)]]);
        assert_eq!(got, [kept.clone(), row("US_al_2dd1.png", 16, "own")]);

        // `-0` counts in Panacea's order, but the image is the same file's `1`.
        let (got, _) = build("fr/al.2dd", &[&[("remastered/fr/al.2dd/-0.png", al1)]]);
        assert_eq!(got, [row("FR_al_2dd0.png", 0, "fr/al.2dd FR_al_2dd0.png"), row("FR_al_2dd1.png", 16, "al.2dd US_al_2dd1.png")]);

        // Sounds have slashes in their names. Copying one onto itself changes nothing.
        let (w, x) = ("remastered/obj/W.a.us/se/obj/se500", "remastered/obj/X.a.us/se/obj/se500");
        let texture = row("-0.dds", 0, "obj/W.a.us -0.dds");
        let (got, _) = build("obj/W.a.us", &[&[(w, w)]]);
        assert_eq!(got, [texture.clone(), row("se/obj/se500", -1, "obj/W.a.us se/obj/se500")]);
        let (got, _) = build("obj/W.a.us", &[&[(w, x)]]);
        assert_eq!(got, [texture, row("se/obj/se500", -1, "obj/X.a.us se/obj/se500")]);

        // Sources that don't exist are reported, and a lower mod's image still applies.
        let (got, log) = build("al.2dd", &[&[(al1, tr1)], &[(al1, "remastered/tr.2dd/US_tr_2dd9.png")]]);
        assert_eq!(got[1].2, "tr.2dd US_tr_2dd1.png");
        assert!(log.contains("tr.2dd has no HD asset US_tr_2dd9.png"), "{log}");
        let (got, log) = build("al.2dd", &[&[(al1, "remastered/zz.2dd/US_zz_2dd1.png")]]);
        assert!(got.is_empty() && log.contains("1 of them use files this release of the game does not have"), "{log}");
        fs::remove_dir_all(&root).unwrap();
    }
}
