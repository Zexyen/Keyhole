//! Fixed-layout records, described as `Name:type` lists, filled in from YAML.
use super::{Res, scalar};
use yaml_rust2::Yaml;

pub struct Field {
    /// `Name`, or `Name|OtherName` where mods use both. `_` is padding.
    names: &'static str,
    /// For `Name(A,B)`, a list of small records whose values are stored one after the other.
    parts: &'static str,
    kind: &'static str,
    count: usize,
    pub off: usize,
}

/// Types are `b h i` signed, `B H I` unsigned, `f` float, `s` text, and `l` / `u` for the lower and
/// upper half of a shared byte. `*4` repeats.
pub fn layout(spec: &'static str) -> (Vec<Field>, usize) {
    let mut off = 0;
    let mut fields = Vec::new();
    for item in spec.split_whitespace() {
        let (names, kind) = item.split_once(':').unwrap();
        let (kind, count) = kind.split_once('*').map_or((kind, 1), |(k, n)| (k, n.parse().unwrap()));
        let (names, parts) = names.strip_suffix(')').and_then(|n| n.split_once('(')).unwrap_or((names, ""));
        fields.push(Field { names, parts, kind, count, off });
        off += count * width(kind) * (kind != "l") as usize;
    }
    (fields, off)
}

fn width(kind: &str) -> usize {
    match kind {
        "h" | "H" => 2,
        "i" | "I" | "f" => 4,
        _ => 1,
    }
}

impl Field {
    pub fn named(&self, name: &str) -> bool {
        self.names != "_" && self.names.split('|').any(|n| n == name)
    }

    pub fn yaml<'a>(&self, node: &'a Yaml) -> &'a Yaml {
        self.names.split('|').map(|n| &node[n]).find(|v| !v.is_badvalue()).unwrap_or(&Yaml::BadValue)
    }

    pub fn get(&self, rec: &[u8]) -> i64 {
        let b = &rec[self.off..];
        match self.kind {
            "l" => (b[0] & 15) as i64,
            "u" => (b[0] >> 4) as i64,
            "h" | "H" => u16::from_le_bytes([b[0], b[1]]) as i64,
            "i" | "I" => u32::from_le_bytes(b[..4].try_into().unwrap()) as i64,
            _ => b[0] as i64,
        }
    }

    pub fn set(&self, rec: &mut [u8], v: &Yaml, table: &str) -> Res<()> {
        let size = width(self.kind);
        let out = &mut rec[self.off..self.off + self.count * size];
        if self.kind == "s" {
            let text = scalar(v).unwrap_or_default();
            if text.len() > out.len() {
                return Err(format!("{}: {text:?} is longer than {} bytes", self.names, out.len()));
            }
            out.fill(0);
            out[..text.len()].copy_from_slice(text.as_bytes());
            return Ok(());
        }
        let one = |out: &mut [u8], v: &Yaml| -> Res<()> {
            if self.kind == "f" {
                let n = number(v).ok_or_else(|| format!("{}: {v:?} is not a number", self.names))?;
                out.copy_from_slice(&(n as f32).to_le_bytes());
                return Ok(());
            }
            let n = match number(v) {
                Some(n) => n as i64,
                None => named_value(table, self.names, &scalar(v).unwrap_or_default())
                    .ok_or_else(|| format!("{}: unknown value {v:?}", self.names))?,
            };
            let bits = if matches!(self.kind, "l" | "u") { 4 } else { 8 * size as u32 };
            if n >= 1 << bits || n < -(1 << (bits - 1)) {
                return Err(format!("{}: {n} does not fit", self.names));
            }
            match self.kind {
                "l" => out[0] = out[0] & 0xf0 | n as u8 & 15,
                "u" => out[0] = out[0] & 0x0f | (n as u8) << 4,
                _ => out.copy_from_slice(&n.to_le_bytes()[..size]),
            }
            Ok(())
        };
        let flat = v.as_vec().filter(|_| !self.parts.is_empty()).map(|records| {
            let values = records.iter().flat_map(|r| self.parts.split(',').map(|p| r[p].clone()));
            Yaml::Array(values.map(|v| if v.is_badvalue() { Yaml::Integer(0) } else { v }).collect())
        });
        let v = flat.as_ref().unwrap_or(v);
        match v {
            Yaml::Array(a) if a.len() > self.count => Err(format!("{}: more than {} values", self.names, self.count)),
            // An empty list means "not specified". A short one leaves the rest at zero.
            Yaml::Array(a) if a.is_empty() => Ok(()),
            Yaml::Array(a) => {
                out.fill(0);
                a.iter().zip(out.chunks_mut(size)).try_for_each(|(v, o)| one(o, v))
            }
            _ => one(&mut out[..size], v),
        }
    }
}

