//! `areadatascript` and `spawnpoint`: what a room loads, and what it places where.
use super::Res;
use super::table::{number, pack};
use yaml_rust2::Yaml;

const WORLDS: &str = "ZZ ES TT DI HB BB HE AL MU PO LK LM DC WI NM WM CA TR EH";
const PARTIES: &str = "NO_FRIEND DEFAULT W_FRIEND W_FRIEND_IN W_FRIEND_FIX W_FRIEND_ONLY DONALD_ONLY";
const END: u16 = 0xffff;

/// Name, code, and what follows it: `i` a number, `4` a short name, `t` a 32 byte text, `*` any number of these.
const STATEMENTS: &[(&str, u16, &str)] = &[
    ("Spawn", 0, "4"),
    ("MapVisibility", 1, "ii"),
    ("RandomSpawn", 2, "4*"),
    ("CasualSpawn", 3, "i4"),
    ("Capacity", 4, "i"),
    ("AllocEnemy", 5, "i"),
    ("EnemyHistoryDepth", 6, "i"),
    ("Unk06", 6, "i"),
    ("GimmickHistoryDepth", 7, "i"),
    ("Unk07", 7, "i"),
    ("SpawnAlt", 9, "4"),
    ("MapScript", 0x0a, "i"),
    ("BarrierFlag", 0x0b, "ii"),
    ("NaviMap", 0x0e, "i"),
    ("Unk0e", 0x0e, "i"),
    ("MsgWall", 0x11, "i"),
    ("AllocPacket", 0x12, "i"),
    ("Camera", 0x13, "i"),
    ("StatusFlag3", 0x14, ""),
    ("Mission", 0x15, "it"),
    ("Layout", 0x16, "t"),
    ("Bar", 0x16, "t"),
    ("StatusFlag5", 0x17, ""),
    ("AllocEffect", 0x18, "ii"),
    ("Progress", 0x19, "i"),
    ("VisibilityOn", 0x1a, "i*"),
    ("VisibilityOff", 0x1b, "i*"),
    ("Recov", 0x1d, "i"),
    ("Unk1d", 0x1d, "i"),
    ("BattleLevel", 0x1e, "i"),
    ("Unk1e", 0x1e, "i"),
    ("Gacha", 0x1f, "4"),
    ("Unk1f", 0x1f, "4"),
];

fn int(w: &str) -> Res<i64> {
    let n = number(&Yaml::String(w.into())).filter(|n| n.fract() == 0.0);
    n.map(|n| n as i64).ok_or_else(|| format!("{w} is not a whole number"))
}

fn short(w: &str) -> Res<[u8; 2]> {
    let n = int(w)?;
    if (-0x8000..0x10000).contains(&n) { Ok((n as u16).to_le_bytes()) } else { Err(format!("{w} does not fit")) }
}

fn index(names: &str, w: &str) -> Res<i64> {
    let found = names.split(' ').position(|n| n.eq_ignore_ascii_case(w));
    found.map(|i| i as i64).map_or_else(|| int(w), Ok)
}

fn text(w: &str, size: usize) -> Res<Vec<u8>> {
    let mut b = w.trim_matches('"').as_bytes().to_vec();
    if b.len() > size {
        return Err(format!("{w} is longer than {size} bytes"));
    }
    b.resize(size, 0);
    Ok(b)
}

