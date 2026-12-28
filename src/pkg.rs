//! Reads single files out of the game's .hed/.pkg archives. Never writes to them.
use crate::games::GAMES;
use md5::{Digest, Md5};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub type Hash = [u8; 16];
pub const HED_ENTRY: usize = 32;

pub fn hash(path: &str) -> Hash {
    Md5::digest(path.as_bytes()).into()
}
pub fn i32_at(d: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?))
}
pub fn align16(n: usize) -> usize {
    (n + 15) & !15
}
pub fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

/// `MasterKey` in OpenKH's `EgsEncryption.cs`.
static SBOX: [u8; 256] = include!("sbox.in");

/// The game expands a 16-byte header into an AES-128 key schedule, but its rounds only do AddRoundKey,
/// so the whole cipher collapses to XOR with all 11 round keys folded together.
fn pad(header: &[u8; 16]) -> [u8; 16] {
    const RCON: [u8; 10] = [1, 2, 4, 8, 16, 32, 64, 128, 0x1b, 0x36];
    let mut w = [[0u8; 4]; 44];
    for i in 0..16 {
        w[i / 4][i % 4] = if header[i] == 0 { i as u8 } else { header[i] };
    }
    for i in 4..44 {
        let mut t = w[i - 1];
        if i % 4 == 0 {
            t = [t[1], t[2], t[3], t[0]].map(|b| SBOX[b as usize]);
            t[0] ^= RCON[i / 4 - 1];
        }
        for k in 0..4 {
            w[i][k] = w[i - 4][k] ^ t[k];
        }
    }
    let mut out = [0; 16];
    for i in 0..176 {
        out[i % 16] ^= w[i / 4][i % 4];
    }
    out
}

/// Symmetric: encrypts and decrypts. Only whole blocks in the first 0x100 bytes are touched.
pub fn crypt(data: &mut [u8], header: &[u8; 16]) {
    let p = pad(header);
    let n = data.len().min(0x100) & !15;
    for (i, b) in data[..n].iter_mut().enumerate() {
        *b ^= p[i % 16];
    }
}

/// An HD texture/sound attached to a file. `stored` is decrypted but still deflated when `packed`.
#[derive(Clone)]
pub struct Asset {
    pub name: String,
    pub target: i32,
    pub size: usize,
    pub packed: bool,
    pub stored: Vec<u8>,
}

impl Asset {
    pub fn unpack(&self) -> io::Result<Vec<u8>> {
        if self.packed { inflate(&self.stored, self.size) } else { Ok(self.stored.clone()) }
    }
}

pub struct Original {
    pub data: Vec<u8>,
    pub assets: Vec<Asset>,
    pub date: i32,
}

fn inflate(d: &[u8], size: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    // KH1 pads some assets to 16 bytes before it packs them.
    let padded = align16(size);
    flate2::read::ZlibDecoder::new(d).take(padded as u64 + 1).read_to_end(&mut out)?;
    if !(size..=padded).contains(&out.len()) {
        return Err(bad("inflated size mismatch"));
    }
    out.truncate(size);
    Ok(out)
}

/// Parses one entry, laid out as header, asset table, data, assets.
pub fn read_entry(f: &mut (impl Read + Seek), off: u64) -> io::Result<Original> {
    let end = f.seek(SeekFrom::End(0))?;
    f.seek(SeekFrom::Start(off))?;
    let mut hdr = [0u8; 16];
    f.read_exact(&mut hdr)?;
    let field = |i| i32_at(&hdr, i).unwrap();
    let mut take = |n: usize| -> io::Result<Vec<u8>> {
        if n as u64 > end {
            return Err(bad("size exceeds archive"));
        }
        let mut v = vec![0; n];
        f.read_exact(&mut v)?;
        Ok(v)
    };
    let to_len = |n: i32| usize::try_from(n).map_err(|_| bad("negative size"));
    let count = to_len(field(4))?;
    let table = take(count.checked_mul(48).ok_or_else(|| bad("asset count"))?)?;
    // Returns (bytes, packed) and consumes the padding the game assumes for stored blocks.
    let mut block = |size: usize, comp: i32| -> io::Result<(Vec<u8>, bool)> {
        let packed = comp > 0;
        let mut v = take(if packed { comp as usize } else { align16(size) })?;
        if !packed {
            v.truncate(size);
        }
        if comp != -2 && size >= 0x11 {
            crypt(&mut v, &hdr);
        }
        Ok((v, packed))
    };
    let size = to_len(field(0))?;
    let (raw, packed) = block(size, field(8))?;
    let data = if packed { inflate(&raw, size)? } else { raw };
    let mut assets = Vec::with_capacity(count);
    for t in table.chunks_exact(48) {
        let size = to_len(i32_at(t, 40).unwrap())?;
        let (stored, packed) = block(size, i32_at(t, 44).unwrap())?;
        let name = t[..32].split(|b| *b == 0).next().unwrap();
        assets.push(Asset {
            name: String::from_utf8_lossy(name).into_owned(),
            target: i32_at(t, 36).unwrap(),
            size,
            packed,
            stored,
        });
    }
    Ok(Original { data, assets, date: field(12) })
}

