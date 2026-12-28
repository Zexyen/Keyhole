//! Birth by Sleep's ARC containers, and the names of the files a Kingdom Hearts 1 room loads.
use super::Res;
use super::table::number;
use crate::pkg::{align16, i32_at};
use yaml_rust2::Yaml;

const KH1_NAMES: usize = 5;

pub struct Entry {
    pub name: [u8; 16],
    /// Not zero when this only points at a file somewhere else.
    pub link: u32,
    pub data: Vec<u8>,
}

/// The entries of an ARC, or none for a new one.
pub fn parse(d: &[u8]) -> Option<Vec<Entry>> {
    if d.is_empty() {
        return Some(vec![]);
    }
    if !d.starts_with(b"ARC\0") {
        return None;
    }
    let count = (i32_at(d, 4)? as u32 >> 16) as usize;
    let entry = |e: &[u8]| {
        let [link, off, len] = [0, 4, 8].map(|o| i32_at(e, o).unwrap() as u32);
        let data = if link == 0 { d.get(off as usize..off as usize + len as usize)? } else { &[] };
        Some(Entry { name: e[16..32].try_into().unwrap(), link, data: data.to_vec() })
    };
    d.get(16..16 + count * 32)?.chunks(32).map(entry).collect()
}

pub fn pack(entries: &[Entry]) -> Vec<u8> {
    let mut out = b"ARC\0\x01\0".to_vec();
    out.extend((entries.len() as u16).to_le_bytes());
    out.resize(16, 0);
    let mut at = 16 + entries.len() * 32;
    for e in entries {
        let place = if e.link == 0 { [0, at as u32, e.data.len() as u32, 0] } else { [e.link, 0, 0, 0] };
        out.extend(place.iter().flat_map(|v| v.to_le_bytes()));
        out.extend(e.name);
        at += align16(e.data.len());
    }
    for e in entries {
        out.extend(&e.data);
        out.resize(align16(out.len()), 0);
    }
    out
}

/// Changes names in place, by their number.
pub fn kh1_names(data: &[u8], yaml: &Yaml) -> Res<Vec<u8>> {
    let offset = |i: usize| i32_at(data, 4 + i * 4).map(|o| o as u32 as usize);
    let (Some(32), Some(start), Some(end)) = (i32_at(data, 0), offset(KH1_NAMES), offset(KH1_NAMES + 1)) else {
        return Err("the original is not a KH1 .ard file".into());
    };
    let mut out = data.to_vec();
    let names = out.get_mut(start..end).ok_or("damaged .ard file")?;
    let count = names.len() / 32;
    for (at, name) in yaml.as_hash().ok_or("expected numbers and names")? {
        let i = number(at).filter(|n| (0.0..count as f64).contains(n));
        let i = i.ok_or_else(|| format!("there is no name {at:?}, only 0 to {}", count as i64 - 1))? as usize;
        let name = super::scalar(name).filter(|n| !n.is_empty() && n.is_ascii() && n.len() < 32);
        let name = name.ok_or_else(|| format!("name {i} must be 1 to 31 plain characters"))?;
        names[i * 32..][..32].fill(0);
        names[i * 32..][..name.len()].copy_from_slice(name.as_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_the_rest_survive_a_change_of_size() {
        let entry = |name, link, data: &[u8]| Entry { name: [name; 16], link, data: data.to_vec() };
        let mut entries = vec![entry(1, 0, b"abc"), entry(2, 77, b""), entry(3, 0, b"xyz")];
        entries[0].data = vec![9; 17];
        let new = parse(&pack(&entries)).unwrap();
        let seen: Vec<_> = new.iter().map(|e| (e.name[0], e.link, &e.data[..])).collect();
        assert_eq!(seen, [(1, 0, &[9; 17][..]), (2, 77, b""), (3, 0, b"xyz")]);
        assert!(parse(b"ARC\0\x01\0\x05\0").is_none() && parse(b"BAR\x01").is_none());
    }

    #[test]
    fn kh1_names_change_in_place() {
        let mut ard = 32u32.to_le_bytes().to_vec();
        (0..33).for_each(|i| ard.extend(if i > KH1_NAMES { 200u32 } else { 136 }.to_le_bytes()));
        ard.extend([b'x'; 64]);
        let set = |yaml: &str| kh1_names(&ard, &crate::recipe::yaml::load(yaml).unwrap());
        let new = set("1: ab").unwrap();
        assert_eq!((&new[..168], &new[168..171], new.len()), (&ard[..168], &b"ab\0"[..], ard.len()));
        assert!(set("2: ab").is_err() && set("0: ''").is_err() && set(&format!("0: {}", "a".repeat(32))).is_err());
    }
}
