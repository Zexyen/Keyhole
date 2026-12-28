//! KH2 BAR containers: packing, 3-way merging, and keeping HD textures attached when a mod moves data around.
use crate::pkg::{align16, i32_at};

const LIST: u16 = 2;
const RAW_TEXTURE: u16 = 7;
/// Set in the game's tables on every texture except those inside effects.
const PIXELS: i32 = 0x2000_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Entry<'a> {
    pub kind: u16,
    pub dup: u16,
    pub name: [u8; 4],
    pub off: usize,
    pub data: &'a [u8],
}

/// The type number behind the names recipes use.
pub fn kind(name: &str) -> Option<u16> {
    const NAMES: &[(&str, u16)] = &[
        ("dummy", 0),
        ("binary", 1),
        ("list", 2),
        ("bdx", 3),
        ("model", 4),
        ("meshocclusion", 5),
        ("drawoctaltree", 5),
        ("mapcollision", 6),
        ("collisionoctaltree", 6),
        ("modeltexture", 7),
        ("dpx", 8),
        ("motion", 9),
        ("tim2", 10),
        ("cameraoctaltree", 11),
        ("areadataspawn", 12),
        ("areadatascript", 13),
        ("fogcolor", 14),
        ("coloroctaltree", 15),
        ("motiontriggers", 16),
        ("anb", 17),
        ("pax", 18),
        ("mapcollision2", 19),
        ("motionset", 20),
        ("bgobjplacement", 21),
        ("event", 22),
        ("modelcollision", 23),
        ("imgd", 24),
        ("seqd", 25),
        ("layout", 28),
        ("imgz", 29),
        ("animationmap", 30),
        ("seb", 31),
        ("wd", 32),
        ("iopvoice", 34),
        ("rawbitmap", 36),
        ("memorycard", 37),
        ("wrappedcollisiondata", 38),
        ("minigame", 42),
        ("jimidata", 43),
        ("progress", 44),
        ("synthesis", 45),
        ("barunknown", 46),
        ("vibration", 47),
        ("vag", 48),
    ];
    let name = name.to_lowercase();
    let known = NAMES.iter().find(|n| n.0 == name).map(|n| n.1);
    known.or_else(|| name.strip_prefix("unknown").unwrap_or(&name).parse().ok())
}

fn u32_at(d: &[u8], o: usize) -> Option<usize> {
    i32_at(d, o).map(|v| v as u32 as usize)
}

pub fn parse(d: &[u8]) -> Option<Vec<Entry<'_>>> {
    if d.get(..4)? != b"BAR\x01" {
        return None;
    }
    let n = u32_at(d, 4)?;
    let table = d.get(16..n.checked_mul(16)?.checked_add(16)?)?;
    table
        .chunks_exact(16)
        .map(|e| {
            let (off, len) = (u32_at(e, 8)?, u32_at(e, 12)?);
            // An entry overlapping its own table could contain itself and recurse forever.
            if len > 0 && off < 16 + n * 16 {
                return None;
            }
            Some(Entry {
                kind: u16::from_le_bytes([e[0], e[1]]),
                dup: u16::from_le_bytes([e[2], e[3]]),
                name: e[4..8].try_into().unwrap(),
                off,
                data: d.get(off..off.checked_add(len)?)?,
            })
        })
        .collect()
}

/// The entry with the same type and name, counting repeats, as entry `i` of `from`.
fn counterpart(from: &[Entry], i: usize, to: &[Entry]) -> Option<usize> {
    let same = |e: &&Entry| e.kind == from[i].kind && e.name == from[i].name;
    let nth = from[..i].iter().filter(same).count();
    to.iter().enumerate().filter(|(_, e)| same(&e)).nth(nth).map(|(k, _)| k)
}

/// Applies the changes `theirs` makes to `base` on top of `ours`. `theirs` wins real conflicts.
/// None means the containers can't be merged and the caller should use `theirs` whole.
pub fn merge(base: &[u8], ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    let (b, o, t) = (parse(base)?, parse(ours)?, parse(theirs)?);
    // Aliased entries share bytes, and rebuilding would silently split them.
    if b.iter().chain(&o).chain(&t).any(|e| e.dup != 0) {
        return None;
    }
    let mut out: Vec<(Entry, Vec<u8>)> = o.iter().map(|e| (*e, e.data.to_vec())).collect();
    for (i, e) in t.iter().enumerate() {
        let old = counterpart(&t, i, &b).map(|k| b[k].data);
        if old == Some(e.data) {
            continue;
        }
        match (counterpart(&t, i, &o), old) {
            (Some(k), Some(old)) => {
                out[k].1 = if o[k].data == old {
                    e.data.to_vec()
                } else {
                    merge(old, o[k].data, e.data)
                        .or_else(|| merge_list(e.kind, old, o[k].data, e.data))
                        .unwrap_or_else(|| e.data.to_vec())
                }
            }
            (Some(k), None) => out[k].1 = e.data.to_vec(),
            (None, _) => out.push((*e, e.data.to_vec())),
        }
    }
    Some(pack(ours, &out))
}

