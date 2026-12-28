//! OpenKH `mod.yml` recipes, applied to originals in memory.
mod arc;
mod area;
mod bdx;
mod image;
mod lists;
mod msg;
mod system;
mod table;
mod yaml;

use crate::bar::{self, Entry};
use crate::games::{GAMES, Game};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use yaml_rust2::Yaml;

pub type Res<T> = Result<T, String>;

/// What one mod does to one file.
#[derive(Clone)]
pub enum Change {
    /// The mod ships the file.
    File(PathBuf),
    /// The mod ships the file as it is stored in an archive, HD assets included.
    Raw(PathBuf),
    /// Use another of the game's own files.
    Internal(String),
    Recipe(Arc<Recipe>),
}

pub struct Recipe {
    dir: PathBuf,
    asset: Yaml,
}

/// Names and ids that look like numbers still have to work as text.
fn scalar(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(n) => Some(n.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn load(path: &Path) -> Res<Yaml> {
    yaml::load(&text(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

fn text(path: &Path) -> Res<String> {
    let b = bytes(path)?;
    Ok(String::from_utf8_lossy(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).into_owned())
}

fn bytes(path: &Path) -> Res<Vec<u8>> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Absolute paths are normal here: the randomizer points at the user's own music that way.
fn locate(dir: &Path, name: &str) -> PathBuf {
    let name = name.replace('\\', "/");
    // Wine shows the Linux root as drive Z.
    if cfg!(windows) && name.starts_with('/') { format!("Z:{name}").into() } else { dir.join(name) }
}

fn index(node: &Yaml) -> Option<usize> {
    table::number(&node["index"]).map(|n| n as usize)
}

fn sources(node: &Yaml) -> &[Yaml] {
    node["source"].as_vec().map_or(&[], |v| v)
}

fn is(node: &Yaml, key: &str, value: &str) -> bool {
    node[key].as_str().is_some_and(|v| v.eq_ignore_ascii_case(value))
}

/// Title, author and description, for showing to people, and the games it says it's for. Many mods don't say.
pub fn about(file: &Path) -> Res<([Option<String>; 3], Vec<&'static Game>)> {
    let root = load(file)?;
    let collection = root["isCollection"].as_bool() == Some(true);
    let parts = root["assets"].as_vec().filter(|_| collection).map_or(&[][..], |v| v);
    let named = |g: &&Game| !collection && is(&root, "game", g.id) || parts.iter().any(|a| is(a, "game", g.id));
    Ok((["title", "originalAuthor", "description"].map(|k| scalar(&root[k])), GAMES.iter().filter(named).collect()))
}

/// Every (game path, change) in a mod.yml, in order.
pub fn read(file: &Path, game: &str, log: &dyn Fn(&str)) -> Res<Vec<(String, Change)>> {
    let dir = file.parent().unwrap();
    let root = load(file)?;
    let other_game = |node: &Yaml| !node["game"].is_badvalue() && !is(node, "game", game);
    // A collection says which game each asset is for. Without either, it's for the game whose list it's in.
    if other_game(&root) && root["isCollection"].as_bool() != Some(true) {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    let mut optional = 0;
    for asset in root["assets"].as_vec().map_or(&[][..], |v| v) {
        if other_game(asset) || !asset["platform"].is_badvalue() && !is(asset, "platform", "pc") {
            continue;
        }
        if asset["collectionOptional"].as_bool() == Some(true) {
            optional += 1;
            continue;
        }
        let change = if is(asset, "method", "copy") || asset["method"].is_badvalue() {
            let Some((source, name)) = sources(asset).first().and_then(|s| Some((s, scalar(&s["name"])?))) else {
                log(&format!("{}: skipped an asset with no source", file.display()));
                continue;
            };
            if is(source, "type", "internal") {
                Change::Internal(name.replace('\\', "/"))
            } else {
                let path = locate(dir, &name);
                if !path.is_file() {
                    log(&format!("{}: {name} is missing", file.display()));
                    continue;
                }
                Change::File(path)
            }
        } else {
            Change::Recipe(Arc::new(Recipe { dir: dir.into(), asset: asset.clone() }))
        };
        let more = asset["multi"].as_vec().map_or(&[][..], |v| v);
        for target in std::iter::once(asset).chain(more).filter_map(|n| scalar(&n["name"])) {
            out.push((target.replace('\\', "/"), change.clone()));
        }
    }
    if optional > 0 {
        log(&format!("{}: {optional} optional assets left out", file.display()));
    }
    Ok(out)
}

impl Recipe {
    /// Whether the mod ships everything the file holds, so it doesn't have to be in the game already.
    pub fn is_whole(&self) -> bool {
        ["imgd", "imd", "fac"].iter().any(|m| is(&self.asset, "method", m))
    }

    pub fn apply(&self, data: &[u8], game_file: &dyn Fn(&str) -> Res<Vec<u8>>, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
        self.convert(&self.asset, data, game_file, log)
    }

    fn convert(
        &self,
        node: &Yaml,
        data: &[u8],
        game_file: &dyn Fn(&str) -> Res<Vec<u8>>,
        log: &dyn Fn(&str),
    ) -> Res<Vec<u8>> {
        let method = node["method"].as_str().unwrap_or("copy").to_lowercase();
        match method.as_str() {
            "binarc" | "bar" => return self.container(node, data, game_file, log),
            "bbsarc" => return self.arc(node, data, game_file, log),
            _ => (),
        }
        // These are made from scratch, the others change what is there.
        let mut data = if method == "fac" { vec![] } else { data.to_vec() };
        let mut next_image = 0;
        for source in sources(node) {
            let name = scalar(&source["name"]).ok_or("a source has no name")?;
            if is(source, "type", "internal") {
                data = game_file(&name.replace('\\', "/"))?;
                continue;
            }
            let path = locate(&self.dir, &name);
            data = match method.as_str() {
                "copy" => bytes(&path)?,
                "listpatch" => {
                    let kind = source["type"].as_str().ok_or("the list has no type")?;
                    lists::patch(kind, &data, &load(&path)?, log)?
                }
                "kh2msg" => {
                    let language = source["language"].as_str().ok_or("the text has no language")?;
                    msg::patch(&data, &load(&path)?, language, log)?
                }
                "areadatascript" => {
                    area::patch_script(&data, &text(&path)?).map_err(|e| format!("{}: {e}", path.display()))?
                }
                "spawnpoint" | "areadataspawn" => area::spawns(&load(&path)?)?,
                "bdscript" => bdx::compile(&text(&path)?).map_err(|e| format!("{}: {e}", path.display()))?,
                "synthpatch" => {
                    let kind = source["type"].as_str().ok_or("the list has no type")?;
                    lists::synthesis(kind, &data, &load(&path)?, log)?
                }
                "kh1ardresource" => arc::kh1_names(&data, &load(&path)?)?,
                "imgd" | "imd" | "imgz" | "imz" | "fac" => {
                    let image = image::imgd(&bytes(&path)?, source["isSwizzled"].as_bool() == Some(true));
                    let image = image.map_err(|e| format!("{}: {e}", path.display()))?;
                    match method.as_str() {
                        "imgd" | "imd" => image,
                        "fac" => {
                            data.extend(image);
                            data.resize(data.len().next_multiple_of(0x800), 0);
                            data
                        }
                        _ => {
                            // Images without a number follow the one before.
                            let at = index(source).filter(|i| *i > 0).unwrap_or(next_image);
                            next_image = at + 1;
                            image::replace(&data, at, image)?
                        }
                    }
                }
                _ => return Err(format!("method {method:?} is not supported")),
            };
        }
        Ok(data)
    }

    fn container(
        &self,
        node: &Yaml,
        data: &[u8],
        game_file: &dyn Fn(&str) -> Res<Vec<u8>>,
        log: &dyn Fn(&str),
    ) -> Res<Vec<u8>> {
        let mut new = b"BAR\x01".to_vec();
        if data.is_empty() {
            let kind = &node["motionsetType"];
            let named = ["default", "player", "raw"].iter().position(|n| is(node, "motionsetType", n));
            let kind = named.or(table::number(kind).map(|n| n as usize)).unwrap_or(0);
            new.extend([0; 8]);
            new.extend((kind as u32).to_le_bytes());
        }
        let data = if data.is_empty() { &new } else { data };
        let entries = bar::parse(data).ok_or("the original is not a BAR file")?;
        let mut out: Vec<(Entry, Vec<u8>)> = entries.iter().map(|e| (*e, e.data.to_vec())).collect();
        for sub in sources(node) {
            let label = scalar(&sub["name"]).unwrap_or_default();
            let mut name = [0; 4];
            label.bytes().take(4).enumerate().for_each(|(i, b)| name[i] = b);
            let place = match (index(sub), bar::kind(sub["type"].as_str().unwrap_or_default())) {
                (Some(i), _) if i < out.len() => Ok(i),
                (Some(i), _) => Err(format!("there is no entry {i}")),
                (None, None) => Err(format!("unknown type {:?}", sub["type"])),
                (None, Some(kind)) => Ok(out.iter().position(|(e, _)| e.kind == kind && e.name == name).unwrap_or_else(|| {
                    out.push((Entry { kind, dup: 0, name, off: 0, data: &[] }, vec![]));
                    out.len() - 1
                })),
            };
            let result = place.and_then(|i| Ok((i, self.convert(sub, &out[i].1, game_file, log)?)));
            match result {
                Ok((i, d)) => out[i].1 = d,
                // The rest of the mod is still worth having.
                Err(e) => log(&format!("{}: entry {label} left as it was: {e}", self.dir.display())),
            }
        }
        // An entry that was added but then failed would be an empty file to the game.
        out.retain(|(e, d)| e.off != 0 || !d.is_empty());
        Ok(bar::pack(data, &out))
    }

    fn arc(
        &self,
        node: &Yaml,
        data: &[u8],
        game_file: &dyn Fn(&str) -> Res<Vec<u8>>,
        log: &dyn Fn(&str),
    ) -> Res<Vec<u8>> {
        let mut entries = arc::parse(data).ok_or("the original is not an ARC file")?;
        for sub in sources(node) {
            let label = scalar(&sub["name"]).unwrap_or_default();
            let mut patch = || {
                if label.is_empty() || label.len() > 16 {
                    return Err("the name must be 1 to 16 characters".to_string());
                }
                let mut name = [0; 16];
                name[..label.len()].copy_from_slice(label.as_bytes());
                let old = entries.iter_mut().find(|e| e.name == name);
                if old.as_ref().is_some_and(|e| e.link != 0) {
                    return Err("it only points at a file in another place".into());
                }
                let data = self.convert(sub, old.as_ref().map_or(&[], |e| &e.data), game_file, log)?;
                match old {
                    Some(e) => e.data = data,
                    None => entries.push(arc::Entry { name, link: 0, data }),
                }
                Ok(())
            };
            if let Err(e) = patch() {
                log(&format!("{}: entry {label} left as it was: {e}", self.dir.display()));
            }
        }
        Ok(arc::pack(&entries))
    }
}
