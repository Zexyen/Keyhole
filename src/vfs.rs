//! The view of the archives the game gets: real bytes, plus modded entries past the end of the .pkg.
use crate::overlay::{Overlay, list_dir};
use crate::pkg::{Archives, HED_ENTRY, Hash, belongs_to, write_entry};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::{fs, io};

/// Modded entry N lives at BASE + N * 4 GiB, far past any real archive.
const BASE: i64 = 1 << 40;
const SPAN: i64 = 1 << 32;

enum Handle {
    Hed { data: Vec<u8>, pos: i64 },
    /// `None` while the game is reading real archive bytes.
    Pkg(Option<Cursor>),
}

struct Cursor {
    slot: usize,
    pos: i64,
    data: Arc<Vec<u8>>,
}

pub struct Vfs {
    mods: PathBuf,
    log: Box<dyn Fn(&str) + Send + Sync>,
    overlay: OnceLock<Option<Overlay>>,
    handles: Mutex<HashMap<i32, Handle>>,
}

impl Vfs {
    pub fn new(mods: PathBuf, log: Box<dyn Fn(&str) + Send + Sync>) -> Self {
        Self { mods, log, overlay: OnceLock::new(), handles: Default::default() }
    }

    fn overlay(&self) -> Option<&Overlay> {
        self.overlay.get().and_then(|o| o.as_ref())
    }

    fn load(&self, dt: &Path, game: &str) -> Option<Overlay> {
        let mods = list_dir(&self.mods, game);
        let loaded = Archives::open(dt, game).and_then(|a| Overlay::load(a, &mods, game, &*self.log));
        match loaded {
            Ok(o) => {
                (self.log)(&format!("{game}: {} original files, {} overridden", o.archives.len(), o.slots.len()));
                Some(o)
            }
            Err(e) => {
                (self.log)(&format!("no mods loaded from {}: {e}", mods.display()));
                None
            }
        }
    }

    /// Call after the game opens `path` as `fd`.
    pub fn opened(&self, fd: i32, path: &Path) {
        let handle = self.classify(path);
        let mut handles = self.handles.lock().unwrap();
        match handle {
            Some(h) => handles.insert(fd, h),
            None => handles.remove(&fd),
        };
    }

    fn classify(&self, path: &Path) -> Option<Handle> {
        let ext = path.extension()?.to_ascii_lowercase();
        let dt = path.parent()?;
        if !dt.file_name()?.eq_ignore_ascii_case("dt") {
            return None;
        }
        let stem = path.file_stem()?.to_string_lossy().to_lowercase();
        let game = stem.split('_').next()?;
        if ext == "hed" {
            let overlay = self.overlay.get_or_init(|| self.load(dt, game)).as_ref()?;
            let is_first = !stem.contains('_') || stem.ends_with("_first");
            return match patch_hed(fs::read(path), overlay, is_first) {
                Ok(data) => Some(Handle::Hed { data, pos: 0 }),
                Err(e) => {
                    (self.log)(&format!("{} left unmodded: {e}", path.display()));
                    None
                }
            };
        }
        (ext == "pkg" && belongs_to(path, game) && self.overlay().is_some()).then_some(Handle::Pkg(None))
    }

    pub fn closed(&self, fd: i32) {
        self.handles.lock().unwrap().remove(&fd);
    }

    pub fn seek(&self, fd: i32, off: i64, whence: i32, real: impl FnOnce() -> i64) -> i64 {
        let mut handles = self.handles.lock().unwrap();
        let (cur, end) = match handles.get(&fd) {
            None => {
                drop(handles);
                return real();
            }
            Some(Handle::Hed { data, pos }) => (*pos, data.len() as i64),
            Some(Handle::Pkg(Some(c))) => (c.pos + BASE + c.slot as i64 * SPAN, 0),
            Some(Handle::Pkg(None)) => (0, 0),
        };
        let virtual_cur = cur >= BASE;
        let target = match whence {
            0 => off,
            1 => cur + off,
            _ => end + off,
        };
        if let Some(Handle::Hed { pos, .. }) = handles.get_mut(&fd) {
            if target < 0 {
                return -1;
            }
            *pos = target;
            return target;
        }
        if !(whence == 0 && off >= BASE || whence == 1 && virtual_cur) {
            handles.insert(fd, Handle::Pkg(None));
            drop(handles);
            return real();
        }
        let (slot, pos) = (((target - BASE) / SPAN) as usize, (target - BASE) % SPAN);
        // Landing on an entry's header starts a fresh load, so edited mod files are picked up in game.
        if pos != 0
            && let Some(Handle::Pkg(Some(c))) = handles.get_mut(&fd)
            && c.slot == slot
        {
            c.pos = pos;
            return target;
        }
        // Building can take a while. Other threads stream audio through these hooks meanwhile.
        drop(handles);
        let data = Arc::new(self.build(slot));
        self.handles.lock().unwrap().insert(fd, Handle::Pkg(Some(Cursor { slot, pos, data })));
        target
    }

    fn build(&self, slot: usize) -> Vec<u8> {
        let Some((o, s)) = self.overlay().and_then(|o| Some((o, o.slots.get(slot)?))) else {
            return vec![0; 16];
        };
        let built = o.build(s, &*self.log).inspect(|b| (self.log)(&format!("load {} ({} bytes)", s.path, b.len())));
        built
            .or_else(|e| {
                (self.log)(&format!("{}: {e}, using the original", s.path));
                let orig = o.archives.read(&s.hash)?.ok_or(io::ErrorKind::NotFound)?;
                write_entry(&orig)
            })
            .unwrap_or_else(|_| vec![0; 16])
    }

    pub fn read(&self, fd: i32, buf: &mut [u8], real: impl FnOnce(&mut [u8]) -> i32) -> i32 {
        let mut handles = self.handles.lock().unwrap();
        let (data, pos): (&[u8], &mut i64) = match handles.get_mut(&fd) {
            Some(Handle::Hed { data, pos }) => (data, pos),
            Some(Handle::Pkg(Some(c))) => (&c.data, &mut c.pos),
            _ => {
                drop(handles);
                return real(buf);
            }
        };
        let rest = data.get(*pos as usize..).unwrap_or(&[]);
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        *pos += n as i64;
        n as i32
    }
}

fn patch_hed(hed: io::Result<Vec<u8>>, o: &Overlay, add_new: bool) -> io::Result<Vec<u8>> {
    let mut hed = hed?;
    let slots: HashMap<Hash, usize> = o.slots.iter().enumerate().map(|(i, s)| (s.hash, i)).collect();
    let offset = |i: usize| (BASE + i as i64 * SPAN).to_le_bytes();
    for e in hed.chunks_exact_mut(HED_ENTRY) {
        if let Some(i) = slots.get(&e[..16]) {
            e[16..24].copy_from_slice(&offset(*i));
        }
    }
    if add_new {
        for (i, s) in o.slots.iter().enumerate().filter(|(_, s)| s.is_new) {
            // Unreadable now means the game can't load it either. The rest should still work.
            let Ok(size) = o.new_size(s) else { continue };
            hed.extend(s.hash);
            hed.extend(offset(i));
            hed.extend(size.to_le_bytes());
            hed.extend(size.to_le_bytes());
        }
    }
    Ok(hed)
}
