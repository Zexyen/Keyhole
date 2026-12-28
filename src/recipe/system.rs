//! `listpatch` for the lists in `03system.bin` that are more than one plain table.
use super::lists::{Table, each, edit, fill, numbered, split, warn};
use super::table::{layout, number, world};
use super::{Res, scalar};
use crate::pkg::i32_at;
use std::collections::BTreeSet;
use yaml_rust2::Yaml;

const AREA: &str = "Flags:I Reverb:i SoundEffectBank1:i SoundEffectBank2:i Bgms(BgmField,BgmBattle):H*16 Voice:H \
    NavigationMapItem:H Command:B Reserved:B*11";
const MEMBERS: &str = "WorldId:h CheckStoryFlag:h CheckStoryFlagNegation:h CheckArea:B Padding:B PlayerSize:i \
    FriendSize:i Members:h*18";
const MEMBER_INDICES: &str = "Player:B Friend1:B Friend2:B FriendWorld:B";

const SHOP: Table = Table {
    name: "shop",
    head: 0,
    count: 0,
    keys: &["ShopID"],
    spec: "CommandArgument:H UnlockMenuFlag:H NameID:H ShopKeeperEntityID:H PosX:h PosY:h PosZ:h \
        ExtraInventoryBitMask:B SoundID:B InventoryCount:H ShopID:B Unk19:B InventoryStartIndex:H _:H",
};
const INVENTORY: &str = "UnlockEventID:H ProductCount:H ProductStartIndex:H _:H";

const GROWTH: &str = "HighJumpHeight:f AirDodgeHeight:f AirDodgeSpeed:f AirSlideTime:f AirSlideSpeed:f \
    AirSlideBrake:f AirSlideStopBrake:f AirSlideInvulnerableFrames:f GlideSpeed:f GlideFallRatio:f GlideFallHeight:f \
    GlideFallMax:f GlideAcceleration:f GlideStartHeight:f GlideEndHeight:f GlideTurnSpeed:f \
    DodgeRollInvulnerableFrames:f";
const MOVEMENT: &str = "WalkSpeed:f RunSpeed:f JumpHeight:f TurnSpeed:f HangHeight:f HangMargin:f StunTime:f \
    MpChargeTime:f UpDownSpeed:f DashSpeed:f Acceleration:f Brake:f Subjective:f";
/// The second names are the ones OpenKH's documentation has.
const SETTINGS: &str = "MagicCode:i Unknown:i CeilingStop:f CeilingDisableCommandTime:f HangRangeH|HangeRangeH:f \
    HangRangeL|HangeRangeL:f HangRangeXZ:f FallMax:f BlowBrakeXZ:f BlowMinXZ:f BlowBrakeUp:f BlowUp:f BlowSpeed:f \
    BlowToHitBack:f HitBack:f HitBackSmall:f HitBackToJump:f FlyBlowBrake:f FlyBlowStop:f FlyBlowUpAdjust:f \
    MagicJump:f LockOnRange:f LockOnReleaseRange:f StunRecovery|StunRecov:f StunRecoveryHp|StunRecovHp:f StunRelax:f \
    DriveEnemy|DriveZako:f ChangeTimeEnemy|ChangeTimeZako:f DriveTime:f DriveTimeRelax:f ChangeTimeAddRate:f \
    ChangeTimeSubRate:f MpDriveRate:f MpToMpDrive:f SummonTimeRelax:f SummonPrayTime:f SummonPrayTimeSkip:f \
    AntiFormDriveCount:i AntiFormSubCount:i AntiFormDamageRate:f FinalFormRate:f FinalFormMulRate:f \
    FinalFormMaxRate:f FinalFormSubCount:i AttackDistanceToSpeed:f AlCarpetDashInner:f AlCarpetDashDelay:f \
    AlCarpetDashAcceleration:f AlCarpetDashBrake:f LkDashDriftInner:f LkDashDriftTime:f LkDashAccelerationDrift:f \
    LkDashAccelerationStop:f LkDashDriftSpeed:f LkMagicJump:f MickeyChargeWait:f MickeyDownRate:f MickeyMinRate:f \
    LmSwimSpeed:f LmSwimControl:f LmSwimAcceleration:f LmDolphinAcceleration:f LmDolphinSpeedMax:f \
    LmDolphinSpeedMin:f LmDolphinSpeedMaxDistance:f LmDolphinSpeedMinDistance:f LmDolphinRotationMax:f \
    LmDolphinRotationDistance|LmDolphinRotationDist:f LmDolphinRotationMaxDistance:f LmDolphinDistanceToTime:f \
    LmDolphinTimeMax:f LmDolphinTimeMin:f LmDolphinNearSpeed:f DriveBerserkAttack:i MpHaste:f MpHastera:f \
    MpHastega:f DrawRange:f ComboDamageUp:i ReactionDamageUp:i DamageDrive:f DriveBoost:f FormBoost:f ExpChance:f \
    Defender:i ElementUp:i DamageAspir:f HyperHeal:f CombinationBoost:f PrizeUp:f LuckUp:f ItemUp:i AutoHeal:f \
    SummonBoost:f DriveConvert:f DefenseMaster:f DefenseMasterRatio:i";