/// Writes `entries`, which come from the container `file`, with new contents.
pub fn pack(file: &[u8], entries: &[(Entry, Vec<u8>)]) -> Vec<u8> {
    let out = entries;
    let count = parse(file).map_or(0, |o| o.len());
    if out.len() == count && out.iter().all(|(e, d)| e.data.len() == d.len()) {
        let mut file = file.to_vec();
        // Entries marked as duplicates point at another entry's bytes, so the real one goes last.
        for (e, d) in out.iter().filter(|e| e.0.dup != 0).chain(out.iter().filter(|e| e.0.dup == 0)) {
            file[e.off..e.off + d.len()].copy_from_slice(d);
        }
        return file;
    }
    // A duplicate keeps sharing the bytes of the entry it pointed at.
    let shared = |i: usize| {
        let e = &out[i].0;
        (e.dup != 0).then(|| out.iter().position(|(o, _)| o.dup == 0 && o.off == e.off)).flatten()
    };
    let mut file = file[..16].to_vec();
    file[4..8].copy_from_slice(&(out.len() as u32).to_le_bytes());
    let mut end = 16 + out.len() * 16;
    let places: Vec<usize> = (0..out.len())
        .map(|i| {
            let at = end;
            end += if shared(i).is_none() { align16(out[i].1.len()) } else { 0 };
            at
        })
        .collect();
    for (i, (e, _)) in out.iter().enumerate() {
        let i = shared(i).unwrap_or(i);
        file.extend(e.kind.to_le_bytes());
        file.extend(e.dup.to_le_bytes());
        file.extend(e.name);
        file.extend((places[i] as u32).to_le_bytes());
        file.extend((out[i].1.len() as u32).to_le_bytes());
    }
    for (_, (_, d)) in out.iter().enumerate().filter(|(i, _)| shared(*i).is_none()) {
        file.extend(d);
        file.resize(align16(file.len()), 0);
    }
    file
}

/// Stat tables of unchanged size merge word by word.
/// shortcut: two mods editing the same 4 bytes conflict, add per-table schemas if that bites.
fn merge_list(kind: u16, base: &[u8], ours: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    if kind != LIST || base.len() != ours.len() || base.len() != theirs.len() {
        return None;
    }
    let mut out = ours.to_vec();
    for ((o, b), t) in out.chunks_mut(4).zip(base.chunks(4)).zip(theirs.chunks(4)) {
        if b != t {
            o.copy_from_slice(t);
        }
    }
    Some(out)
}

/// Where the PS2 pixels at `at` in `old` ended up in `new`. None if the mod changed or removed them.
pub fn relocate(old: &[u8], new: &[u8], at: usize) -> Option<usize> {
    if old == new {
        return Some(at);
    }
    if let (Some(o), Some(n)) = (parse(old), parse(new)) {
        let i = o.iter().position(|e| (e.off..e.off + e.data.len()).contains(&at))?;
        // Some mods rename an entry but leave it in place.
        let same_place = || (o.len() == n.len() && o[i].kind == n[i].kind).then_some(i);
        let k = counterpart(&o, i, &n).or_else(same_place)?;
        return Some(n[k].off + relocate(o[i].data, n[k].data, at - o[i].off)?);
    }
    let sig = &old.get(at..)?[..1024.min(old.len() - at)];
    if new.get(at..at + sig.len()) == Some(sig) {
        return Some(at);
    }
    // Flat colour matches anywhere, so it can't identify a texture.
    if sig.len() < 1024 || sig.iter().all(|b| *b == sig[0]) {
        return None;
    }
    new.windows(sig.len()).position(|w| w == sig)
}

/// Every texture in `d` in file order, as the offset plus flags the game's HD table uses.
pub fn textures(d: &[u8]) -> Vec<i32> {
    let mut out = Vec::new();
    collect(d, 0, &mut out);
    out
}

fn collect(d: &[u8], base: usize, out: &mut Vec<i32>) {
    if let Some(entries) = parse(d) {
        for e in entries.iter().filter(|e| e.dup == 0) {
            match raw_textures(e.data).filter(|_| e.kind == RAW_TEXTURE) {
                Some(t) => out.extend(t.iter().map(|o| (o + base + e.off) as i32 | PIXELS)),
                None => collect(e.data, base + e.off, out),
            }
        }
    } else if d.starts_with(b"IMGD") {
        out.extend(u32_at(d, 8).map(|o| (o + base) as i32 | PIXELS));
    } else if d.starts_with(b"IMGZ") {
        for i in 0..u32_at(d, 12).unwrap_or(0) {
            let Some(at) = u32_at(d, 16 + i * 8) else { break };
            out.extend(u32_at(d, at + 8).map(|o| (o + at + base) as i32 | PIXELS));
        }
    } else {
        out.extend(effect_textures(d).unwrap_or_default().iter().map(|o| (o + base) as i32));
    }
}

