//! Plays cutscenes at 60 FPS instead of 30. The games ask for 30 when one starts, and can already scale its speed to the
//! frame rate, so this makes them ask for the frame rate from the settings instead.
use crate::intro::{Change, JMP, NOP_2};

pub fn changes(game: &str) -> &'static [Change] {
    match game {
        // It asks for 30 when the camera's zoom isn't 1.0, which is only during cutscenes.
        "kh1" => &[
            ("7a 02 74 02 8b df 8b cb e8 ?? ?? ?? ?? e8 ?? ?? ?? ?? 48 8b 5c 24", 4, NOP_2),
            ("7a 02 74 02 8b df 8b cb e8 ?? ?? ?? ?? e8 ?? ?? ?? ?? 0f 28 74 24", 4, NOP_2),
        ],
        // It already plays a few at 60, so this takes that branch for all of them.
        "kh2" => &[
            ("75 1c b9 01 00 00 00 e8 ?? ?? ?? ?? 83 0f 02 41 8b c6", 0, JMP),
            ("75 1e b9 01 00 00 00 e8 ?? ?? ?? ?? 83 0f 02 8b c6", 0, JMP),
            ("75 0c b9 01 00 00 00 e8 ?? ?? ?? ?? eb 0e 33 d2 33 c9 e8 ?? ?? ?? ?? e8 ?? ?? ?? ?? 83 0b 02 b8", 0, JMP),
            ("75 0c b9 01 00 00 00 e8 ?? ?? ?? ?? eb 0e 33 d2 33 c9 e8 ?? ?? ?? ?? e8 ?? ?? ?? ?? 83 0b 02 33 c0", 0, JMP),
        ],
        // 1 is 30 FPS and 2 is what the settings say.
        "bbs" => &[
            // push 2; pop rcx
            ("b9 14 00 00 00 e8 ?? ?? ?? ?? 48 8d 15 ?? ?? ?? ?? 41 8b ce e8", 17, &[0x6a, 2, 0x59]),
            ("b9 14 00 00 00 e8 ?? ?? ?? ?? 48 8d 15 ?? ?? ?? ?? b9 01 00 00 00 e8", 18, &[2]),
            // A movie also asks for 30 and nothing resets that, so the rest of the cutscene would stay at it.
            // There's no room for the 2 where it's needed, so it goes in edi, over a check that was just done before it.
            // mov edi, 2; jmp past the check
            ("bb 01 00 00 00 48 85 c0 74 12 44 39 b8 1c 01 00 00 75 2f", 5, &[0xbf, 2, 0, 0, 0, 0xeb, 0x10]),
            // mov ecx, edi
            ("8b cb e8 ?? ?? ?? ?? 8b cb e8 ?? ?? ?? ?? 89 5c 24 30 44 89 7c 24 34", 0, &[0x8b, 0xcf]),
            ("48 8d 15 ?? ?? ?? ?? b9 01 00 00 00 e8 ?? ?? ?? ?? b9 01 00 00 00 48 83 c4 28 e9", 8, &[2]),
        ],
        // Whether the room's number is from 2000 to 2999, the only ones at 30. I haven't come across one in the game yet.
        "recom" => &[("85 c0 74 17 e8 ?? ?? ?? ?? 48 8b cb e8 ?? ?? ?? ?? 48 83 c4 20 5b e9 ?? ?? ?? ?? e8 ?? ?? ?? ?? 48 8b cb e8", 2, JMP)],
        // 2 is 30 FPS and 5 is what the settings say.
        "kh3d" => &[
            ("63 21 e8 ?? ?? ?? ?? 33 c9 88 43 20 e8 ?? ?? ?? ?? 4c 8d 05 ?? ?? ?? ?? b2 02", 25, &[5]),
            ("21 01 e8 ?? ?? ?? ?? 33 c9 88 43 20 e8 ?? ?? ?? ?? 4c 8d 05 ?? ?? ?? ?? b2 02", 25, &[5]),
        ],
        _ => &[],
    }
}
