//! `listpatch`: edits rows of the game's stat tables by id.
use super::table::{Field, layout, number};
use super::{Res, scalar};
use crate::pkg::i32_at;
use std::collections::BTreeSet;
use yaml_rust2::Yaml;

struct Table {
    name: &'static str,
    /// Byte offset where rows start. The row count sits before it.
    head: usize,
    keys: &'static [&'static str],
    spec: &'static str,
}

const OBJECT_BITS: [&str; 8] =
    ["NoApdx", "Before", "FixColor", "Fly", "Scissoring", "IsPirate", "WallOcclusion", "Hift"];
const CHARACTERS: &str = "- Sora Donald Goofy Mickey Auron PingMulan Aladdin Sparrow Beast Jack Simba Tron Riku";
const LEVEL: &str = "Exp:i Strength:B Magic:B Defense:B Ap:B SwordAbility:H ShieldAbility:H StaffAbility:H Padding:H";
const STATS: &str = "Id:H Ability:H Attack:B Magic:B Defense:B AbilityPoints:B Unknown08:B FireResistance:B \
    IceResistance:B LightningResistance:B DarkResistance:B Unknown0d:B GeneralResistance:B Unknown:B";

const TABLES: &[Table] = &[
    Table {
        name: "enmp",
        head: 8,
        keys: &["Id"],
        spec: "Id:H Level:H Health:H*32 MaxDamage:H MinDamage:H PhysicalWeakness:H FireWeakness:H IceWeakness:H \
            ThunderWeakness:H DarkWeakness:H LightWeakness:H GeneralWeakness:H Experience:H Prize:H BonusLevel:H",
    },
    Table {
        name: "przt",
        head: 8,
        keys: &["Id"],
        spec: "Id:H SmallHpOrbs:B BigHpOrbs:B BigMoneyOrbs:B MediumMoneyOrbs:B SmallMoneyOrbs:B SmallMpOrbs:B \
            BigMpOrbs:B SmallDriveOrbs:B BigDriveOrbs:B _:B Item1:H Item1Percentage:h Item2:H Item2Percentage:h \
            Item3:H Item3Percentage:h",
    },
    Table {
        name: "bons",
        head: 8,
        keys: &["RewardId", "CharacterId"],
        spec: "RewardId:B CharacterId:B HpIncrease:B MpIncrease:B DriveGaugeUpgrade:B ItemSlotUpgrade:B \
            AccessorySlotUpgrade:B ArmorSlotUpgrade:B BonusItem1:H BonusItem2:H Padding|Unknown0c:i",
    },
    Table {
        name: "plrp",
        head: 8,
        keys: &["Id", "Character"],
        spec: "Id:H Character:B Hp:B Mp:B Ap:B Strength:B Magic:B Defense:B ArmorSlotMax:B AccessorySlotMax:B \
            ItemSlotMax:B Items:H*32 Padding:B*52",
    },
    Table {
        name: "fmlv",
        head: 8,
        keys: &["FormId", "FormLevel"],
        spec: "FormLevel:l FormId:u GrowthAbilityLevel:l AntiRate:u Ability:H Experience:i",
    },
    Table {
        name: "cmd",
        head: 8,
        keys: &["Id"],
        spec: "Id:H Execute:H Argument:h SubMenu:b CmdIcon:B MessageId:i Flags:I Range:f Dir:f DirRange:f Cost:B \
            CmdCamera:B Priority:B CmdReceiver:B Time:H Require:H Mark:B CmdAction:B ReactionCount:H DistRange:H \
            Score:H DisableForm:H Group:B Reserve:B",
    },
    Table {
        name: "trsr",
        head: 4,
        keys: &["Id"],
        spec: "Id:H ItemId:H Type:B World:B Room:B RoomChestIndex:B EventId:H OverallChestIndex:H",
    },
    Table {
        name: "item",
        head: 8,
        keys: &["Id"],
        spec: "Id:H Type:B Flag0:B Flag1:B Rank:B StatEntry:H Name:H Description:H ShopBuy:H ShopSell:H Command:H \
            Slot:H Picture:H Icon1:B Icon2:B",
    },
    Table {
        name: "objentry",
        head: 8,
        keys: &["ObjectId"],
        spec: "ObjectId:I ObjectType:B SubType:B DrawPriority:B WeaponJoint:B ModelName:s*32 AnimationName:s*32 \
            Flags|Flag:H ObjectTargetType|TargetType:B Padding:B NeoStatus:H NeoMoveset:H Weight:f SpawnLimiter:B \
            Page:B ObjectShadowSize|ShadowSize:B ObjectForm|CommandMenuOption:B SpawnObject1:H SpawnObject2:H \
            SpawnObject3:H SpawnObject4:H",
    },
    Table { name: "localset", head: 8, keys: &["ProgramId"], spec: "ProgramId:H MapNumber:H" },
    Table { name: "sklt", head: 8, keys: &["CharacterId"], spec: "CharacterId:I Bone1:H Bone2:H" },
    Table {
        name: "atkp",
        head: 8,
        keys: &["Id", "SubId", "Switch"],
        spec: "SubId:H Id:H Type:B CriticalAdjust:B Power:H Team:B Element:B EnemyReaction:B EffectOnHit:B \
            KnockbackStrength1:h KnockbackStrength2:h Unknown:h Flags:B RefactSelf:B RefactOther:B ReflectedMotion:B \
            ReflectHitBack:h ReflectAction:i ReflectHitSound:i ReflectRC:H ReflectRange:B ReflectAngle:b \
            DamageEffect:B Switch:B Interval:H FloorCheck:B DriveDrain:B RevengeDamage:B AttackTrReaction:B \
            ComboGroup:B RandomEffect:B Kind:B HpDrain:B",
    },
    Table {
        name: "magc",
        head: 8,
        keys: &["Id", "Level", "World"],
        spec: "Id:B Level:B World:B _:B FileName:s*32 Item:H Command:H GroundMotion:h GroundBlend:h FinishMotion:h \
            FinishBlend:h AirMotion:h AirBlend:h Voice:b VoiceFinisher:b VoiceSelf:b _:B",
    },
    Table {
        name: "limt",
        head: 8,
        keys: &["Id"],
        spec: "Id:B Character:B Summon:B Group:B FileName:s*32 SpawnId:I Command:H Limit:H World:B Padding:B*19",
    },
    Table {
        name: "btlv",
        head: 8,
        keys: &["Id"],
        spec: "Id:i ProgressFlag:i WorldZZ:B WorldOfDarkness:B TwilightTown:B DestinyIslands:B HollowBastion:B \
            BeastCastle:B OlympusColiseum:B Agrabah:B LandOfDragons:B HundredAcreWoods:B PrideLands:B Atlantica:B \
            DisneyCastle:B TimelessRiver:B HalloweenTown:B WorldMap:B PortRoyal:B SpaceParanoids:B \
            TheWorldThatNeverWas:B Padding:B*5",
    },
];