/// Serialises an entry the game will accept, with the main file stored raw (compressed size -2).
pub fn write_entry(o: &Original) -> io::Result<Vec<u8>> {
    let len = |n: usize| i32::try_from(n).map_err(|_| bad("file over 2 GiB"));
    let mut out = Vec::new();
    for v in [len(o.data.len())?, len(o.assets.len())?, -2, o.date] {
        out.extend(v.to_le_bytes());
    }
    let hdr: [u8; 16] = out[..16].try_into().unwrap();
    let mut body = o.data.clone();
    body.resize(align16(body.len()), 0);
    for a in &o.assets {
        let mut name = a.name.clone().into_bytes();
        if name.len() > 31 {
            return Err(bad("HD asset name over 31 bytes"));
        }
        name.resize(32, 0);
        out.extend(name);
        // The game overwrites this first field with the real offset as it loads the table.
        let comp = if a.packed { len(a.stored.len())? } else { -2 };
        for v in [0, a.target, len(a.size)?, comp] {
            out.extend(v.to_le_bytes());
        }
        let at = body.len();
        body.extend(&a.stored);
        if a.packed {
            crypt(&mut body[at..], &hdr);
        } else {
            body.resize(at + align16(a.stored.len()), 0);
        }
    }
    out.extend(body);
    Ok(out)
}

/// KH1's exe has the list as pairs of 16-bit numbers. Its first four are how to find it.
fn ps2_sizes(exe: &[u8]) -> Vec<[i32; 2]> {
    let start: Vec<u8> = [128u16, 128, 128, 256, 64, 128, 64, 256].iter().flat_map(|n| n.to_le_bytes()).collect();
    let list = exe.windows(start.len()).position(|w| w == start).and_then(|at| exe.get(at..at + 240 * 4));
    let pair = |p: &[u8]| [0, 2].map(|i| u16::from_le_bytes([p[i], p[i + 1]]) as i32);
    list.map_or(vec![], |l| l.chunks_exact(4).map(pair).collect())
}

/// Every file in one game's archives, first archive wins, the same way the game searches.
pub struct Archives {
    pub game: String,
    /// Height and width of every PS2 texture size KH1 has a number for. Empty for the other games.
    pub sizes: Vec<[i32; 2]>,
    pkgs: Vec<PathBuf>,
    index: HashMap<Hash, (usize, u64)>,
}

impl Archives {
    pub fn open(dt: &Path, game: &str) -> io::Result<Self> {
        let order = ["first", "second", "third", "fourth", "fifth", "sixth"];
        let mut heds: Vec<PathBuf> = fs::read_dir(dt)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "hed") && belongs_to(p, game))
            .collect();
        heds.sort_by_key(|p| {
            let s = p.file_stem().unwrap().to_string_lossy().into_owned();
            order.iter().position(|o| s.ends_with(o))
        });
        let mut index = HashMap::new();
        for (i, h) in heds.iter().enumerate() {
            for e in fs::read(h)?.chunks_exact(HED_ENTRY) {
                let off = u64::from_le_bytes(e[16..24].try_into().unwrap());
                index.entry(e[..16].try_into().unwrap()).or_insert((i, off));
            }
        }
        let sizes = if game == "kh1" { ps2_sizes(&fs::read(dt.join("../..").join(GAMES[0].exe)).unwrap_or_default()) } else { vec![] };
        Ok(Self { game: game.into(), sizes, pkgs: heds.iter().map(|h| h.with_extension("pkg")).collect(), index })
    }
    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    pub fn has(&self, h: &Hash) -> bool {
        self.index.contains_key(h)
    }
    pub fn read(&self, h: &Hash) -> io::Result<Option<Original>> {
        let Some(&(pkg, off)) = self.index.get(h) else { return Ok(None) };
        read_entry(&mut File::open(&self.pkgs[pkg])?, off).map(Some)
    }
}

/// `kh2_first.hed` belongs to `kh2`, `Recom.hed` to `recom`.
pub fn belongs_to(p: &Path, game: &str) -> bool {
    p.file_stem()
        .is_some_and(|s| s.to_string_lossy().split('_').next().unwrap().eq_ignore_ascii_case(game))
}
