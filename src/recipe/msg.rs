//! `kh2msg`: replaces lines of text.
use super::table::number;
use super::{Res, scalar};
use crate::pkg::i32_at;
use std::collections::BTreeMap;
use yaml_rust2::Yaml;

/// The game's font sheet in order, starting at code 0x20. `\u{0}` marks symbols with no character.
const FONT: &str = "\0\0\0\0\0\0\0\0\0\0\0+\0×ABCDEFGHIJKLMNOPQRSTUVWXYZ!?%/※、。.,;:…\0–~\u{2019}\0\0()「」『』“”[]<>-—\0\0\
\0\0\0\0\0\0\0\0\0\0ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩ\0αβγ\0\0ⅪⅫ&#®▴▾▸◂\0\0\00123456789abcdefghijklmnopqrstuvwxyzŒœßàáâäèéêëìíîïñòóôöùúûü°\0»«\
ÀÁÂÄÈÉÊËÌÍÎÏÑÒÓÔÖÙÚÛÜ¡¿Çç\0\0`´\"'★☆■□▲△●○♪♫→←↑↓·♥";

/// OpenKH's icon names, spelled as in its `MsgSerializer.cs`, each run counting up from its first code.
/// Codes 207 to 217 are blank. The dynamic ones follow the controller in use.
const ICONS: &[(usize, &str)] = &[
    (0, "item-consumable item-tent item-key ability-unequip weapon-keyblade weapon-staff weapon-shield armor magic \
         material exclamation-mark question-mark auto-equip ability-equip weapon-keyblade-equip weapon-staff-equip \
         weapon-shield-equip accessory magic-nocharge party button-select button-start button-dpad tranquil remembrance \
         form ai-mode-frequent ai-mode-moderate ai-mode-rare ai-settings button-r1 button-r2 button-l1 button-l2 \
         button-triangle button-cross button-square button-circle gem-dark gem-blaze gem-frost gem-lightning gem-power \
         gem-lucid gem-dense gem-twilight gem-mythril gem-bright gem-energy gem-serenity gem-orichalcum rank-s rank-a \
         rank-b rank-c gumi-brush gumi-blueprint gumi-ship gumi-block gumi-gear xb-analog xb-dpad-updown \
         xb-dpad-leftright xb-dpad-up xb-dpad-down xb-dpad-left xb-dpad-right ps-triangle ps-cross ps-square ps-circle \
         ps-r1 ps-r2 ps-l1 ps-l2 ps-r3 ps-l3 ps-analog-right ps-analog-left ps-touchpad ps-options ps-dpad ps-analog \
         ps-dpad-updown ps-dpad-leftright ps-dpad-up ps-dpad-down ps-dpad-left ps-dpad-right gen-1 gen-2 gen-3 gen-4 \
         gen-r1 gen-r2 gen-l1 gen-l2 gen-select gen-start xb-left-analog-up xb-left-analog-down xb-left-analog-left \
         xb-left-analog-right xb-right-analog-up xb-right-analog-down xb-right-analog-left xb-right-analog-right \
         ps-left-analog-up ps-left-analog-down ps-left-analog-left ps-left-analog-right kb-a kb-b kb-c kb-d kb-e kb-f \
         kb-g kb-h kb-i kb-j kb-k kb-l kb-m kb-n kb-o kb-p kb-q kb-r kb-s kb-t kb-u kb-v kb-w kb-x kb-y kb-z \
         kb-left-shift kb-right-shift kb-left-ctrl kb-right-crtl kb-left-alt kb-right-alt kb-enter kb-backspace \
         kb-space kb-esc kb-insert kb-delete kb-1 kb-2 kb-3 kb-4 kb-5 kb-6 kb-7 kb-8 kb-9 kb-0 kb-numpad-1 kb-numpad-2 \
         kb-numpad-3 kb-numpad-4 kb-numpad-5 kb-numpad-6 kb-numpad-7 kb-numpad-8 kb-numpad-9 kb-numpad-0 \
         kb-numpad-divide kb-numpad-multiply kb-numpad-minus kb-numpad-plus kb-numpad-period kb-up kb-down kb-left \
         kb-right kb-f1 kb-f2 kb-f3 kb-f4 kb-f5 kb-f6 kb-f7 kb-f8 kb-f9 kb-f10 kb-f11 kb-f12 mouse-left-click \
         mouse-right-click mouse-middle-click mouse-extra-click1 mouse-extra-click2 mouse-up mouse-down mouse-left \
         mouse-right mouse-scroll-up mouse-scroll-down mouse-neutral ps-right-analog-up ps-right-analog-down \
         ps-right-analog-left ps-right-analog-right hash"),
    (218, "dynamic-cross dynamic-circle dynamic-circle-jp dynamic-cross-jp dynamic-square dynamic-triangle dynamic-l1 \
         dynamic-r1 dynamic-l2 dynamic-r2 dynamic-l3 dynamic-r3 dynamic-select dynamic-start dynamic-left-analog \
         dynamic-right-analog dynamic-analog dynamic-dpad dynamic-dpad-up-down dynamic-dpad-left-right dynamic-dpad-up \
         dynamic-dpad-down dynamic-dpad-left dynamic-dpad-right dynamic-left-analog-up dynamic-left-analog-down \
         dynamic-left-analog-left dynamic-left-analog-right dynamic-right-analog-up dynamic-right-analog-down \
         dynamic-right-analog-left dynamic-right-analog-right"),
];

