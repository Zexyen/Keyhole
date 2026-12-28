//! OpenKH `mod.yml` recipes, applied to originals in memory.
mod area;
mod bdx;
mod image;
mod lists;
mod msg;
mod table;
mod yaml;

use crate::bar::{self, Entry};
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

/// Title, author and description, for showing to people.
pub fn about(file: &Path) -> Res<[Option<String>; 3]> {
    let root = load(file)?;
    Ok(["title", "originalAuthor", "description"].map(|k| scalar(&root[k])))
}

/// Every (game path, change) in a mod.yml, in order.
pub fn read(file: &Path, game: &str, log: &dyn Fn(&str)) -> Res<Vec<(String, Change)>> {
    let dir = file.parent().unwrap();
    let root = load(file)?;
    let other_game = |node: &Yaml| !node["game"].is_badvalue() && !is(node, "game", game);
    // A collection says which game each asset is for. Without either, recipes are KH2's.
    let named = !root["game"].is_badvalue() || root["isCollection"].as_bool() == Some(true);
    if other_game(&root) && root["isCollection"].as_bool() != Some(true) || !named && game != "kh2" {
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
        let change = if is(asset, "method", "copy") {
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
        let method = node["method"].as_str().unwrap_or_default().to_lowercase();
        if method == "binarc" {
            return self.container(node, data, game_file, log);
        }
        let mut data = data.to_vec();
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
                "imgd" => image::imgd(&bytes(&path)?)?,
                "imgz" => {
                    let index = index(source).unwrap_or(0);
                    image::replace(&data, index, image::imgd(&bytes(&path)?)?)?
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
}