pub fn number(v: &Yaml) -> Option<f64> {
    match v {
        Yaml::Integer(n) => Some(*n as f64),
        Yaml::Boolean(b) => Some(*b as u8 as f64),
        Yaml::Null => Some(0.0),
        Yaml::Real(s) | Yaml::String(s) => {
            let s = s.trim();
            match s.strip_prefix("0x").or(s.strip_prefix("0X")) {
                Some(h) => i64::from_str_radix(h, 16).ok().map(|n| n as f64),
                None => s.parse().ok(),
            }
        }
        _ => None,
    }
}

/// One new record holding only what `node` says.
pub fn pack(spec: &'static str, node: &Yaml) -> Res<Vec<u8>> {
    let (fields, size) = layout(spec);
    let mut rec = vec![0; size];
    for f in &fields {
        let v = f.yaml(node);
        if !v.is_badvalue() {
            f.set(&mut rec, v, "")?;
        }
    }
    Ok(rec)
}

const COMMAND_FLAGS: &str = "cursor land force combo battle secure require nocombo drive short disablesora \
    disableroxas disablelionsora disablelimitform unused disableskateboard inbattleonly";
const OBJECT_TYPES: &str = "player friend npc boss zako weapon eweapon sp fobj btlnpc treasure submenu lboss gobj memo \
    rtn minigame worldmap prizebox summon shop lzako masseffect eobj jigsaw";
const ITEM_TYPES: &str = "consumable boost keyblade staff shield pingweapon auronweapon beastweapon jackweapon \
    dummyweapon rikuweapon simbaweapon jacksparrowweapon tronweapon armor accessory synthesis recipe magic ability \
    summon form map report";

const WORLDS: &str = "zz|worldzz endofsea twilighttown destinyisland hollowbastion beastscastle olympuscoliseum agrabah \
    thelandofdragons hundredacrewood|100acrewood prideland atlantica disneycastle timelessriver halloweentown worldmap \
    portroyal spaceparanoids theworldthatneverwas";

/// The id of a world, from its number or its name.
pub fn world(v: &Yaml) -> Res<i64> {
    let id = number(v).map(|n| n as i64).or_else(|| named_value("jigsaw", "World", &scalar(v)?));
    id.ok_or_else(|| format!("unknown world {v:?}"))
}

/// Names mods may write instead of numbers. Flag names are bits and can be combined with commas.
fn named_value(table: &str, field: &str, text: &str) -> Option<i64> {
    let (names, flags) = match (table, field.split('|').next()?) {
        ("cmd", "Flags") => (COMMAND_FLAGS, true),
        ("cmd", "CmdIcon") => ("null attack magic item form summon friend limit", false),
        ("cmd", "CmdCamera") => ("null watch lockon watchlockon", false),
        ("cmd", "CmdReceiver") => ("player target both", false),
        ("cmd", "CmdAction") => ("null idle jump", false),
        ("item", "Type") => (ITEM_TYPES, false),
        ("item", "Rank") => ("c b a s", false),
        ("trsr", "Type") => ("chest event", false),
        ("objentry", "ObjectType") => (OBJECT_TYPES, false),
        ("objentry", "ObjectTargetType") => ("m s l", false),
        ("objentry", "ObjectShadowSize") => {
            ("noshadow smallshadow middleshadow largeshadow smallmovingshadow middlemovingshadow largemovingshadow", false)
        }
        ("objentry", "ObjectForm") => (
            "soraroxasdefault valorform wisdomform limitform masterform finalform antiform - - - - default",
            false,
        ),
        ("atkp", "Flags") => ("bghit limitpax land capturepax thankyou killboss", true),
        ("atkp", "Kind") => ("combofinisher aircombofinisher reactioncommand", true),
        ("limt", "Character" | "Summon") => ("none sora donald goofy", false),
        ("arif", "Flags") => ("isknownarea indoorarea monochrome noshadow hasglow", true),
        ("jigsaw", "Picture") => ("awakening heart duality frontier daylight sunset", false),
        ("jigsaw", "World") => (WORLDS, false),
        ("recipe", "Unlock") => ("recipe freedevelopment1 freedevelopment2 freedevelopment3", false),
        ("condition", "Type") => ("item shopupgrade", false),
        ("condition", "ItemCollect") => ("stack unique", false),
        _ => return None,
    };
    let index = |t: &str| {
        let t: String = t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        names.split_whitespace().position(|n| n.split('|').any(|n| n == t)).map(|i| i as i64)
    };
    if flags { text.split(',').map(|t| index(t).map(|i| 1 << i)).sum() } else { index(text) }
}