/// Which entry each character uses in `prty` and `went`. It's the `NeoMoveset` of their object.
/// OpenKH counts `prty` differently from Donald on, and lands on other characters in this release.
const MOVESETS: &str = "- Sora ValorForm WisdomForm MasterForm FinalForm AntiForm SoraLK SoraLM - - SoraNM - - - - - \
    Donald DonaldLK DonaldNM Goofy GoofyLK GoofyNM Aladdin Auron Mulan Ping Tron Mickey - - Beast Jack Simba Sparrow \
    Riku SparrowHuman SoraTR - - - - - SoraWI - - - - - DonaldTR DonaldWI GoofyTR GoofyWI MagicCarpet LightCycle \
    SoraDie Unknown1 Unknown2 - GummiShip RedRocket - Neverland Session - - LimitForm";

/// Where the entry for `name` starts, from a list of offsets that begins at `list`.
fn moveset(data: &[u8], list: usize, count: usize, name: &Yaml) -> Res<usize> {
    let name = scalar(name).unwrap_or_default();
    let at = MOVESETS.split_whitespace().position(|n| n != "-" && n.eq_ignore_ascii_case(&name));
    let at = at.filter(|i| *i < count).and_then(|i| i32_at(data, list + i * 4)).filter(|o| *o != 0);
    at.map(|o| o as u32 as usize).ok_or_else(|| format!("{name:?} has no entry"))
}

pub fn areas(data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let count = i32_at(data, 4).ok_or("not an area list")? as usize;
    let (heads, _) = split(&data[8..], count, 4)?;
    let mut worlds = Vec::new();
    for h in &heads {
        let (rooms, at) = (u16::from_le_bytes([h[0], h[1]]), u16::from_le_bytes([h[2], h[3]]));
        worlds.push(split(data.get(at as usize..).ok_or("damaged area list")?, rooms as usize, 64)?.0);
    }
    let (fields, size) = layout(AREA);
    let mut unknown = BTreeSet::new();
    for (name, rooms) in yaml.as_hash().ok_or("expected world names")? {
        let world = worlds.get_mut(world(name)? as usize).ok_or_else(|| format!("there is no world {name:?}"))?;
        each(rooms, &fields, &Yaml::BadValue, &mut |id, node| {
            let at = number(id).filter(|n| (0.0..256.0).contains(n)).ok_or("a room has no valid number")? as usize;
            world.resize(world.len().max(at + 1), vec![0; size]);
            let mut new = vec![0; size];
            fill(&mut new, node, &fields, "arif", &mut unknown)?;
            // Mods count on zero meaning "leave it", for each value on its own.
            let mut at_byte = 0;
            for width in [4; 4].into_iter().chain([2; 18]).chain([1; 12]) {
                let value = at_byte..at_byte + width;
                if new[value.clone()].iter().any(|b| *b != 0) {
                    world[at][value.clone()].copy_from_slice(&new[value]);
                }
                at_byte += width;
            }
            Ok(())
        })?;
    }
    warn("arif", &unknown, log);
    let mut out = data[..8].to_vec();
    let mut at = 8 + count * 4;
    for w in &worlds {
        out.extend((w.len() as u16).to_le_bytes());
        out.extend(u16::try_from(at).map_err(|_| "too many rooms")?.to_le_bytes());
        at += w.len() * size;
    }
    out.extend(worlds.concat().concat());
    Ok(out)
}

