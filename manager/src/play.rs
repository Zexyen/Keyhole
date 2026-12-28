//! Starts a game itself, without Steam's launch option and the collection's launcher.
use crate::mods::{RELEASES, Res, at, release, steam, values};
use dinput8::games::Game;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub fn start(folder: &Path, game: &Game) -> Res<Child> {
    let app = RELEASES[release(game)].app;
    if !folder.join("steam_api64.dll").exists() {
        return Err("Only the Steam version of the game can be started from here".into());
    }
    let mut command = if cfg!(windows) { Command::new(folder.join(game.exe)) } else { proton(folder, game.exe, app, steam())? };
    // Without these the game asks Steam to start the launcher instead.
    command.current_dir(folder).envs([("SteamAppId", app), ("SteamGameId", app)]);
    command.spawn().map_err(|e| format!("The game did not start: {e}"))
}

/// What Steam runs, with the same Proton and the same prefix, but for another exe.
fn proton(game: &Path, exe: &str, app: &str, steam: impl IntoIterator<Item = (PathBuf, Vec<PathBuf>)>) -> Res<Command> {
    let game = at(game, game.canonicalize())?;
    let library = game.ancestors().nth(3).unwrap_or(&game);
    let holds_game = |l: &PathBuf| l.canonicalize().is_ok_and(|l| l == library);
    let (steam, libraries) = steam
        .into_iter()
        .find(|(_, l)| l.iter().any(holds_game))
        .ok_or("The game folder is not in one of your Steam libraries, so it can't be started from here")?;

    let prefix = library.join("steamapps/compatdata").join(app);
    let info = fs::read_to_string(prefix.join("config_info"))
        .map_err(|_| "Start the game from Steam once, so Steam can prepare Proton for it")?;
    // The prefix lists folders of the Proton that made it. Steam's container has the system's under /run/host.
    let folders = info.lines().map(|l| Path::new(l.strip_prefix("/run/host").unwrap_or(l)));
    let proton = folders
        .flat_map(Path::ancestors)
        .find(|d| d.is_absolute() && d.join("proton").is_file())
        .ok_or("The Proton version the game last used is gone, start the game from Steam once")?;

    let manifest = proton.join("toolmanifest.vdf");
    let manifest = at(&manifest, fs::read_to_string(&manifest))?;
    let mut tools = OsString::from(proton);
    let mut command = match values(&manifest, "require_tool_appid").next() {
        None => Command::new(proton.join("proton")),
        Some(id) => {
            let installed = |l: &PathBuf| {
                let about = fs::read_to_string(l.join(format!("steamapps/appmanifest_{id}.acf"))).ok()?;
                let dir = l.join("steamapps/common").join(values(&about, "installdir").next()?);
                dir.join("_v2-entry-point").is_file().then_some(dir)
            };
            let runtime = libraries.iter().find_map(installed);
            let runtime = runtime.ok_or("The Steam Linux Runtime is missing, start the game from Steam once")?;
            tools.push(":");
            tools.push(&runtime);
            let mut c = Command::new(runtime.join("_v2-entry-point"));
            c.args(["--verb=run", "--"]).arg(proton.join("proton"));
            c
        }
    };
    command.arg("run").arg(game.join(exe));
    command.env("STEAM_COMPAT_APP_ID", app);
    command.env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam);
    command.env("STEAM_COMPAT_DATA_PATH", prefix);
    command.env("STEAM_COMPAT_INSTALL_PATH", &game);
    command.env("STEAM_COMPAT_LIBRARY_PATHS", library);
    command.env("STEAM_COMPAT_TOOL_PATHS", tools);
    command.env("WINEDLLOVERRIDES", "dinput8=n,b");
    Ok(command)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const EXE: &str = "GAME.exe";
    const APP: &str = "2552430";

    #[test]
    fn runs_the_exe_in_the_prefix_steam_made() {
        let root = std::env::temp_dir().join(format!("keyhole-play-{}", std::process::id()));
        let put = |rel: &str, data: &str| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, data).unwrap();
        };
        let (steam, library) = (root.join("steam"), root.join("games"));
        let start = || proton(&library.join("steamapps/common/KH"), EXE, APP, [(steam.clone(), vec![steam.clone(), library.clone()])]);
        put("games/steamapps/common/KH/x", "");
        assert!(start().unwrap_err().contains("from Steam once"), "no prefix yet");

        put("steam/P 9/proton", "");
        put("steam/P 9/toolmanifest.vdf", "\"manifest\"\n{\n  \"require_tool_appid\" \"16\"\n}");
        let info = format!("9.0\n/run/host{}/files/share/fonts/\nFalse", steam.join("P 9").display());
        put("games/steamapps/compatdata/2552430/config_info", &info);
        assert!(start().unwrap_err().contains("Runtime"));
        put("steam/steamapps/appmanifest_16.acf", "\t\"installdir\"\t\t\"Sniper\"");
        put("steam/steamapps/common/Sniper/_v2-entry-point", "");
        let c = start().unwrap();
        let (exe, tool) = (library.join("steamapps/common/KH").join(EXE), steam.join("P 9/proton"));
        assert_eq!(c.get_program(), steam.join("steamapps/common/Sniper/_v2-entry-point"));
        assert_eq!(c.get_args().collect::<Vec<_>>(), ["--verb=run".as_ref(), "--".as_ref(), tool.as_os_str(), "run".as_ref(), exe.as_os_str()]);
        let prefix = library.join("steamapps/compatdata/2552430");
        assert!(c.get_envs().any(|e| e == ("STEAM_COMPAT_DATA_PATH".as_ref(), Some(prefix.as_os_str()))));

        // Some builds of Proton run on the system itself.
        put("steam/P 9/toolmanifest.vdf", "");
        assert_eq!(start().unwrap().get_program(), tool);
        assert!(proton(&library.join("steamapps/common/KH"), EXE, APP, []).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