/// Splits on spaces, keeping quoted text together, and drops `#` and `//` comments.
fn words(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() && !rest.starts_with('#') && !rest.starts_with("//") {
        let end = match rest.strip_prefix('"') {
            Some(q) => q.find('"').map_or(rest.len(), |i| i + 2),
            None => rest.find(char::is_whitespace).unwrap_or(rest.len()),
        };
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    out
}

fn statement(w: &[&str]) -> Res<Vec<u8>> {
    let args = &w[1..];
    let (code, body) = match w[0] {
        "Party" if args.len() == 1 => (0x0f, (index(PARTIES, args[0])? as i32).to_le_bytes().to_vec()),
        "Bgm" if args.len() == 2 => {
            let song = |w: &str| if w == "Default" { Ok([0, 0]) } else { short(w) };
            (0x10, [song(args[0])?, song(args[1])?].concat())
        }
        "AreaSettings" if args.len() == 2 => (0x0c, [short(args[0])?, short(args[1])?].concat()),
        name => {
            let (_, code, shape) =
                STATEMENTS.iter().find(|s| s.0 == name).ok_or_else(|| format!("unknown statement {name}"))?;
            let shape = match shape.strip_suffix('*') {
                Some(one) => one.repeat(args.len()),
                None => shape.to_string(),
            };
            if shape.len() != args.len() {
                return Err(format!("{name} takes {} values", shape.len()));
            }
            let mut body = Vec::new();
            for (kind, arg) in shape.chars().zip(args) {
                match kind {
                    'i' => body.extend((int(arg)? as i32).to_le_bytes()),
                    '4' => body.extend(text(arg, 4)?),
                    _ => body.extend(text(arg, 32)?),
                }
            }
            (*code, body)
        }
    };
    let mut out = (code as u16).to_le_bytes().to_vec();
    out.extend((body.len() as u16 / 4).to_le_bytes());
    out.extend(body);
    Ok(out)
}

/// One of the indented lines below `AreaSettings`.
fn setting(w: &[&str]) -> Res<Vec<u8>> {
    let named = |key: &str| {
        let at = w.iter().position(|x| *x == key).ok_or_else(|| format!("{} needs {key}", w[0]))?;
        w.get(at + 1).copied().ok_or_else(|| format!("{key} has no value"))
    };
    let one = |code: u8| -> Res<Vec<u8>> {
        let [_, v] = w else { return Err(format!("{} takes one value", w[0])) };
        Ok([[code, 0], short(v)?].concat())
    };
    Ok(match w[0] {
        "SetEvent" => {
            let name = text(w.get(1).ok_or("SetEvent needs a name")?, 4)?;
            [vec![0, 0], short(named("Type")?)?.to_vec(), name].concat()
        }
        "SetJump" => {
            let world = index(WORLDS, named("World")?)? as u16;
            [
                [1, 0],
                [0, 0],
                short(named("Type")?)?,
                world.to_le_bytes(),
                short(named("Area")?)?,
                short(named("Entrance")?)?,
                short(named("LocalSet")?)?,
                short(named("FadeType")?)?,
            ]
            .concat()
        }
        "SetProgressFlag" => one(2)?,
        "SetMenuFlag" => one(3)?,
        "SetMember" => one(4)?,
        "SetUnk05" => one(5)?,
        "SetInventory" => {
            let mut out = vec![6, 0];
            out.extend((w.len() as u16 - 1).to_le_bytes());
            for item in &w[1..] {
                out.extend((int(item)? as u32).to_le_bytes());
            }
            out
        }
        "SetPartyMenu" => one(7)?,
        "SetUnk08" => one(8)?,
        other => return Err(format!("unknown setting {other}")),
    })
}

fn compile(source: &str) -> Res<Vec<(u16, Vec<u8>)>> {
    let mut programs: Vec<(u16, Vec<u8>)> = Vec::new();
    // Start of the AreaSettings that indented lines add to.
    let mut open = None;
    for (n, line) in source.lines().enumerate() {
        let w = words(line);
        if w.is_empty() {
            continue;
        }
        let at = |e: String| format!("line {}: {e}", n + 1);
        if w[0] == "Program" {
            let id = w.get(1).ok_or("Program has no number".into()).and_then(|w| int(w)).map_err(at)?;
            programs.push((id as u16, vec![]));
            open = None;
            continue;
        }
        let (_, body) = programs.last_mut().ok_or("the script must start with Program")?;
        if w[0].starts_with("Set") {
            let start = open.ok_or("settings must follow AreaSettings").map_err(|e| at(e.into()))?;
            body.extend(setting(&w).map_err(at)?);
            let words = (body.len() - start) as u16 / 4 - 1;
            body[start + 2..start + 4].copy_from_slice(&words.to_le_bytes());
        } else {
            open = (w[0] == "AreaSettings").then_some(body.len());
            body.extend(statement(&w).map_err(at)?);
        }
    }
    Ok(programs)
}

/// Replaces the programs `source` defines and keeps the others.
pub fn patch_script(data: &[u8], source: &str) -> Res<Vec<u8>> {
    let mut programs: Vec<(u16, Vec<u8>)> = Vec::new();
    let mut rest = data;
    while let [a, b, c, d, ..] = *rest {
        let (id, len) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]) as usize);
        if id == END {
            break;
        }
        programs.push((id, rest.get(4..len).ok_or("damaged area script")?.to_vec()));
        rest = &rest[len..];
    }
    for (id, body) in compile(source)? {
        match programs.iter_mut().find(|p| p.0 == id) {
            Some(p) => p.1 = body,
            None => programs.push((id, body)),
        }
    }
    let mut out = Vec::new();
    for (id, body) in &programs {
        let len = u16::try_from(body.len() + 4).map_err(|_| format!("program {id} is too long"))?;
        out.extend(id.to_le_bytes());
        out.extend(len.to_le_bytes());
        out.extend(body);
    }
    out.extend(END.to_le_bytes());
    out.extend([0; 2]);
    Ok(out)
}

