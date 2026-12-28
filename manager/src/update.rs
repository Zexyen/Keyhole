//! Updates the AppImage from Keyhole's releases on GitHub.
use crate::mods::{Res, at, download, http};
use std::fs;
use std::path::{Path, PathBuf};
use ureq::ResponseExt;

const RELEASES: &str = "https://github.com/Zexyen/Keyhole/releases";

/// The file this manager runs from. Only the AppImage is released, so other builds can't update themselves.
pub fn appimage() -> Option<PathBuf> {
    // Programs started by another AppImage, like a terminal, inherit its variables.
    let mounted = fs::canonicalize(std::env::var_os("APPDIR")?).ok()?;
    let ours = std::env::current_exe().ok()?.starts_with(mounted);
    std::env::var_os("APPIMAGE").filter(|_| ours).map(PathBuf::from)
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
    let url = format!("{RELEASES}/download/v{version}/Keyhole-x86_64.AppImage");
    swap(app, &download(&url).map_err(|e| format!("Keyhole was not updated: {e}"))?)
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

    #[test]
    fn only_newer_releases_count() {
        let page = |v: &str| newer_than("0.9.1", &format!("/Zexyen/Keyhole/releases/tag/v{v}"));
        assert_eq!(page("0.10.0").as_deref(), Some("0.10.0"));
        for v in ["0.9.1", "0.9.0", "0.8.9", "1.0.0-beta", "1.0/../x", ""] {
            assert_eq!(page(v), None, "{v}");
        }
        assert_eq!(newer_than("0.9.1", "/Zexyen/Keyhole/releases"), None, "no release yet");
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
