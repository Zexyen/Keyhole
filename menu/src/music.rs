//! The title music of each game, which fades over to the next one's. Read from the games' own files like the covers.
use crate::sound::sample;
use dinput8::pkg::{Archives, i32_at};
use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Timestamp;

pub const RATE: u32 = 48000;
/// How long a fade takes, in seconds.
const FADE: f32 = 0.85;

pub enum Source {
    /// The folder in `Image` that the archive is in, its name, and the file's name as the archive has it.
    Archive(&'static str, &'static str, u128),
    /// A video to play the sound of.
    Video(&'static str),
}

pub struct Tune {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    /// Where it goes on after the end, so it doesn't play the intro again.
    start: i64,
    /// How much of it goes by in one sample of the output.
    step: f64,
    /// What is decoded, and how far in the next sample is.
    block: Vec<[f32; 2]>,
    at: f64,
}

pub fn open(game: &Path, source: &Source) -> Option<Tune> {
    match source {
        Source::Video(path) => Tune::new(Box::new(File::open(game.join(path)).ok()?), 0),
        Source::Archive(folder, name, file) => {
            let file = Archives::open(&game.join("Image").join(folder), name).ok()?.read(&file.to_be_bytes()).ok()??;
            // KH1 has the music next to the file instead of in it.
            let asset = || file.assets.iter().find(|a| a.name.starts_with("music"))?.unpack().ok();
            let data = if file.data.starts_with(b"SEDBSSCF") { file.data } else { asset()? };
            let (ogg, start) = unwrap(&data)?;
            Tune::new(Box::new(Cursor::new(ogg)), start)
        }
    }
}

/// The Ogg Vorbis file in one of Square Enix's sound files, and the sample it loops back to.
fn unwrap(data: &[u8]) -> Option<(Vec<u8>, i64)> {
    let number = |at: usize| usize::try_from(i32_at(data, at)?).ok();
    let at = sample(data, 0)?;
    let (size, codec, info) = (number(at)?, number(at + 12)?, at + 32);
    let (version, key) = (*data.get(info)?, *data.get(info + 2)?);
    let (seek, header) = (number(info + 16)?, number(info + 20)?);
    let from = info + 32 + seek;
    if (codec, version) != (6, 2) || header > data.len() {
        return None;
    }
    let mut ogg = data.get(from..(from + header + size).min(data.len()))?.to_vec();
    // Only the header is scrambled.
    ogg.iter_mut().take(header).for_each(|b| *b ^= key);
    let text = String::from_utf8_lossy(ogg.get(..header)?);
    let digits = text.split("LoopStart=").nth(1).map(|t| t.chars().take_while(char::is_ascii_digit).collect::<String>());
    Some((ogg, digits.and_then(|d| d.parse().ok()).unwrap_or(0)))
}

impl Tune {
    fn new(source: Box<dyn MediaSource>, start: i64) -> Option<Self> {
        let stream = MediaSourceStream::new(source, Default::default());
        let (format, meta) = (FormatOptions::default(), MetadataOptions::default());
        let reader = symphonia::default::get_probe().probe(&Hint::new(), stream, format, meta).ok()?;
        let track = reader.first_track_known_codec(TrackType::Audio)?;
        let codec = track.codec_params.as_ref()?.audio()?;
        let decoder = symphonia::default::get_codecs().make_audio_decoder(codec, &AudioDecoderOptions::default()).ok()?;
        let (track, step) = (track.id, codec.sample_rate? as f64 / RATE as f64);
        Some(Self { reader, decoder, track, start, step, block: vec![[0.0; 2]], at: 0.0 })
    }

    /// Replaces the block with the next one. Its last sample stays, as the one after it is a mix of both.
    fn decode(&mut self) -> Option<()> {
        self.at -= (self.block.len() - 1) as f64;
        self.block.drain(..self.block.len() - 1);
        let mut looped = false;
        while self.block.len() < 2 {
            let Ok(Some(packet)) = self.reader.next_packet() else {
                // Twice without any sound in between would go on forever.
                if std::mem::replace(&mut looped, true) {
                    return None;
                }
                let to = SeekTo::Timestamp { ts: Timestamp::new(self.start), track_id: self.track };
                self.reader.seek(SeekMode::Accurate, to).ok()?;
                self.decoder.reset();
                continue;
            };
            if packet.track_id != self.track {
                continue;
            }
            let Ok(sound) = self.decoder.decode(&packet) else { continue };
            let sides = sound.spec().channels().count();
            let mut samples: Vec<f32> = vec![];
            sound.copy_to_vec_interleaved(&mut samples);
            // It can only go back to the start of a packet, which is a little before the loop.
            let early = if looped { (self.start - packet.pts.get()).max(0) as usize } else { 0 };
            // KH2's has two more for the speakers in the back.
            self.block.extend(samples.chunks_exact(sides).skip(early).map(|s| [s[0], s[1.min(sides - 1)]]));
        }
        Some(())
    }
}

/// The samples for the left and right speaker. It only ends if the file is broken.
impl Iterator for Tune {
    type Item = [f32; 2];

    fn next(&mut self) -> Option<[f32; 2]> {
        while self.at as usize + 1 >= self.block.len() {
            self.decode()?;
        }
        let (i, part) = (self.at as usize, self.at.fract() as f32);
        self.at += self.step;
        Some([0, 1].map(|s| self.block[i][s] + (self.block[i + 1][s] - self.block[i][s]) * part))
    }
}

struct Voice {
    game: usize,
    tune: Box<dyn Iterator<Item = [f32; 2]> + Send>,
    gain: f32,
}

/// Plays the music of the selected game, and the ones before it until they have faded out.
pub struct Mixer {
    voices: Vec<Voice>,
    selected: Option<usize>,
    pub volume: f32,
    fade: f32,
}

impl Mixer {
    pub fn new(volume: f32) -> Self {
        Self { voices: vec![], selected: None, volume, fade: FADE }
    }