fn encode(text: &str) -> Res<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("{:") {
            let end = rest.find('}').ok_or("a { is never closed")?;
            command(&rest[2..end], &mut out)?;
            rest = &rest[end + 1..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        out.push(match c {
            ' ' => 1,
            '\n' => 2,
            '\r' => continue,
            'æ' => 0xb5,
            _ => match FONT.chars().position(|f| f == c && c != '\0') {
                Some(i) => 0x20 + i as u8,
                None => return Err(format!("the Western font has no {c:?}")),
            },
        });
    }
    out.push(0);
    Ok(out)
}

fn command(text: &str, out: &mut Vec<u8>) -> Res<()> {
    let bad = || format!("text command {{:{text}}} is not supported");
    let mut words = text.split_whitespace();
    let name = words.next().ok_or_else(bad)?;
    let args: Vec<&str> = words.collect();
    let hex = |s: &str| u8::from_str_radix(s, 16).map_err(|_| bad());
    let bytes = || args.iter().map(|a| hex(a)).collect::<Res<Vec<u8>>>();
    let mut push = |code: u8, args: Vec<u8>, count: usize| {
        out.push(code);
        out.extend(&args);
        if args.len() == count { Ok(()) } else { Err(bad()) }
    };
    match (name, &args[..]) {
        ("reset", []) => push(3, vec![], 0),
        ("clear", []) => push(0x10, vec![], 0),
        ("color", [c]) => {
            let c = c.trim_start_matches('#');
            let c = u32::from_str_radix(c, 16).ok().filter(|_| c.len() == 8).ok_or_else(bad)?;
            push(7, c.to_be_bytes().into(), 4)
        }
        ("icon", [i]) => {
            let place = |names: &str| names.split_whitespace().position(|n| n == *i);
            let code = ICONS.iter().find_map(|(first, names)| Some((first + place(names)?) as u8));
            let code = code.or_else(|| number(&Yaml::String(i.to_string())).map(|n| n as u8));
            push(9, vec![code.ok_or_else(bad)?], 1)
        }
        ("scale", [n]) => push(0x0a, vec![n.parse().map_err(|_| bad())?], 1),
        ("width", [n]) => push(0x0b, vec![n.parse().map_err(|_| bad())?], 1),
        ("delay", _) => push(0x14, bytes()?, 2),
        ("chardelay", _) => push(0x15, bytes()?, 2),
        ("unk", _) => {
            out.extend(bytes()?);
            Ok(())
        }
        _ => {
            out.push(hex(name.strip_prefix("unk").ok_or_else(bad)?)?);
            out.extend(bytes()?);
            Ok(())
        }
    }
}

