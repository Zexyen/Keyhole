use crate::{cutscenes, intro, plugins};
use crate::vfs::Vfs;
use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> *mut u8;
    fn LoadLibraryA(name: *const c_char) -> *mut u8;
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut u8;
    fn GetProcAddress(module: *mut u8, name: *const c_char) -> *const c_void;
    fn GetSystemDirectoryA(buf: *mut u8, len: u32) -> u32;
    fn VirtualProtect(at: *mut c_void, len: usize, new: u32, old: *mut u32) -> i32;
}

type Open = unsafe extern "C" fn(*const c_char, i32, i32, i32, *mut i32, i32) -> i32;
type Close = unsafe extern "C" fn(i32) -> i32;
type Seek = unsafe extern "C" fn(i32, i64, i32) -> i64;
type Read = unsafe extern "C" fn(i32, *mut u8, u32) -> i32;

struct Real {
    open: Open,
    close: Close,
    seek: Seek,
    read: Read,
}
static REAL: OnceLock<Real> = OnceLock::new();
static VFS: OnceLock<Vfs> = OnceLock::new();

unsafe extern "C" fn open(path: *const c_char, flags: i32, share: i32, mode: i32, fd: *mut i32, secure: i32) -> i32 {
    unsafe {
        let err = (REAL.get().unwrap().open)(path, flags, share, mode, fd, secure);
        if err == 0 && let Ok(p) = CStr::from_ptr(path).to_str() {
            VFS.get().unwrap().opened(*fd, Path::new(p));
        }
        err
    }
}
unsafe extern "C" fn close(fd: i32) -> i32 {
    VFS.get().unwrap().closed(fd);
    unsafe { (REAL.get().unwrap().close)(fd) }
}
unsafe extern "C" fn seek(fd: i32, off: i64, whence: i32) -> i64 {
    VFS.get().unwrap().seek(fd, off, whence, || unsafe { (REAL.get().unwrap().seek)(fd, off, whence) })
}
unsafe extern "C" fn read(fd: i32, buf: *mut u8, len: u32) -> i32 {
    let real = |b: *mut u8| unsafe { (REAL.get().unwrap().read)(fd, b, len) };
    if buf.is_null() || len > i32::MAX as u32 {
        return real(buf);
    }
    let slice = unsafe { std::slice::from_raw_parts_mut(buf, len as usize) };
    VFS.get().unwrap().read(fd, slice, |b| real(b.as_mut_ptr()))
}

/// Finds `name` in the main module's import table.
unsafe fn import(base: *mut u8, name: &CStr) -> Option<*mut *const c_void> {
    unsafe {
        let u32_at = |o: usize| base.add(o).cast::<u32>().read_unaligned() as usize;
        let mut desc = u32_at(u32_at(0x3c) + 0x90);
        while desc != 0 && u32_at(desc + 12) != 0 {
            let (names, table) = (u32_at(desc), u32_at(desc + 16));
            for i in 0.. {
                let entry = base.add(names + i * 8).cast::<u64>().read_unaligned();
                if names == 0 || entry == 0 {
                    break;
                }
                // The top bit marks an import by ordinal, which has no name.
                if entry >> 63 == 0 && CStr::from_ptr(base.add(entry as usize + 2).cast()) == name {
                    return Some(base.add(table + i * 8).cast());
                }
            }
            desc += 20;
        }
        None
    }
}

type Init = unsafe extern "C" fn(*const u16);
type OnFrame = unsafe extern "C" fn();
type GameFrame = unsafe extern "C" fn(*mut c_void) -> i32;
static FRAME: OnceLock<(GameFrame, Vec<OnFrame>)> = OnceLock::new();