pub fn members(data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let count = i32_at(data, 4).ok_or("not a member list")? as usize;
    let (mut entries, rest) = split(&data[8..], count, layout(MEMBERS).1)?;
    let (mut indices, rest) = split(rest, 7, 4)?;
    for node in yaml["MemtEntries"].as_vec().map_or(&[][..], |v| v) {
        // These two are only for the recipe. The game wants the world as part of the flag.
        let mut row = node.as_hash().ok_or("expected a member entry")?.clone();
        let flags = ["FlagForWorld", "NegationFlagForWorld"].map(|k| row.remove(&Yaml::String(k.into())));
        numbered(&mut entries, "memt", MEMBERS, "Index", &Yaml::Hash(row), log)?;
        let entry = &mut entries[number(&node["Index"]).unwrap() as usize];
        for (name, at) in flags.iter().zip([2, 4]) {
            if let Some(name) = name.as_ref().filter(|n| scalar(n).is_some_and(|n| !n.trim().is_empty())) {
                let flag = i16::from_le_bytes([entry[at], entry[at + 1]]).wrapping_add((world(name)? as i16).wrapping_mul(1024));
                entry[at..at + 2].copy_from_slice(&flag.to_le_bytes());
            }
        }
    }
    numbered(&mut indices, "memt", MEMBER_INDICES, "Index", &yaml["MemberIndices"], log)?;
    if indices.len() > 7 {
        return Err("MemberIndices go from 0 to 6".into());
    }
    let mut out = data[..4].to_vec();
    out.extend((entries.len() as u32).to_le_bytes());
    out.extend(entries.concat());
    out.extend(indices.concat());
    out.extend(rest);
    Ok(out)
}

/// Shops list inventories, inventories list products, and all products follow once more as the ones that exist.
/// Shops and inventories point at their first one by offset, which recipes give as its number.
pub fn shop(data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let count = |at: usize| data.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let (Some(shops), Some(inventories), Some(products), Some(valid)) = (count(6), count(8), count(10), i32_at(data, 12))
    else {
        return Err("not a shop list".into());
    };
    if !data.starts_with(b"TZSH") {
        return Err("not a shop list".into());
    }
    let (mut shops, rest) = split(&data[16..], shops, 24)?;
    let (mut inventories, rest) = split(rest, inventories, 8)?;
    let (mut products, _) = split(rest, products, 2)?;
    let valid = data.get(valid as usize..).ok_or("damaged shop list")?;
    let (mut valid, rest) = split(valid, valid.len() / 2, 2)?;

    // Turns the pointer at `at` in each row from an offset into a number, or back.
    let point = |rows: &mut [Vec<u8>], at: usize, f: &dyn Fn(usize) -> Option<usize>| -> Res<()> {
        for r in rows {
            let new = f(u16::from_le_bytes([r[at], r[at + 1]]) as usize).and_then(|n| u16::try_from(n).ok());
            r[at..at + 2].copy_from_slice(&new.ok_or("the shop list is damaged or too long")?.to_le_bytes());
        }
        Ok(())
    };
    let starts = |shops: usize, inventories: usize| (16 + shops * 24, 16 + shops * 24 + inventories * 8);
    let (first, second) = starts(shops.len(), inventories.len());
    point(&mut shops, 20, &|o| Some(o.checked_sub(first)? / 8))?;
    point(&mut inventories, 4, &|o| Some(o.checked_sub(second)? / 2))?;

    edit(&SHOP, &mut shops, &yaml["ShopEntryHelpers"], log)?;
    numbered(&mut inventories, "shop", INVENTORY, "InventoryIndex", &yaml["InventoryEntryHelpers"], log)?;
    numbered(&mut products, "shop", "ItemID:H", "ProductIndex", &yaml["ProductEntryHelpers"], log)?;
    numbered(&mut valid, "shop", "ItemID:H", "ProductIndex", &yaml["ValidProductEntryHelpers"], log)?;

    let (first, second) = starts(shops.len(), inventories.len());
    point(&mut shops, 20, &|n| Some(first + n * 8))?;
    point(&mut inventories, 4, &|n| Some(second + n * 2))?;
    let mut out = data[..6].to_vec();
    for n in [shops.len(), inventories.len(), products.len()] {
        out.extend((n as u16).to_le_bytes());
    }
    out.extend(((second + products.len() * 2) as u32).to_le_bytes());
    out.extend([shops, inventories, products, valid].concat().concat());
    out.extend(rest);
    Ok(out)
}

