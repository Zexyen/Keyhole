//! The original menu's sounds, read from the game's own archive like the covers.
use dinput8::pkg::{Archives, hash, i32_at};

const RATE: usize = 48000;

/// The numbers the samples have in the file.
#[derive(Clone, Copy)]
pub enum Sound {
    /// Moving through the games.
    Cursor = 20,
    /// Moving through the settings and changing one.
    Click = 11,
    Open = 14,
    Start = 8,
    Cancel = 12,
}

/// The bank all of them are in.
pub struct Sounds(Vec<u8>);

pub fn read(archives: &Archives) -> Option<Sounds> {
    Some(Sounds(archives.read(&hash("sound/se0000.win32.scd")).ok()??.data))
}

/// Where a sample starts in one of Square Enix's sound files.
pub fn sample(d: &[u8], number: usize) -> Option<usize> {
    let at = |at: usize| usize::try_from(i32_at(d, at)?).ok();
    // Only two bytes of this are the size of the header.
    let table = at((i32_at(d, 14)? & 0xffff) as usize + 12)?;
    at(table + number * 4).filter(|_| d.starts_with(b"SEDBSSCF"))
}

impl Sounds {
    /// A whole WAV file, as that's what Windows can play from memory.
    pub fn wav(&self, sound: Sound, volume: f32) -> Option<Vec<u8>> {
        let mut sides = self.decode(sound as usize)?;
        if let Sound::Cursor = sound {
            // The original plays this one twice, the second time 50 ms later with left and right swapped.
            let [left, right] = sides.clone();
            for (side, other) in sides.iter_mut().zip([right, left]) {
                for (to, from) in side.iter_mut().skip(RATE / 20).zip(other) {
                    *to += from * 0.85;
                }
            }
        }
        // What the sound table in the same file says.
        let volume = volume * match sound {
            Sound::Click => 0.7,
            Sound::Start => 0.8,
            _ => 1.0,
        };
        // They end in up to a second of silence, and the last one has to finish before the game can start.
        let end = sides.iter().filter_map(|s| s.iter().rposition(|v| v.abs() > 100.0)).max()? + 1;
        let size = end as u32 * 4;
        let mut wav = Vec::with_capacity(44 + size as usize);
        wav.extend(b"RIFF");
        wav.extend((36 + size).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        // 16 bytes that say it's plain 16-bit stereo.
        for (value, bytes) in [(16, 4), (1, 2), (2, 2), (RATE as u32, 4), (RATE as u32 * 4, 4), (4, 2), (16, 2)] {
            wav.extend(&value.to_le_bytes()[..bytes]);
        }
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        for i in 0..end {
            for side in &sides {
                wav.extend(((side[i] * volume) as i16).to_le_bytes());
            }
        }
        Some(wav)
    }

    /// Left and right of a sample in Microsoft's ADPCM. All of them are stereo.
    fn decode(&self, sample: usize) -> Option<[Vec<f32>; 2]> {
        let d = &self.0;
        let number = |at: usize| usize::try_from(i32_at(d, at)?).ok();
        let at = self::sample(d, sample)?;
        let (size, sides, codec, extra) = (number(at)?, number(at + 4)?, number(at + 12)?, number(at + 24)?);
        let block = number(at + 44)? & 0xffff;
        if (sides, codec) != (2, 12) || block < 16 {
            return None;
        }
        let start = at + 32 + extra;
        let mut out = [vec![], vec![]];
        for block in d.get(start..start + size)?.chunks_exact(block) {
            adpcm(block, &mut out);
        }
        Some(out)
    }
}

fn adpcm(block: &[u8], out: &mut [Vec<f32>; 2]) {
    const STEPS: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
    const WEIGHTS: [[i32; 2]; 7] = [[256, 0], [512, -256], [0, 0], [192, 64], [240, 0], [460, -208], [392, -232]];
    let short = |at: usize| i16::from_le_bytes([block[at], block[at + 1]]) as i32;
    let mut state = [0, 1].map(|s| (WEIGHTS[block[s].min(6) as usize], short(2 + s * 2), short(6 + s * 2), short(10 + s * 2)));
    for (side, s) in out.iter_mut().zip(&state) {
        side.extend([s.3 as f32, s.2 as f32]);
    }
    for byte in &block[14..] {
        for (side, half) in [byte >> 4, byte & 15].into_iter().enumerate() {
            let (weights, step, last, before) = &mut state[side];
            // The four bits are a number from -8 to 7.
            let change = (half as i32 ^ 8) - 8;
            let value = ((*last * weights[0] + *before * weights[1]) >> 8) + change * *step;
            (*before, *last) = (*last, value.clamp(-32768, 32767));
            *step = (STEPS[half as usize] * *step >> 8).max(16);
            out[side].push(*last as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_refuses_broken_files() {
        let mut out = [vec![], vec![]];
        // Left uses its last value as it is, right starts at 0 and only adds the changes.
        let mut block = vec![0, 2];
        for v in [16i16, 100, 1000, 0, 900, 0] {
            block.extend(v.to_le_bytes());
        }
        block.extend([0x1f, 0x80]);
        adpcm(&block, &mut out);
        assert_eq!(out[0], [900.0, 1000.0, 1016.0, 888.0]);
        assert_eq!(out[1], [0.0, 0.0, -100.0, 0.0]);

        assert!(Sounds(vec![]).wav(Sound::Open, 1.0).is_none());
        assert!(Sounds(vec![255; 4096]).wav(Sound::Open, 1.0).is_none());
        assert!(Sounds(vec![0; 4096]).wav(Sound::Open, 1.0).is_none());
    }
}
