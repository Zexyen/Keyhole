//! Updates Keyhole from its releases on GitHub: the AppImage on Linux, the exe and what's next to it on Windows.
use crate::mods::{Res, at, download, http, replace, unzip};
use std::fs;
use std::path::{Path, PathBuf};
use ureq::ResponseExt;

const RELEASES: &str = "https://github.com/Zexyen/Keyhole/releases";

/// The file this manager runs from. On Linux only the AppImage is released, so other builds can't update themselves.
pub fn app() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::current_exe().ok();
    }
    // Programs started by another AppImage, like a terminal, inherit its variables.
    let mounted = fs::canonicalize(std::env::var_os("APPDIR")?).ok()?;
    let ours = std::env::current_exe().ok()?.starts_with(mounted);
    std::env::var_os("APPIMAGE").filter(|_| ours).map(PathBuf::from)
}

/// The last update couldn't delete the exe it was running from.
pub fn clean_up() {
    if cfg!(windows) && let Some(app) = app() {
        let _ = fs::remove_file(app.with_extension("old"));
    }
}

/// The version of the newest release if this one is older. Being offline is no reason to bother anyone.
pub fn newer() -> Option<String> {
    // Leads to the release's own page, which has the version in its address.
    let page = http().head(format!("{RELEASES}/latest")).call().ok()?;
    newer_than(env!("CARGO_PKG_VERSION"), page.get_uri().path())
}

fn newer_than(ours: &str, page: &str) -> Option<String> {
    let numbers = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    let (_, latest) = page.rsplit_once("/tag/v")?;
    (numbers(latest)? > numbers(ours)?).then(|| latest.into())
}

pub fn install(app: &Path, version: &str) -> Res<()> {
    let file = if cfg!(windows) { "Keyhole-x86_64-windows.zip" } else { "Keyhole-x86_64.AppImage" };
    let data = download(&format!("{RELEASES}/download/v{version}/{file}")).map_err(|e| format!("Keyhole was not updated: {e}"))?;
    if cfg!(windows) { unpack(app, &data) } else { swap(app, &data) }
}

fn unpack(app: &Path, zip: &[u8]) -> Res<()> {
    let get = |name| {
        let file = unzip(zip, name).ok().filter(|d| d.starts_with(b"MZ"));
        file.ok_or(format!("Keyhole was not updated: the download has no {name}"))
    };
    let (dll, menu, exe) = (get("dinput8.dll")?, get("keyhole-menu.exe")?, get("keyhole-manager.exe")?);
    let (new, old) = (app.with_extension("new"), app.with_extension("old"));
    at(&new, fs::write(&new, exe))?;
    // The exe goes last. If one of these fails, this version still offers the update.
    replace(&app.with_file_name("dinput8.dll"), &dll)?;
    replace(&app.with_file_name("keyhole-menu.exe"), &menu)?;
    // Windows lets a running exe be renamed, but not replaced or deleted.
    at(app, fs::rename(app, &old))?;
    at(app, fs::rename(&new, app)).inspect_err(|_| {
        let _ = fs::rename(&old, app);
    })
}

/// Renamed into place, because an AppImage that is running can't be written to.
fn swap(app: &Path, data: &[u8]) -> Res<()> {
    if data.get(8..11) != Some(b"AI\x02") {
        return Err("Keyhole was not updated: the download is not an AppImage".into());
    }
    let new = app.with_extension("new");
    at(&new, fs::write(&new, data))?;
    at(&new, fs::set_permissions(&new, at(app, fs::metadata(app))?.permissions()))?;
    at(app, fs::rename(&new, app))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_newer_releases_count() {
        let page = |v: &str| newer_than("0.9.1", &format!("/Zexyen/Keyhole/releases/tag/v{v}"));
        assert_eq!(page("0.10.0").as_deref(), Some("0.10.0"));
        for v in ["0.9.1", "0.9.0", "0.8.9", "1.0.0-beta", "1.0/../x", ""] {
            assert_eq!(page(v), None, "{v}");
        }
        assert_eq!(newer_than("0.9.1", "/Zexyen/Keyhole/releases"), None, "no release yet");
    }

    #[test]
    fn a_windows_update_replaces_everything() {
        let zip = |files: &[(&str, &str)]| {
            let mut out = Vec::new();
            for (name, data) in files {
                let mut deflated = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
                deflated.write_all(data.as_bytes()).unwrap();
                let deflated = deflated.finish().unwrap();
                out.extend(*b"PK\x03\x04");
                out.extend([0; 14]);
                out.extend((deflated.len() as u32).to_le_bytes());
                out.extend([0; 4]);
                out.extend((name.len() as u32).to_le_bytes());
                out.extend(name.bytes().chain(deflated));
            }
            out
        };
        let dir = std::env::temp_dir().join(format!("keyhole-unpack-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // The exe keeps the name the person gave it.
        let (app, dll) = (dir.join("My Keyhole.exe"), dir.join("dinput8.dll"));
        let menu = dir.join("keyhole-menu.exe");
        fs::write(&app, "old").unwrap();
        let good = zip(&[("LICENSE", "text"), ("dinput8.dll", "MZ dll"), ("keyhole-menu.exe", "MZ menu"), ("keyhole-manager.exe", "MZ exe")]);
        let bad = [b"<html>not found</html>".to_vec(), zip(&[("dinput8.dll", "MZ dll")]), good[..good.len() - 4].to_vec()];
        for bad in bad {
            assert!(unpack(&app, &bad).is_err());
            assert!(fs::read(&app).unwrap() == b"old" && !dll.exists());
        }
        // Twice, as the exe of the first update is still there for the second.
        for _ in 0..2 {
            unpack(&app, &good).unwrap();
            assert!(fs::read(&app).unwrap() == b"MZ exe" && fs::read(&dll).unwrap() == b"MZ dll");
            assert_eq!(fs::read(&menu).unwrap(), b"MZ menu");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_update_stays_executable_and_junk_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let app = std::env::temp_dir().join(format!("keyhole-update-{}.AppImage", std::process::id()));
        fs::write(&app, "old").unwrap();
        fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(swap(&app, b"<html>not found</html>").is_err());
        assert_eq!(fs::read(&app).unwrap(), b"old");
        let new = b"\x7fELF\x02\x01\x01\0AI\x02 new";
        swap(&app, new).unwrap();
        assert_eq!(fs::read(&app).unwrap(), new);
        assert_eq!(fs::metadata(&app).unwrap().permissions().mode() & 0o777, 0o755);
        fs::remove_file(&app).unwrap();
    }
}