/// 70 offsets, counted in 32-bit words, to lists that start with their own length. Characters can share a list.
pub fn weapons(data: &[u8], yaml: &Yaml) -> Res<Vec<u8>> {
    const COUNT: usize = 70;
    if data.len() % 4 != 0 || data.len() < COUNT * 4 {
        return Err("not a weapon list".into());
    }
    let words: Vec<u32> = data.chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
    let mut starts: Vec<u32> = words[..COUNT].iter().copied().filter(|o| *o != 0).collect();
    starts.sort();
    starts.dedup();
    let mut lists = Vec::new();
    for &s in &starts {
        let len = *words.get(s as usize).filter(|l| **l > 0).ok_or("damaged weapon list")? as usize;
        lists.push(words.get(s as usize + 1..s as usize + len).ok_or("damaged weapon list")?.to_vec());
    }
    for (name, weapons) in yaml.as_hash().ok_or("expected character names")? {
        let start = moveset(data, 0, COUNT, name)? as u32;
        let list = &mut lists[starts.binary_search(&start).unwrap()];
        for (at, object) in weapons.as_hash().ok_or("expected weapon numbers")? {
            let at = number(at).filter(|n| (0.0..65536.0).contains(n)).ok_or("a weapon has no valid number")? as usize;
            list.resize(list.len().max(at + 1), 0);
            list[at] = number(object).ok_or_else(|| format!("{object:?} is not an object id"))? as u32;
        }
    }
    let mut new = Vec::new();
    let mut moved = vec![0];
    for list in &lists {
        moved.push((COUNT + new.len()) as u32);
        new.push(list.len() as u32 + 1);
        new.extend(list);
    }
    let heads = words[..COUNT].iter().map(|o| if *o == 0 { 0 } else { moved[1 + starts.binary_search(o).unwrap()] });
    Ok(heads.chain(new).flat_map(|w| w.to_le_bytes()).collect())
}