    /// Fades out everything else. Says whether the music of this game still has to be added.
    pub fn select(&mut self, game: usize) -> bool {
        self.selected = Some(game);
        self.voices.iter().all(|v| v.game != game)
    }

    pub fn add(&mut self, game: usize, tune: impl Iterator<Item = [f32; 2]> + Send + 'static) {
        self.voices.push(Voice { game, tune: Box::new(tune), gain: 0.0 });
    }

    pub fn stop(&mut self, seconds: f32) {
        (self.selected, self.fade) = (None, seconds);
    }

    /// Fills a piece of the output, left and right in turns.
    pub fn mix(&mut self, out: &mut [i16]) {
        let step = 1.0 / (self.fade * RATE as f32);
        for out in out.chunks_exact_mut(2) {
            let mut sum = [0.0; 2];
            self.voices.retain_mut(|v| {
                let on = self.selected == Some(v.game);
                v.gain = (v.gain + if on { step } else { -step }).clamp(0.0, 1.0);
                let Some(sample) = v.tune.next().filter(|_| v.gain > 0.0) else { return false };
                sum = [0, 1].map(|s| sum[s] + sample[s] * v.gain);
                true
            });
            for (out, sum) in out.iter_mut().zip(sum) {
                *out = (sum * self.volume * i16::MAX as f32) as i16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::{COLLECTIONS, ITEMS};

    /// The loudest sample while it plays for some seconds.
    fn play(mixer: &mut Mixer, seconds: f32) -> i16 {
        let mut out = vec![0; (seconds * RATE as f32) as usize * 2];
        mixer.mix(&mut out);
        *out.iter().max().unwrap()
    }

    #[test]
    fn the_music_fades_over() {
        let mut m = Mixer::new(1.0);
        assert!(m.select(1));
        m.add(1, std::iter::repeat([0.5, 0.0]));
        assert!(play(&mut m, FADE / 2.0) < 8300, "it starts quietly");
        assert!((16300..16400).contains(&play(&mut m, FADE)));
        assert!(!m.select(1), "it's already playing");

        // Halfway both play, and together they are never louder than one.
        assert!(m.select(2));
        m.add(2, std::iter::repeat([0.5, 0.0]));
        assert!((16300..16400).contains(&play(&mut m, FADE / 2.0)));
        assert_eq!(m.voices.len(), 2);
        // Going back before it's gone goes on with the same one.
        assert!(!m.select(1));
        play(&mut m, FADE);
        assert_eq!(m.voices.iter().map(|v| v.game).collect::<Vec<_>>(), [1]);

        m.volume = 0.5;
        assert!((8150..8200).contains(&play(&mut m, 0.1)));
        m.add(3, std::iter::empty());
        m.stop(0.2);
        play(&mut m, 0.3);
        assert!(m.voices.is_empty() && play(&mut m, 0.1) == 0);
    }

    #[test]
    fn finds_the_music_in_a_sound_file() {
        let mut d = vec![0; 0x200];
        d[..8].copy_from_slice(b"SEDBSSCF");
        let header = b"OggS LoopStart=1234\0";
        let numbers = [(14, 0xffff << 16 | 48), (48 + 12, 0x60), (0x60, 0x80), (0x80, 10), (0x80 + 4, 2), (0x80 + 12, 6), (0xa0 + 16, 8), (0xa0 + 20, header.len())];
        for (at, n) in numbers {
            d[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
        }
        d[0xa0] = 2;
        d[0xa2] = 0x55;
        for (to, from) in d[0xa0 + 32 + 8..].iter_mut().zip(header) {
            *to = from ^ 0x55;
        }
        let (ogg, start) = unwrap(&d).unwrap();
        assert!(ogg.starts_with(header) && ogg.len() == header.len() + 10 && start == 1234);
        for cut in 0..0xd0 {
            assert!(unwrap(&d[..cut]).is_none(), "{cut}");
        }
    }

    /// Needs both collections, with KEYHOLE_LIBRARY as the folder they're in.
    #[test]
    #[ignore]
    fn every_game_has_music_that_loops() {
        let library = std::env::var("KEYHOLE_LIBRARY").unwrap();
        for item in ITEMS.iter().filter(|i| i.home.is_some()) {
            let game = Path::new(&library).join(COLLECTIONS[item.home.unwrap()].folder);
            let mut tune = open(&game, item.music.as_ref().unwrap()).expect(item.title);
            let loud = |t: &mut Tune| t.take(RATE as usize * 20).map(|s| s[0].abs()).fold(0.0, f32::max);
            assert!(loud(&mut tune) > 0.01, "{}", item.title);
            // Skips to near the end, so it has to loop.
            let length = tune.reader.tracks().iter().find(|t| t.id == tune.track).unwrap().duration.unwrap().get() as i64;
            let to = SeekTo::Timestamp { ts: Timestamp::new(length * 99 / 100), track_id: tune.track };
            tune.reader.seek(SeekMode::Accurate, to).unwrap();
            tune.decoder.reset();
            assert!(loud(&mut tune) > 0.01, "{} after the end", item.title);
        }
    }
}