/// A PAX holds effect packs, and each pack lists its effects, then its textures.
fn effect_textures(d: &[u8]) -> Option<Vec<usize>> {
    const PACK: usize = 0x96;
    let mut packs = Vec::new();
    if d.starts_with(b"PAX_") {
        let group = u32_at(d, 12)?;
        for i in 0..u32_at(d, group + 12)? {
            let pack = group + u32_at(d, group + 16 + i * 32)?;
            if !packs.contains(&pack) {
                packs.push(pack);
            }
        }
    } else {
        packs.push(0);
    }
    let mut out = Vec::new();
    for pack in packs {
        if u32_at(d, pack)? != PACK {
            return None;
        }
        let list = pack + 8 + u32_at(d, pack + 4)? * 4;
        for i in 0..u32_at(d, list)? {
            out.push(pack + u32_at(d, list + 4 + i * 4)? + 0x20);
        }
    }
    Some(out)
}

fn raw_textures(d: &[u8]) -> Option<Vec<usize>> {
    if u32_at(d, 0)? != 0 {
        return None;
    }
    let (count, order, transfers, palette) = (u32_at(d, 12)?, u32_at(d, 16)?, u32_at(d, 20)?, u32_at(d, 32)?);
    let sprites: Vec<(usize, usize)> = d
        .get(palette..)?
        .windows(4)
        .enumerate()
        .filter(|(_, w)| w == b"TEXA")
        .filter_map(|(i, _)| {
            let at = palette + i;
            let target = u16::from_le_bytes(d.get(at + 10..at + 12)?.try_into().ok()?);
            Some((target as usize, at + 8 + u32_at(d, at + 40)?))
        })
        .collect();
    let mut out = Vec::new();
    for i in 0..count {
        let transfer = *d.get(order.checked_add(i)?)? as usize + 1;
        // The 0x10 step per material is in the game's own tables.
        out.push(u32_at(d, transfers.checked_add(transfer * 0x90 + 116)?)? + i * 0x10);
        out.extend(sprites.iter().filter(|s| s.0 == i).map(|s| s.1));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(entries: &[(u16, &[u8; 4], &[u8])]) -> Vec<u8> {
        let mut f = b"BAR\x01".to_vec();
        f.extend((entries.len() as u32).to_le_bytes());
        f.extend([0; 8]);
        let mut off = 16 + entries.len() * 16;
        for (k, n, d) in entries {
            f.extend(k.to_le_bytes());
            f.extend([0; 2]);
            f.extend(*n);
            f.extend((off as u32).to_le_bytes());
            f.extend((d.len() as u32).to_le_bytes());
            off += align16(d.len());
        }
        for (_, _, d) in entries {
            f.extend(*d);
            f.resize(align16(f.len()), 0);
        }
        f
    }

    #[test]
    fn merges_different_entries_and_different_rows() {
        let base = bar(&[(2, b"lvup", &[0; 12]), (3, b"scrp", b"old")]);
        let mut a = [0; 12];
        a[0] = 1;
        let mut b = [0; 12];
        b[8] = 2;
        let ours = bar(&[(2, b"lvup", &a), (3, b"scrp", b"old")]);
        let theirs = bar(&[(2, b"lvup", &b), (3, b"scrp", b"longer script than before"), (2, b"new_", b"x")]);
        let mut both = a;
        both[8] = 2;
        let want = bar(&[(2, b"lvup", &both), (3, b"scrp", b"longer script than before"), (2, b"new_", b"x")]);
        assert_eq!(merge(&base, &ours, &theirs).unwrap(), want);
        assert_eq!(merge(b"nope", &ours, &theirs), None);
    }

    #[test]
    fn follows_pixels_when_an_earlier_entry_grows() {
        let pixels: Vec<u8> = (0..2048).map(|i| (i / 7) as u8).collect();
        let old = bar(&[(4, b"modl", &[1; 16]), (7, b"tim_", &pixels)]);
        let new = bar(&[(4, b"modl", &[1; 64]), (7, b"tim_", &pixels)]);
        assert_eq!(relocate(&old, &new, 0x40 + 32), Some(0x70 + 32));
        let gone = bar(&[(7, b"tim_", &[9; 2048])]);
        assert_eq!(relocate(&old, &gone, 0x40 + 32), None);
    }

    #[test]
    fn hostile_bar_does_not_panic() {
        let mut f = bar(&[(7, b"tim_", &[0xff; 64])]);
        assert!(textures(&f).is_empty());
        f[24..28].copy_from_slice(&0u32.to_le_bytes());
        assert!(parse(&f).is_none());
        f[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&f).is_none());
    }
}