/// Movement and combat values, changed in place.
pub fn preferences(kind: &str, data: &[u8], yaml: &Yaml, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let (fields, size) = layout(match kind {
        "fmab" => GROWTH,
        "prty" => MOVEMENT,
        _ => SETTINGS,
    });
    let mut out = data.to_vec();
    let mut unknown = BTreeSet::new();
    let entries = if kind == "fmab" { &yaml["Entries"] } else { yaml };
    each(entries, &fields, &Yaml::BadValue, &mut |id, node| {
        let count = i32_at(data, 0).ok_or("the list is empty")? as usize;
        let at = match kind {
            "fmab" => {
                let level = number(id).filter(|n| (0.0..count as f64).contains(n));
                let at = level.and_then(|n| i32_at(data, 4 + n as usize * 4));
                at.ok_or_else(|| format!("there is no growth level {id:?}"))? as u32 as usize
            }
            "prty" => moveset(data, 4, count, id)?,
            _ => 0,
        };
        let entry = out.get_mut(at..at.saturating_add(size)).ok_or("damaged list")?;
        // Growth levels are written whole, the others only name what they change.
        if kind == "fmab" {
            entry.fill(0);
        }
        fill(entry, node, &fields, kind, &mut unknown)
    })?;
    warn(kind, &unknown, log);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::yaml::load;

    fn words(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn growing_a_shop_list_moves_what_it_points_at() {
        let mut old = b"TZSH".to_vec();
        old.extend(words(&[7, 1, 1, 2, 52, 0]));
        old.extend(words(&[0, 0, 0, 0, 0, 0, 0, 0, 1, 9, 40, 0]));
        old.extend(words(&[0xffff, 2, 48, 0]));
        old.extend(words(&[11, 12, 11, 12]));
        let same = shop(&old, &load("{}").unwrap(), &|_| ()).unwrap();
        assert_eq!(same, old);

        let yaml = "ShopEntryHelpers: [{ShopID: 3, InventoryStartIndex: 1}]\n\
            InventoryEntryHelpers: [{InventoryIndex: 1, ProductCount: 1, ProductStartIndex: 2}]\n\
            ProductEntryHelpers: [{ProductIndex: 2, ItemID: 13}]";
        let new = shop(&old, &load(yaml).unwrap(), &|_| ()).unwrap();
        assert_eq!(new[6..16], words(&[2, 2, 3, 86, 0]));
        assert_eq!((new[36], new[60]), (64, 72));
        assert_eq!(new[64..], words(&[0xffff, 2, 80, 0, 0, 1, 84, 0, 11, 12, 13, 11, 12]));
        assert!(shop(&old[..50], &load("{}").unwrap(), &|_| ()).is_err());
    }

    #[test]
    fn rooms_keep_the_values_a_mod_leaves_at_zero() {
        let mut old = words(&[1, 0, 2, 0, 1, 16, 1, 80]);
        old.extend([5; 128]);
        let new = areas(&old, &load("End of Sea:\n  1: {Flags: NoShadow, Reverb: 0, Command: 9}").unwrap(), &|_| ()).unwrap();
        assert_eq!(new[8..16], words(&[1, 16, 2, 80]));
        assert_eq!(new[16..144], [5; 128]);
        assert_eq!((new[144], new[148], new[196]), (8, 0, 9));
        let new = areas(&old, &load("1:\n  0: {Flags: 1, Reverb: 0}").unwrap(), &|_| ()).unwrap();
        assert_eq!(new[80..88], [1, 0, 0, 0, 5, 5, 5, 5]);
        assert!(areas(&old, &load("Agrabah:\n  0: {Flags: 1}").unwrap(), &|_| ()).is_err());
    }

    #[test]
    fn weapon_lists_grow_and_stay_shared() {
        // Sora's list, which Valor Form shares, then Goofy's.
        let mut old = vec![0u32; 70];
        (old[1], old[2], old[20]) = (70, 70, 72);
        old.extend([2, 100, 2, 200]);
        let old: Vec<u8> = old.iter().flat_map(|w| w.to_le_bytes()).collect();
        let new = weapons(&old, &load("Sora: {2: 7}").unwrap()).unwrap();
        let new: Vec<u32> = new.chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        assert_eq!((new[1], new[2], new[20]), (70, 70, 74));
        assert_eq!(new[70..], [4, 100, 0, 7, 2, 200]);
        assert!(weapons(&old, &load("Donald: {0: 7}").unwrap()).is_err());
    }
}
