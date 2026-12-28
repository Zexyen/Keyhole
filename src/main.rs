use dinput8::overlay::{Overlay, list_dir};
use dinput8::pkg::{Archives, hash, read_entry};
use std::error::Error;
use std::io::Cursor;
use std::path::Path;
use std::{env, fs};

const USAGE: &str = "usage:
  keyhole get <game folder> <kh2|kh1|bbs|recom|kh3d> <out folder> <path>...   copy single originals out, to edit
  keyhole check <game folder> <kh2|kh1|bbs|recom|kh3d> [mods folder]          build every override, report problems";

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["get", root, game, out, ref paths @ ..] if !paths.is_empty() => {
            let archives = Archives::open(&Path::new(root).join("Image/dt"), game)?;
            for path in paths {
                let o = archives.read(&hash(path))?.ok_or_else(|| format!("{path} is not in {game}"))?;
                save(&Path::new(out).join(path), &o.data)?;
                for a in &o.assets {
                    save(&Path::new(out).join("remastered").join(path).join(&a.name), &a.unpack()?)?;
                }
                println!("{path}: {} bytes, {} HD assets", o.data.len(), o.assets.len());
            }
        }
        ["check", root, game, ref rest @ ..] if rest.len() < 2 => {
            let root = Path::new(root);
            let mods = rest.first().map_or(list_dir(&root.join("mods"), game), |m| m.into());
            let archives = Archives::open(&root.join("Image/dt"), game)?;
            let log = |m: &str| println!("{m}");
            let overlay = Overlay::load(archives, &mods, game, &log)?;
            let (mut failed, mut assets) = (0, 0);
            for s in &overlay.slots {
                let built = overlay.build(s, &log).and_then(|b| read_entry(&mut Cursor::new(b), 0));
                match built {
                    Ok(o) => assets += o.assets.len(),
                    Err(e) => {
                        failed += 1;
                        println!("FAILED {}: {e}", s.path);
                    }
                }
            }
            println!("{} overrides, {assets} HD assets, {failed} failed", overlay.slots.len());
            if failed > 0 {
                return Err("some overrides failed".into());
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn save(p: &Path, d: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(p.parent().unwrap())?;
    fs::write(p, d)
}