pub fn patch(kind: &str, data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let kind = kind.to_lowercase();
    match kind.as_str() {
        "lvup" => return levels(data, yaml, log),
        "libretto" => return libretto(data, yaml),
        _ => (),
    }
    let table = TABLES.iter().find(|t| t.name == kind).ok_or(format!("list type {kind} is not supported"))?;
    if kind != "item" {
        return rows(table, data, yaml, log);
    }
    // Items are followed by a second table holding their stats.
    let split = 8 + 24 * i32_at(data, 4).ok_or("not an item table")? as usize;
    let (items, stats) = data.split_at_checked(split).ok_or("damaged item table")?;
    let mut out = rows(table, items, &yaml["Items"], log)?;
    out.extend(rows(&Table { name: "stats", head: 8, keys: &["Id"], spec: STATS }, stats, &yaml["Stats"], log)?);
    Ok(out)
}

/// Rows can be a plain list or grouped under ids and names. `id` is the nearest name above a row.
fn each<'a>(node: &'a Yaml, fields: &[Field], id: &'a Yaml, f: &mut dyn FnMut(&'a Yaml, &'a Yaml) -> Res<()>) -> Res<()> {
    match node {
        Yaml::Array(a) => a.iter().try_for_each(|n| each(n, fields, id, f)),
        Yaml::Hash(h) if h.keys().any(|k| k.as_str().is_some_and(|k| fields.iter().any(|x| x.named(k)))) => f(id, node),
        Yaml::Hash(h) => h.iter().try_for_each(|(k, n)| each(n, fields, k, f)),
        Yaml::BadValue | Yaml::Null => Ok(()),
        other => Err(format!("expected a row, found {other:?}")),
    }
}