pub fn spawns(yaml: &Yaml) -> Res<Vec<u8>> {
    const SPOT: &str = "ObjectId:i PositionX:f PositionY:f PositionZ:f RotationX:f RotationY:f RotationZ:f \
        SpawnType:B SpawnArgument:B Serial:h Argument1:i Argument2:i ReactionCommand:H SpawnDelay:h Command:i \
        SpawnRange:H Level:B Medal:B _:i*3";
    const TRIGGER: &str = "Shape:h Option:h PositionX:f PositionY:f PositionZ:f ScaleX:f ScaleY:f ScaleZ:f \
        RotationX:f RotationY:f RotationZ:f Flags:i Type:h OnBgGroup:h OffBgGroup:h _:h _:i*3";
    let groups = yaml.as_vec().ok_or("expected a list of spawn groups")?;
    let mut out = 2u32.to_le_bytes().to_vec();
    out.extend((groups.len() as u32).to_le_bytes());
    for g in groups {
        let list = |name: &str| g[name].as_vec().map_or(&[][..], |v| v);
        let count = |name: &str| (list(name).len() as u16).to_le_bytes();
        out.extend(pack("Type:B Flag:B Id:h", g)?);
        for name in ["Entities", "EventActivators", "WalkPath", "ReturnParameters", "Signals"] {
            out.extend(count(name));
        }
        out.extend([0; 14]);
        out.extend(pack("Place:B Door:B World:B Unknown:B", &g["Teleport"])?);
        out.extend(pack("Unk20:i Unk24:i _:i", g)?);
        for e in list("Entities") {
            out.extend(pack(SPOT, e)?);
        }
        for e in list("EventActivators") {
            out.extend(pack(TRIGGER, e)?);
        }
        for path in list("WalkPath") {
            let points = path["Positions"].as_vec().map_or(&[][..], |v| v);
            out.extend(pack("Serial:h", path)?);
            out.extend((points.len() as u16).to_le_bytes());
            out.extend(pack("Flag:B Id:B _:h", path)?);
            for p in points {
                out.extend(pack("X:f Y:f Z:f", p)?);
            }
        }
        for e in list("ReturnParameters") {
            out.extend(pack("Id:B Type:B Rate:B EntryType:B Argument04:i Argument08:i Argument0c:i", e)?);
        }
        for e in list("Signals") {
            out.extend(pack("SignalId:H Argument:H Action:B _:B*3", e)?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_one_program_and_keeps_the_rest() {
        let old = patch_script(&[], "Program 1\nSpawn \"b_01\"\nProgram 2\nParty DEFAULT").unwrap();
        let new = patch_script(
            &old,
            "Program 0x2\nAreaSettings 0 -1\n\tSetEvent \"117\" Type 2\n\
             \tSetJump Type 1 World HB Area 26 Entrance 25 LocalSet 0 FadeType 1\n\tSetInventory 300 301\n",
        )
        .unwrap();
        assert_eq!(new[..12], [1, 0, 12, 0, 0, 0, 1, 0, b'b', b'_', b'0', b'1']);
        // Taken from a room file the game accepts.
        let hex: Vec<String> = new[16..].chunks(4).map(|w| w.iter().map(|b| format!("{b:02x}")).collect()).collect();
        assert_eq!(
            hex.join(" "),
            "0c000a00 0000ffff 00000200 31313700 01000000 01000400 1a001900 00000100 06000200 2c010000 2d010000 ffff0000"
        );
    }
}
