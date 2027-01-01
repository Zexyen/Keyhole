//! Where Windows and Steam keep what the menu needs.
use crate::collections::Collection;
use crate::settings::Config;
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, EnumDisplaySettingsW};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};

/// The settings of the Steam account that is playing.
pub fn config(collection: &Collection, game: &Path, screen: (i16, i16)) -> Option<Config> {
    let accounts = documents()?.join("My Games").join(collection.documents).join("Steam");
    let has_settings = |p: &PathBuf| p.join(collection.config).is_file();
    let mut found: Vec<_> = std::fs::read_dir(accounts).ok()?.filter_map(|e| Some(e.ok()?.path())).filter(has_settings).collect();
    if found.len() > 1 {
        // Guessing could change the settings of someone else who plays on this computer.
        let id = steam_id(game)?.to_string();
        found.retain(|p| p.ends_with(&id));
    }
    Config::open(found.pop()?.join(collection.config), game.into(), sizes(), screen)
}

fn documents() -> Option<PathBuf> {
    unsafe {
        let mut path = null_mut();
        let failed = SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut path) != 0;
        let text = (!failed).then(|| {
            let len = (0..).take_while(|i| *path.add(*i) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(path, len)).into()
        });
        CoTaskMemFree(path.cast());
        text
    }
}

/// Asks the DLL the games use themselves.
fn steam_id(game: &Path) -> Option<u64> {
    unsafe {
        let path: Vec<u16> = game.join("steam_api64.dll").as_os_str().encode_wide().chain([0]).collect();
        let dll = LoadLibraryW(path.as_ptr());
        if dll.is_null() {
            return None;
        }
        let find = |name: &std::ffi::CStr| GetProcAddress(dll, name.as_ptr().cast());
        let init: extern "C" fn() -> bool = std::mem::transmute(find(c"SteamAPI_Init")?);
        let user: extern "C" fn() -> *mut c_void = std::mem::transmute(find(c"SteamAPI_SteamUser_v023")?);
        let id: extern "C" fn(*mut c_void) -> u64 = std::mem::transmute(find(c"SteamAPI_ISteamUser_GetSteamID")?);
        let user = init().then(|| user()).filter(|u| !u.is_null())?;
        Some(id(user))
    }
}

/// Every size the screen can show, more than once if it has several refresh rates.
fn sizes() -> Vec<(i16, i16)> {
    let mode = |i| unsafe {
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..std::mem::zeroed() };
        (EnumDisplaySettingsW(null_mut(), i, &mut mode) != 0).then_some((mode.dmPelsWidth as i16, mode.dmPelsHeight as i16))
    };
    (0..).map_while(mode).collect()
}
