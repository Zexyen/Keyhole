//! Sends the music to the speakers.
use crate::collections::ITEMS;
use crate::music::{self, Mixer, RATE};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle, sleep};
use std::time::Duration;
use windows_sys::Win32::Media::Audio::*;

/// 50 ms, with four of them queued so the music doesn't stutter when the computer is busy.
const PIECE: usize = RATE as usize / 20 * 2;

pub struct Player {
    // Without it both threads end.
    mixer: Option<Arc<Mutex<Mixer>>>,
    wanted: Sender<usize>,
    output: Option<JoinHandle<()>>,
}

impl Player {
    /// Takes the folders of both collections, if they're there.
    pub fn new(folders: [Option<PathBuf>; 2], volume: f32) -> Self {
        let mixer = Arc::new(Mutex::new(Mixer::new(volume)));
        let (wanted, selected) = channel();
        let to = Arc::downgrade(&mixer);
        thread::spawn(move || {
            while let Ok(mut game) = selected.recv() {
                // Waits until someone stops at a game, instead of loading all the ones they pass on the way.
                while let Ok(next) = selected.recv_timeout(Duration::from_millis(150)) {
                    game = next;
                }
                let Some(mixer) = to.upgrade() else { return };
                if !mixer.lock().unwrap().select(game) {
                    continue;
                }
                let folder = ITEMS[game].home.and_then(|h| folders[h].as_ref());
                let tune = folder.zip(ITEMS[game].music.as_ref()).and_then(|(f, m)| music::open(f, m));
                if let Some(tune) = tune {
                    mixer.lock().unwrap().add(game, tune);
                }
            }
        });
        let from = Arc::downgrade(&mixer);
        let output = Some(thread::spawn(move || output(from)));
        Self { mixer: Some(mixer), wanted, output }
    }

    pub fn select(&self, game: usize) {
        let _ = self.wanted.send(game);
    }

    pub fn change(&self, change: impl FnOnce(&mut Mixer)) {
        if let Some(mixer) = &self.mixer {
            change(&mut mixer.lock().unwrap());
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.mixer = None;
        // The original menu can run while this program waits for it, and has its own music.
        let _ = self.output.take().map(JoinHandle::join);
    }
}

fn output(mixer: Weak<Mutex<Mixer>>) {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let size = size_of::<WAVEHDR>() as u32;
    unsafe {
        let mut device = std::ptr::null_mut();
        // The menu works without music too, on a computer without speakers.
        if waveOutOpen(&mut device, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) != 0 {
            return;
        }
        let mut pieces = [const { [0i16; PIECE] }; 4];
        let mut headers = pieces.each_mut().map(|p| WAVEHDR {
            lpData: p.as_mut_ptr().cast(),
            dwBufferLength: PIECE as u32 * 2,
            ..std::mem::zeroed()
        });
        let pieces = headers.each_ref().map(|h| h.lpData.cast::<i16>());
        for header in &mut headers {
            waveOutPrepareHeader(device, header, size);
            header.dwFlags |= WHDR_DONE;
        }
        while let Some(mixer) = mixer.upgrade() {
            for (header, piece) in headers.iter_mut().zip(pieces) {
                // Windows sets this when it has played it.
                if (&raw const header.dwFlags).read_unaligned() & WHDR_DONE != 0 {
                    mixer.lock().unwrap().mix(std::slice::from_raw_parts_mut(piece, PIECE));
                    waveOutWrite(device, header, size);
                }
            }
            drop(mixer);
            sleep(Duration::from_millis(10));
        }
        waveOutReset(device);
        for header in &mut headers {
            waveOutUnprepareHeader(device, header, size);
        }
        waveOutClose(device);
    }
}