fn fill(rec: &mut [u8], node: &Yaml, fields: &[Field], table: &str, unknown: &mut BTreeSet<String>) -> Res<()> {
    for f in fields {
        let v = f.yaml(node);
        if !v.is_badvalue() {
            f.set(rec, v, table)?;
        }
    }
    for k in node.as_hash().unwrap().keys().filter_map(|k| k.as_str()) {
        if let Some(bit) = OBJECT_BITS.iter().position(|b| *b == k && table == "objentry") {
            let flags = fields.iter().find(|f| f.named("Flags")).unwrap().off;
            let on = node[k].as_bool().ok_or(format!("{k} must be true or false"))?;
            rec[flags] = rec[flags] & !(1 << bit) | (on as u8) << bit;
        } else if !fields.iter().any(|f| f.named(k)) && !["InsertBefore", "InsertAfter", "Description"].contains(&k) {
            unknown.insert(k.into());
        }
    }
    Ok(())
}

fn warn(table: &str, unknown: &BTreeSet<String>, log: &dyn Fn(&str)) {
    if !unknown.is_empty() {
        log(&format!("{table}: ignored unknown fields {unknown:?}"));
    }
}

fn rows(t: &Table, data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let (fields, size) = layout(t.spec);
    let old = match t.head {
        4 => i32_at(data, 0).map(|v| v >> 16),
        _ => i32_at(data, 4),
    }
    .ok_or("table is empty")? as usize;
    let end = t.head + old * size;
    let mut recs: Vec<Vec<u8>> =
        data.get(t.head..end).ok_or("damaged table")?.chunks(size).map(|r| r.to_vec()).collect();
    let keys: Vec<&Field> = t.keys.iter().map(|k| fields.iter().find(|f| f.named(k)).unwrap()).collect();
    // The game may search sorted tables by halving, so new rows must not break the order.
    let sorted = recs.is_sorted_by_key(|r| keys[0].get(r));
    let mut unknown = BTreeSet::new();
    each(yaml, &fields, &Yaml::BadValue, &mut |id, node| {
        // Encoding the ids first makes them comparable with the bytes in the table.
        let mut fresh = vec![0; size];
        let mut wanted = Vec::new();
        for (i, k) in keys.iter().enumerate() {
            let v = k.yaml(node);
            let v = if i == 0 && v.is_badvalue() { id } else { v };
            if !v.is_badvalue() {
                k.set(&mut fresh, v, t.name)?;
                wanted.push((*k, k.get(&fresh)));
            }
        }
        if !wanted.first().is_some_and(|(k, _)| std::ptr::eq(*k, keys[0])) {
            return Err(format!("a row has no {}", t.keys[0]));
        }
        let find = |recs: &[Vec<u8>], wanted: &[(&Field, i64)]| {
            recs.iter().position(|r| wanted.iter().all(|(k, v)| k.get(r) == *v))
        };
        let at = find(&recs, &wanted).unwrap_or_else(|| {
            let near = |name: &str| {
                let n = number(&node[name]).filter(|n| *n != 0.0)?;
                find(&recs, &[(keys[0], n as i64)])
            };
            let last = if sorted { recs.partition_point(|r| keys[0].get(r) <= wanted[0].1) } else { recs.len() };
            let at = near("InsertBefore").or(near("InsertAfter").map(|i| i + 1)).unwrap_or(last);
            recs.insert(at, fresh);
            at
        });
        // Mods write whole rows for these, and count on what they leave out being zero.
        if matches!(t.name, "item" | "stats" | "objentry") {
            recs[at].fill(0);
            for k in &keys {
                k.set(&mut recs[at], if k.yaml(node).is_badvalue() { id } else { k.yaml(node) }, t.name)?;
            }
        }
        fill(&mut recs[at], node, &fields, t.name, &mut unknown)
    })?;
    warn(t.name, &unknown, log);
    let mut out = data[..t.head].to_vec();
    match t.head {
        4 => out[2..4].copy_from_slice(&(recs.len() as u16).to_le_bytes()),
        _ => out[4..8].copy_from_slice(&(recs.len() as u32).to_le_bytes()),
    }
    out.extend(recs.concat());
    out.extend(&data[end..]);
    Ok(out)
}

