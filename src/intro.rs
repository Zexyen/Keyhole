//! Takes the games straight to their main menu, without the logos, drawings and movie before it.
//! Their own code can already skip each of these, when a button is pressed or you come back to the title, so this
//! only changes the checks for that. It's found by its bytes, so other releases should work if that code didn't change.

/// The code to look for, where `??` is any byte, then how far into it the change goes and what to write there.
pub type Change = (&'static str, usize, &'static [u8]);

pub const JMP: &[u8] = &[0xeb];
pub const NOP_2: &[u8] = &[0x66, 0x90];
const NOP_5: &[u8] = &[0x0f, 0x1f, 0x44, 0, 0];
const NOP_6: &[u8] = &[0x66, 0x0f, 0x1f, 0x44, 0, 0];

pub fn changes(game: &str) -> &'static [Change] {
    match game {
        // The title goes through numbered steps. 3 loads the first logo and 0x17 the menu.
        "kh1" => &[("ba dc 00 00 00 b9 cc 01 00 00 e8 ?? ?? ?? ?? c7 05 ?? ?? ?? ?? 03 00 00 00 e9", 21, &[0x17])],
        "kh2" => &[
            // Whether the game just started, which is when it shows the logos.
            (
                "8b 05 ?? ?? ?? ?? c1 e8 02 24 01 c3 cc cc cc cc 0f b6 05 ?? ?? ?? ?? 24 01 c3",
                16,
                // xor eax, eax; ret
                &[0x31, 0xc0, 0xc3],
            ),
            // Whether a button was pressed during the drawings.
            ("83 c0 f4 83 f8 01 77 ?? 8b 47 08 48 a9 04 04 00 00 74 ?? 48 8b 0d", 17, NOP_2),
        ],
        "bbs" => &[
            // The first title is only the logos, and the movie plays before the second one.
            ("66 89 7c 24 28 48 89 7c 24 20 85 c9 48 8b cb 75 ?? 48 8d 15 ?? ?? ?? ?? e8 ?? ?? ?? ?? 40 88 bb bc 00 00 00", 15, JMP),
            // Whether a button was pressed during the drawings.
            ("0f b7 d0 48 8b cb e8 ?? ?? ?? ?? 85 c0 74 ?? 80 bb bc 00 00 00 03 7c", 13, NOP_2),
            // The first title also leaves out the music, as it's normally only the logos. This jumps to where the music
            // starts instead of past it, which is still after the movie.
            ("84 c0 0f 84 78 01 00 00 40 84 f6 0f 85 16 01 00 00", 4, &[0x1f]),
        ],
        "recom" => &[
            // Whether it was told to leave out the logos.
            ("80 bb dc 00 00 00 00 48 89 7c 24 30 48 8d bb 28 01 00 00 75", 19, JMP),
            // Whether a button was pressed during the drawings.
            ("b9 00 58 30 00 e8 ?? ?? ?? ?? 85 c0 0f 84 ?? ?? ?? ?? 8b 8b 98 00 00 00", 12, NOP_6),
        ],
        "kh3d" => &[
            // The first title is only the logos, and the movie plays before the second one.
            ("39 35 ?? ?? ?? ?? bb 05 00 00 00 66 41 0f 44 dc 66 89 9f 58 01 00 00", 11, NOP_5),
            ("ff c0 89 05 ?? ?? ?? ?? 41 3b c4 77 ?? 44 88 a7 5f 01 00 00 b8 2d 00 00 00", 11, JMP),
        ],
        _ => &[],
    }
}

/// What to write where in the game's loaded exe. Nothing unless all of it is there exactly once.
pub fn find(image: &[u8], changes: &[Change]) -> Option<Vec<(usize, &'static [u8])>> {
    let int = |o: usize| crate::pkg::i32_at(image, o).map(|n| n as u32 as usize);
    let pe = int(0x3c)?;
    // Only the code. Birth by Sleep has 270 MB of memory after it.
    let start = int(pe + 44)?;
    let code = image.get(start..start + int(pe + 28)?)?;
    let place = |(pattern, at, new): &Change| {
        let bytes: Vec<_> = pattern.split(' ').map(|b| u8::from_str_radix(b, 16).ok()).collect();
        let same = |w: &&[u8]| bytes.iter().zip(*w).all(|(b, c)| b.is_none_or(|b| b == *c));
        let mut found = code.windows(bytes.len()).enumerate().filter(|(_, w)| same(&w)).map(|(i, _)| start + i + at);
        found.next().filter(|_| found.next().is_none()).map(|i| (i, *new))
    };
    changes.iter().map(place).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An exe with nothing but this code.
    fn exe(code: &[u8]) -> Vec<u8> {
        let mut image = vec![0; 0x100];
        image[0x3c] = 0x40;
        image[0x40 + 28..0x40 + 32].copy_from_slice(&(code.len() as u32).to_le_bytes());
        image[0x40 + 45] = 1;
        image.extend(code);
        image
    }

    #[test]
    fn changes_all_or_nothing() {
        for (g, changes) in crate::games::GAMES.iter().flat_map(|g| [(g, changes(g.id)), (g, crate::cutscenes::changes(g.id))]) {
            let code = |c: &Change| c.0.split(' ').map(|b| u8::from_str_radix(b, 16).unwrap_or(0x5a)).collect::<Vec<_>>();
            let all: Vec<_> = changes.iter().map(code).collect();
            let found = find(&exe(&all.concat()), changes).unwrap();
            assert!(!found.is_empty() && found.len() == all.len(), "{}", g.id);
            assert_eq!(found[0].0, 0x100 + changes[0].1);
            assert_eq!(find(&exe(&all[1..].concat()), changes), None, "one is missing");
            assert_eq!(find(&exe(&[all.concat(), all[0].clone()].concat()), changes), None, "one is there twice");
        }
        assert_eq!(find(b"MZ", changes("kh2")), None);
    }
}