unsafe extern "C" fn frame(app: *mut c_void) -> i32 {
    let (game, mods) = FRAME.get().unwrap();
    unsafe {
        mods.iter().for_each(|f| f());
        game(app)
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

unsafe fn load(dll: &Path, log: &dyn Fn(&str)) -> Option<*mut u8> {
    // 8 is LOAD_WITH_ALTERED_SEARCH_PATH: a plugin finds the DLLs it needs next to it.
    let module = unsafe { LoadLibraryExW(wide(dll).as_ptr(), std::ptr::null_mut(), 8) };
    if module.is_null() {
        log(&format!("{} did not load: {}", dll.display(), io::Error::last_os_error()));
        return None;
    }
    log(&format!("loaded {}", dll.display()));
    Some(module)
}

/// Starts LuaBackend and the plugins of mods, in the order and at the time Panacea does.
unsafe fn start_plugins(base: *mut u8, root: &Path, game: &str, log: &dyn Fn(&str)) {
    let dir = root.join("keyhole").join(game);
    if let Err(e) = plugins::stage(&root.join("mods"), game, &dir, log) {
        return log(&format!("no plugins or scripts loaded: {e}"));
    }
    let files = |sub: &str, ext: &str| {
        let entries = std::fs::read_dir(dir.join(sub)).into_iter().flatten().filter_map(|e| Some(e.ok()?.path()));
        let mut found: Vec<_> = entries.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))).collect();
        found.sort();
        found
    };
    let (lua, toml) = (root.join("LuaBackend.dll"), root.join("LuaBackend.toml"));
    if !files("scripts", "lua").is_empty() {
        let add = || {
            let old = std::fs::read_to_string(&toml)?;
            let new = plugins::add_scripts(&old, game, &dir.join("scripts")).ok_or(io::ErrorKind::InvalidData)?;
            if new != old {
                std::fs::write(toml.with_extension("new"), new)?;
                std::fs::rename(toml.with_extension("new"), &toml)?;
            }
            io::Result::Ok(())
        };
        if !lua.is_file() {
            log("the mods have Lua scripts, but LuaBackend.dll is not in the game folder");
        } else if let Err(e) = add() {
            log(&format!("add {} to LuaBackend.toml by hand: {e}", dir.join("scripts").display()));
        }
    }
    unsafe {
        if lua.is_file() {
            load(&lua, log);
        }
        let dlls = files("dll", "dll");
        if dlls.is_empty() {
            return;
        }
        let int = |o: usize| base.add(o).cast::<u32>().read_unaligned() as usize;
        let pe = int(0x3c);
        // Panacea leaves the game's code and constants writable, so plugins may count on it.
        for s in (0..int(pe + 4) >> 16).map(|i| pe + 24 + (int(pe + 20) & 0xffff) + i * 40) {
            // The section flags for executable and writable, then PAGE_EXECUTE_WRITECOPY and PAGE_WRITECOPY.
            let (flags, mut old) = (int(s + 36), 0);
            if flags >> 31 == 0 {
                let new = if flags & 0x2000_0000 != 0 { 0x80 } else { 0x08 };
                VirtualProtect(base.add(int(s + 12)).cast(), int(s + 8), new, &mut old);
            }
        }
        let modules: Vec<_> = dlls.iter().filter_map(|p| load(p, log)).collect();
        let find = |name: &CStr| {
            let found = modules.iter().map(|m| GetProcAddress(*m, name.as_ptr()));
            found.filter(|f| !f.is_null()).collect::<Vec<_>>()
        };
        for f in find(c"OnInit") {
            std::mem::transmute::<*const c_void, Init>(f)(wide(&dir).as_ptr());
        }
        let on_frame = find(c"OnFrame");
        if on_frame.is_empty() {
            return;
        }
        let image = std::slice::from_raw_parts(base, int(pe + 80));
        let Some(slot) = plugins::frame_slot(image, base as u64) else {
            return log("plugins won't run every frame: this version of the game is not supported");
        };
        let slot = base.add(slot).cast::<GameFrame>();
        let on_frame = on_frame.into_iter().map(|f| std::mem::transmute::<*const c_void, OnFrame>(f)).collect();
        let _ = FRAME.set((*slot, on_frame));
        *slot = frame;
    }
}

