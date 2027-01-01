//! The covers and button icons of the original menu, read from the game's own archive so Keyhole doesn't have to ship them.
use dinput8::pkg::{Archives, hash, i32_at};
use std::path::Path;

/// Where a picture is in its file.
pub struct Frame {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
    /// How much to show when there's no room for all of it. Nearly the same shape in both collections.
    pub cover: usize,
}

/// The icons are 34 wide, with a pixel of room around them.
const ICON: usize = 36;

pub struct Art {
    width: usize,
    pixels: Vec<u8>,
}

pub fn open(game: &Path, name: &str) -> Option<Archives> {
    Archives::open(&game.join("Image"), name).ok()
}

pub fn cover(archives: &Archives, name: &str, frame: &Frame) -> Option<Art> {
    let file = archives.read(&hash(&format!("uk/tim2/title/title_{name}.tm2"))).ok()??;
    parse(file.data, frame.left + frame.width, frame.top + frame.height)
}

pub fn icons(archives: &Archives) -> Option<Art> {
    parse(archives.read(&hash("uk/font/Icon.tm2")).ok()??.data, 1024, 1024)
}

/// A TIM2 file with one picture of plain RGBA. Anything else isn't a file this was made for.
fn parse(mut data: Vec<u8>, least_width: usize, least_height: usize) -> Option<Art> {
    // The sizes are two 16-bit numbers in one, after a file header of 16 bytes.
    let size = i32_at(&data, 36)? as u32;
    let (width, height) = ((size & 0xffff) as usize, (size >> 16) as usize);
    let plain = data.starts_with(b"TIM2") && data[35] == 3;
    if !plain || width < least_width || height < least_height || data.len() < 64 + width * height * 4 {
        return None;
    }
    data.drain(..64);
    Some(Art { width, pixels: data })
}

impl Art {
    /// A mix of the four pixels a place is between, from red to alpha. Places are in 1/256 of a pixel.
    fn pixel(&self, x: usize, y: usize) -> [u32; 4] {
        let (fx, fy) = (x % 256, y % 256);
        let at = (y / 256 * self.width + x / 256) * 4;
        let below = at + self.width * 4;
        [0, 1, 2, 3].map(|c| {
            let p = |i: usize| self.pixels[i + c] as usize;
            let (a, b) = (p(at) * (256 - fx) + p(at + 4) * fx, p(below) * (256 - fx) + p(below + 4) * fx);
            ((a * (256 - fy) + b * fy) >> 16) as u32
        })
    }

    /// Puts an icon on a canvas that is `stride` wide. Icons are `ICON` wide and high.
    pub fn icon(&self, from: (usize, usize), canvas: &mut [u32], stride: usize, x: usize, y: usize, size: usize) {
        for row in 0..size {
            for column in 0..size {
                let place = |i: usize, start: usize| start * 256 + i * ICON * 256 / size;
                let [r, g, b, a] = self.pixel(place(column, from.0), place(row, from.1));
                let Some(pixel) = canvas.get_mut((y + row) * stride + x + column) else { return };
                // Solid is 128 here, like on the PS2.
                let a = a.min(128);
                let one = |shift: u32, new: u32| ((*pixel >> shift & 255) * (128 - a) + new * a) / 128 << shift;
                *pixel = one(16, r) | one(8, g) | one(0, b);
            }
        }
    }

    /// Scales a part of the frame, its start and width, to fill a place on a canvas that is `stride` wide.
    pub fn draw(&self, frame: &Frame, part: (usize, usize), canvas: &mut [u32], stride: usize, x: usize, width: usize) {
        let height = canvas.len() / stride;
        let place = |i: usize, from: usize, to: usize| ((i * 2 + 1) * from * 128 / to).saturating_sub(128).min((from - 1) * 256);
        let columns: Vec<_> = (0..width).map(|i| (frame.left + part.0) * 256 + place(i, part.1, width)).collect();
        for (row, line) in canvas.chunks_exact_mut(stride).enumerate() {
            let y = frame.top * 256 + place(row, frame.height, height);
            for (pixel, &x) in line[x..x + width].iter_mut().zip(&columns) {
                let [r, g, b, _] = self.pixel(x, y);
                *pixel = r << 16 | g << 8 | b;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_fills_its_place_and_nothing_else() {
        const FRAME: Frame = Frame { left: 16, top: 44, width: 1262, height: 920, cover: 692 };
        let (width, height) = (2048usize, 1024usize);
        let mut file = vec![0; 64];
        file[..4].copy_from_slice(b"TIM2");
        file[35] = 3;
        file[36..40].copy_from_slice(&(width as u32 | (height as u32) << 16).to_le_bytes());
        // The cover is red and what's right of it is blue.
        for i in 0..width * height {
            file.extend(if i % width < FRAME.left + FRAME.cover { [200, 0, 0, 255] } else { [0, 0, 100, 255] });
        }
        let parse = |file| parse(file, FRAME.left + FRAME.width, FRAME.top + FRAME.height);
        assert!(parse(file[..file.len() - 1].to_vec()).is_none(), "cut off");
        assert!(parse(b"TIM2".to_vec()).is_none() && parse(vec![0; 64]).is_none());
        let art = parse(file).unwrap();
        for height in [400, 1440] {
            let mut canvas = vec![7; 300 * height];
            art.draw(&FRAME, (0, 691), &mut canvas, 300, 100, 200);
            for line in canvas.chunks_exact(300) {
                assert!(line[..100].iter().all(|p| *p == 7) && line[100..].iter().all(|p| *p == 200 << 16));
            }
            art.draw(&FRAME, (0, FRAME.width), &mut canvas, 300, 0, 300);
            assert_eq!((canvas[0], canvas[299]), (200 << 16, 100));
            art.draw(&FRAME, (700, 500), &mut canvas, 300, 0, 300);
            assert!(canvas.iter().all(|p| *p == 100), "a part that starts further in");
        }
        let mut canvas = vec![7; 50 * 50];
        art.icon((FRAME.left + 100, FRAME.top), &mut canvas, 50, 10, 10, 20);
        assert_eq!((canvas[9 * 50 + 10], canvas[10 * 50 + 9], canvas[10 * 50 + 10]), (7, 7, 200 << 16));
        art.icon((FRAME.left, FRAME.top), &mut canvas, 50, 10, 40, 20);
    }
}
