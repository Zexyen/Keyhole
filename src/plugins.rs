//! What OpenKH's Panacea does besides replacing files: runs the plugin DLLs and Lua scripts mods ship.
//! They have to be real files, so they are copied out of the mods at every start.
use crate::overlay::{files, mod_dirs, walk};
use crate::pkg::i32_at;
use crate::recipe::Change;
use std::path::{Component, Path};
use std::{fs, io};

pub fn game(exe: &Path) -> Option<&'static str> {
    Some(match &exe.file_name()?.to_string_lossy().to_lowercase()[..] {
        "kingdom hearts final mix.exe" => "kh1",
        "kingdom hearts ii final mix.exe" => "kh2",
        "kingdom hearts re_chain of memories.exe" => "recom",
        "kingdom hearts birth by sleep final mix.exe" => "bbs",
        _ => return None,
    })
}

pub fn is_plugin(rel: &str) -> bool {
    rel.starts_with("dll/") || rel.starts_with("scripts/")
}

/// Whether a mod that is on needs LuaBackend.
pub fn has_scripts(mods: &Path) -> io::Result<bool> {
    let script = |(rel, c): &(String, Change)| {
        rel.starts_with("scripts/") && rel.to_lowercase().ends_with(".lua") && matches!(c, Change::File(_))
    };
    let of = |dir: &Path, game| files(dir, game, &|_| ()).ok().flatten().is_some_and(|f| f.iter().any(script));
    Ok(mod_dirs(mods)?.iter().any(|dir| ["kh2", "kh1", "bbs", "recom"].iter().any(|g| of(dir, g))))
}

/// Fills `to` with the `dll` and `scripts` folders of every mod that is on.
pub fn stage(mods: &Path, game: &str, to: &Path, log: &dyn Fn(&str)) -> io::Result<()> {
    // These run just by being there, so the ones of mods turned off have to go. Other files can be
    // data the scripts saved.
    let mut old = Vec::new();
    if to.is_dir() {
        walk(to, "", &mut old)?;
    }
    for (_, p) in old {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll") || e.eq_ignore_ascii_case("lua")) {
            fs::remove_file(p)?;
        }
    }
    for dir in mod_dirs(mods)? {
        // Overlay::load reports mods that can't be read.
        for (rel, change) in files(&dir, game, &|_| ()).ok().flatten().unwrap_or_default() {
            let Change::File(from) = change else { continue };
            if !is_plugin(&rel) {
                continue;
            }
            let target = to.join(&rel);
            let copy = || {
                if !Path::new(&rel).components().all(|c| matches!(c, Component::Normal(_))) {
                    return Err(io::ErrorKind::InvalidFilename.into());
                }
                fs::create_dir_all(target.parent().unwrap())?;
                fs::write(&target, fs::read(&from)?)
            };
            if let Err(e) = copy() {
                log(&format!("{rel} from {} not copied: {e}", dir.display()));
            }
        }
    }
    Ok(())
}

/// Adds `folder` to the game's script folders in LuaBackend.toml. `None` if there is no list to add it to.
pub fn add_scripts(toml: &str, game: &str, folder: &Path) -> Option<String> {
    let path = format!("\"{}\"", folder.to_string_lossy().replace('\\', "/"));
    if toml.contains(&path) {
        return Some(toml.into());
    }
    let mut section = "";
    let mut at = 0;
    for line in toml.split_inclusive('\n') {
        let l = line.trim();
        if l.starts_with('[') {
            section = l;
        } else if section == format!("[{game}]") && l.starts_with("scripts") {
            let list = at + line.find('[')? + 1;
            return Some(format!("{}{{ path = {path}, relative = false }}, {}", &toml[..list], &toml[list..]));
        }
        at += line.len();
    }
    None
}

/// Where the loaded exe at `base` keeps the pointer to its per-frame method. Found through the class
/// name the compiler stores for RTTI, so it depends on no game version.
pub fn frame_slot(image: &[u8], base: u64) -> Option<usize> {
    let int = |o: usize| i32_at(image, o).map(|n| n as u32 as usize);
    let pe = int(0x3c)?;
    let table = pe + 24 + (int(pe + 20)? & 0xffff);
    let mut sections = Vec::new();
    for s in (0..int(pe + 4)? >> 16).map(|i| table + i * 40) {
        let start = int(s + 12)?;
        // Skips memory that is only zeros. Birth by Sleep has 270 MB of it.
        sections.push(start..start + int(s + 8)?.min(int(s + 16)?));
    }
    let find = |step, hit: &dyn Fn(usize) -> bool| sections.iter().flat_map(|r| r.clone().step_by(step)).find(|o| hit(*o));
    let name = b".?AVMyApp@Axa@@\0";
    let class = find(8, &|o| image.get(o..o + name.len()) == Some(name))? - 16;
    let locator = find(4, &|o| int(o) == Some(1) && int(o + 4) == Some(0) && int(o + 12) == Some(class) && int(o + 20) == Some(o))?;
    let pointer = (base + locator as u64).to_le_bytes();
    let methods = find(8, &|o| image.get(o..o + 8) == Some(&pointer))? + 8;
    Some(methods + 4 * 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_mods_that_are_on_and_nothing_outside() {
        let t = std::env::temp_dir().join(format!("keyhole-stage-{}", std::process::id()));
        let put = |rel: &str, d: &str| {
            fs::create_dir_all(t.join(rel).parent().unwrap()).unwrap();
            fs::write(t.join(rel), d).unwrap();
        };
        let yml = "title: x\nassets:\n- {name: dll/A.dll, method: copy, source: [{name: engine/A.dll}]}\n\
            - {name: scripts/../../../out.lua, method: copy, source: [{name: engine/A.dll}]}\n";
        put("mods/a/mod.yml", yml);
        put("mods/a/engine/A.dll", "recipe");
        put("mods/b/kh2/scripts/lib/b.lua", "loose");
        put("mods/b/kh2/obj/x", "game file");
        put("mods/_c/kh2/dll/C.dll", "off");
        put("run/kh2/dll/C.dll", "stale");
        put("run/kh2/scripts/save.txt", "kept");
        let to = t.join("run/kh2");
        assert!(has_scripts(&t.join("mods")).unwrap());
        let logged = std::cell::Cell::new(0);
        stage(&t.join("mods"), "kh2", &to, &|_| logged.set(logged.get() + 1)).unwrap();
        let mut found = Vec::new();
        walk(&t.join("run"), "", &mut found).unwrap();
        let mut names: Vec<_> = found.into_iter().map(|f| f.0).collect();
        names.sort();
        assert_eq!(names, ["kh2/dll/A.dll", "kh2/scripts/lib/b.lua", "kh2/scripts/save.txt"]);
        assert!(logged.get() == 1 && !t.join("out.lua").exists());
        fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn script_folder_is_added_once_to_the_right_game() {
        let toml = "[kh1]\nscripts = [{ path = \"a\", relative = true }]\n[kh2]\n# scripts = []\nscripts = [{ path = \"b\", relative = true }]\n";
        let new = add_scripts(toml, "kh2", Path::new("Z:\\g\\s")).unwrap();
        let want = "[{ path = \"Z:/g/s\", relative = false }, { path = \"b\", relative = true }]\n";
        assert!(new.ends_with(want) && new.starts_with(&toml[..60]), "{new}");
        assert_eq!(add_scripts(&new, "kh2", Path::new("Z:\\g\\s")).unwrap(), new);
        assert_eq!(add_scripts(toml, "bbs", Path::new("x")), None);
    }
}