fn levels(data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let (fields, size) = layout(LEVEL);
    let mut out = data.to_vec();
    let mut unknown = BTreeSet::new();
    for (who, rows) in yaml.as_hash().ok_or("expected character names")? {
        let who = scalar(who).unwrap_or_default();
        let index = CHARACTERS.split(' ').position(|c| c == who).ok_or(format!("unknown character {who}"))?;
        let start = i32_at(data, 8 + index * 4).ok_or("damaged level table")? as usize * 4;
        let count = i32_at(data, start).ok_or("damaged level table")? as i64;
        each(rows, &fields, &Yaml::BadValue, &mut |id, node| {
            let level = if node["Level"].is_badvalue() { id } else { &node["Level"] };
            let level = number(level).map(|l| l as i64).filter(|l| (1..=count).contains(l)).ok_or(format!("{who}: no such level"))?;
            let at = start + 4 + (level as usize - 1) * size;
            fill(out.get_mut(at..at + size).ok_or("damaged level table")?, node, &fields, "lvup", &mut unknown)
        })?;
    }
    unknown.remove("Character");
    unknown.remove("Level");
    warn("lvup", &unknown, log);
    Ok(out)
}

/// A table of ids pointing at zero-terminated lists of text boxes.
fn libretto(data: &[u8], yaml: &Yaml) -> Res<Vec<u8>> {
    let count = i32_at(data, 4).ok_or("not a libretto")? as usize;
    let mut entries = Vec::new();
    for row in data.get(8..8 + count * 8).ok_or("damaged libretto")?.chunks(8) {
        let mut at = i32_at(row, 4).unwrap() as usize;
        let mut boxes = Vec::new();
        while i32_at(data, at).ok_or("damaged libretto")? != 0 {
            boxes.extend(data.get(at..at + 8).ok_or("damaged libretto")?);
            at += 8;
        }
        entries.push((row[..4].to_vec(), boxes));
    }
    for node in yaml.as_vec().ok_or("expected a list")? {
        let head = super::table::pack("TalkMessageId:H Type:H", node)?;
        let mut boxes = Vec::new();
        for b in node["Contents"].as_vec().ok_or("Contents is missing")? {
            boxes.extend(super::table::pack("CodeType:H Unknown:H TextId:I", b)?);
        }
        match entries.iter_mut().find(|e| e.0[..2] == head[..2]) {
            Some(e) => *e = (head, boxes),
            None => {
                let id = |e: &(Vec<u8>, Vec<u8>)| u16::from_le_bytes([e.0[0], e.0[1]]);
                let new = (head, boxes);
                let at = entries.partition_point(|e| id(e) < id(&new));
                entries.insert(at, new);
            }
        }
    }
    let mut out = data[..4].to_vec();
    out.extend((entries.len() as u32).to_le_bytes());
    let mut at = 8 + entries.len() * 8;
    for (head, boxes) in &entries {
        out.extend(head);
        out.extend((at as u32).to_le_bytes());
        at += boxes.len() + 4;
    }
    for (_, boxes) in &entries {
        out.extend(boxes);
        out.extend([0; 4]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::yaml::load;

    #[test]
    fn rows_are_found_added_and_kept_apart() {
        let quiet = &|_: &str| ();
        // Two treasures. Only the item changes, and an unknown id becomes a new row.
        let old = [3, 0, 2, 0, 1, 0, 9, 9, 0, 2, 3, 4, 5, 5, 6, 6, 2, 0, 8, 8, 1, 2, 3, 4, 5, 5, 6, 6];
        let new = patch("trsr", &old, &load("2: {ItemId: 0x0101}\n0: {ItemId: 5, Type: Event}").unwrap(), quiet).unwrap();
        assert_eq!(new[..4], [3, 0, 3, 0]);
        assert_eq!(new[4..16], [0, 0, 5, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(new[16..30], old[4..18]);
        assert_eq!(new[30..], [1, 1, 1, 2, 3, 4, 5, 5, 6, 6]);

        // The level is the low half of the shared byte and the form is the high half.
        let old = [2, 0, 0, 0, 1, 0, 0, 0, 0x52, 0x31, 0, 0, 0, 0, 0, 0];
        let yaml = "Final:\n- {FormId: 5, FormLevel: 2, GrowthAbilityLevel: 4, Experience: 7}";
        let new = patch("fmlv", &old, &load(yaml).unwrap(), quiet).unwrap();
        assert_eq!(new[4..], [1, 0, 0, 0, 0x52, 0x34, 0, 0, 7, 0, 0, 0]);

        assert!(patch("trsr", &old[..2], &load("2: {ItemId: 1}").unwrap(), quiet).is_err());
        assert!(patch("fmlv", &new, &load("- {FormId: 99, FormLevel: 1}").unwrap(), quiet).is_err());
    }
}