/// Before the plugins, as those may change the same code and this only knows the original.
unsafe fn change(base: *mut u8, changes: &[intro::Change], what: &str, log: &dyn Fn(&str)) {
    unsafe {
        let pe = base.add(0x3c).cast::<u32>().read_unaligned() as usize;
        let size = base.add(pe + 80).cast::<u32>().read_unaligned() as usize;
        let Some(changes) = intro::find(std::slice::from_raw_parts(base, size), changes) else {
            return log(&format!("{what}: no, this version of the game is not supported"));
        };
        for (at, new) in changes {
            let (at, mut old) = (base.add(at), 0);
            VirtualProtect(at.cast(), new.len(), 0x40, &mut old);
            at.copy_from_nonoverlapping(new.as_ptr(), new.len());
            VirtualProtect(at.cast(), new.len(), old, &mut old);
        }
        log(&format!("{what}: yes"));
    }
}

unsafe fn install() -> Option<()> {
    unsafe {
        let base = GetModuleHandleA(std::ptr::null());
        let slots = [c"_sopen_dispatch", c"_close", c"_lseeki64", c"_read"].map(|n| import(base, n));
        let [o, c, s, r] = slots;
        let (o, c, s, r) = (o?, c?, s?, r?);
        let exe = std::env::current_exe().ok()?;
        let root = exe.parent()?;
        let file = File::create(root.join("keyhole.log")).ok().map(Mutex::new);
        let log: &'static (dyn Fn(&str) + Send + Sync) = Box::leak(Box::new(move |m: &str| {
            if let Some(f) = &file {
                let _ = writeln!(f.lock().unwrap(), "{m}");
            }
        }));
        log(&format!("hooked {}", exe.display()));
        let _ = VFS.set(Vfs::new(root.join("mods"), Box::new(log)));
        let _ = REAL.set(Real {
            open: std::mem::transmute::<*const c_void, Open>(*o),
            close: std::mem::transmute::<*const c_void, Close>(*c),
            seek: std::mem::transmute::<*const c_void, Seek>(*s),
            read: std::mem::transmute::<*const c_void, Read>(*r),
        });
        let hooks = [
            (o, open as *const c_void),
            (c, close as *const c_void),
            (s, seek as *const c_void),
            (r, read as *const c_void),
        ];
        for (at, hook) in hooks {
            let mut old = 0;
            VirtualProtect(at.cast(), 8, 4, &mut old);
            *at = hook;
            VirtualProtect(at.cast(), 8, old, &mut old);
        }
        if let Some(game) = plugins::game(&exe) {
            if plugins::is_on(root, plugins::SKIP_INTROS) {
                change(base, intro::changes(game), "skip the intro", log);
            }
            if plugins::is_on(root, plugins::CUTSCENES) {
                change(base, cutscenes::changes(game), "cutscenes at 60 FPS", log);
            }
            start_plugins(base, root, game, log);
        }
        Some(())
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(_module: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == 1 {
        // If the imports are missing this isn't a supported game, so stay a plain proxy.
        unsafe { install() };
    }
    1
}

#[unsafe(no_mangle)]
unsafe extern "system" fn DirectInput8Create(
    instance: *mut c_void,
    version: u32,
    iid: *const c_void,
    out: *mut *mut c_void,
    outer: *mut c_void,
) -> i32 {
    type Create = unsafe extern "system" fn(*mut c_void, u32, *const c_void, *mut *mut c_void, *mut c_void) -> i32;
    unsafe {
        let mut path = [0u8; 300];
        let n = GetSystemDirectoryA(path.as_mut_ptr(), 260) as usize;
        path[n..n + 12].copy_from_slice(b"\\dinput8.dll");
        let dll = LoadLibraryA(path.as_ptr().cast());
        let create = if dll.is_null() { dll.cast() } else { GetProcAddress(dll, c"DirectInput8Create".as_ptr()) };
        if create.is_null() {
            return 0x8007_007eu32 as i32;
        }
        std::mem::transmute::<*const c_void, Create>(create)(instance, version, iid, out, outer)
    }
}