pub fn patch(data: &[u8], yaml: &Yaml, language: &str, log: &dyn Fn(&str)) -> Res<Vec<u8>> {
    let count = i32_at(data, 4).ok_or("not a text table")? as usize;
    let table = data.get(8..8 + count * 8).ok_or("damaged text table")?;
    let mut lines: BTreeMap<u32, usize> = BTreeMap::new();
    for row in table.chunks(8) {
        lines.insert(i32_at(row, 0).unwrap() as u32, i32_at(row, 4).unwrap() as usize);
    }
    // Old text stays where it is and new text goes after it.
    let mut text = data[8 + count * 8..].to_vec();
    let mut failed = Vec::new();
    for node in yaml.as_vec().ok_or("expected a list of lines")? {
        let id = number(&node["id"]).ok_or("a line has no id")? as u32;
        let Some(line) = scalar(&node[language]) else { continue };
        match encode(&line) {
            Ok(b) => {
                lines.insert(id, 8 + count * 8 + text.len());
                text.extend(b);
            }
            Err(e) => failed.push(format!("{id} ({e})")),
        }
    }
    if let Some(first) = failed.first() {
        log(&format!("{} lines keep their old text, first: {first}", failed.len()));
    }
    let shift = (lines.len() - count.min(lines.len())) * 8;
    let mut out = data[..4].to_vec();
    out.extend((lines.len() as u32).to_le_bytes());
    for (id, off) in lines {
        out.extend(id.to_le_bytes());
        out.extend(((off + shift) as u32).to_le_bytes());
    }
    out.extend(text);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_the_game_font() {
        // Byte values read from the game's own text.
        assert_eq!(encode("Az0! ?").unwrap(), [0x2e, 0xb3, 0x90, 0x48, 1, 0x49, 0]);
        assert_eq!(encode("-'¡ñÚ♥").unwrap(), [0x66, 0xee, 0xe5, 0xc3, 0xe2, 0xfe, 0]);
        assert_eq!(encode("{:color #FF000080}a\n").unwrap(), [7, 0xff, 0, 0, 0x80, 0x9a, 2, 0]);
        assert!(encode("ひ").is_err() && encode("{:color #é}").is_err() && encode("{:").is_err());
    }

    #[test]
    fn icons_have_openkhs_codes() {
        let code = |name: &str| encode(&format!("{{:icon {name}}}")).map(|b| b[1]);
        // The names the randomizer's seed hash picks from.
        let hash = "item-consumable item-tent item-key ability-unequip weapon-keyblade weapon-staff weapon-shield armor \
            magic material exclamation-mark question-mark accessory party ai-mode-frequent ai-mode-moderate ai-mode-rare \
            ai-settings rank-s rank-a rank-b rank-c gumi-brush gumi-blueprint gumi-ship gumi-block gumi-gear";
        let want = (0..12).chain([17, 19]).chain(26..30).chain(51..60);
        assert!(hash.split_whitespace().map(|n| code(n).unwrap()).eq(want));
        let ends = ["hash", "dynamic-cross", "dynamic-l1", "dynamic-right-analog-right", "0x3b"];
        assert_eq!(ends.map(|n| code(n).unwrap()), [206, 218, 224, 249, 59]);
        assert!(code("no-such-icon").is_err());
    }

    #[test]
    fn new_ids_keep_the_table_sorted_and_offsets_right() {
        let old = [1u32, 2, 5, 24, 9, 26].iter().flat_map(|v| v.to_le_bytes()).chain([0x9a, 0, 0x9b, 0]).collect::<Vec<_>>();
        let yaml = &crate::recipe::yaml::load("- {id: 7, en: c}\n- {id: 9, en: d}").unwrap();
        let new = patch(&old, yaml, "en", &|_| ()).unwrap();
        let line = |i: usize| (i32_at(&new, 8 + i * 8).unwrap(), new[i32_at(&new, 12 + i * 8).unwrap() as usize]);
        assert_eq!([line(0), line(1), line(2)], [(5, 0x9a), (7, 0x9c), (9, 0x9d)]);
    }
}
