//! `imgd`, `imgz` and `fac`: PNG to the game's own image format.
use super::Res;
use crate::pkg::i32_at;

/// `swizzled` stores the pixels in the order the PS2's memory had them, which some of the game's images use.
pub fn imgd(source: &[u8], swizzled: bool) -> Res<Vec<u8>> {
    if source.starts_with(b"IMGD") {
        return Ok(source.to_vec());
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(source));
    let indexed = decoder.read_header_info().map_err(|e| e.to_string())?.color_type == png::ColorType::Indexed;
    decoder.set_transformations(match indexed {
        true => png::Transformations::IDENTITY,
        false => png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    });
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("the image is too large")?];
    let frame = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    let (w, h) = (frame.width as usize, frame.height as usize);
    if !w.is_power_of_two() || !h.is_power_of_two() || w > 1024 || h > 1024 {
        return Err(format!("{w}x{h}: both sides must be a power of two up to 1024"));
    }
    if !indexed {
        // Greyscale comes out as two bytes per pixel. The order of truecolour pixels never changes.
        if frame.color_type == png::ColorType::GrayscaleAlpha {
            pixels = pixels.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect();
        }
        return Ok(pack((w, h), 0, swizzled, &pixels, &[]));
    }

    let bits = frame.bit_depth as usize;
    let four = bits <= 4;
    if swizzled && (w % 128 != 0 || h % if four { 128 } else { 64 } != 0) {
        return Err(format!("{w}x{h} is too small to be swizzled"));
    }
    let mut data = vec![0; w * h >> four as usize];
    for y in 0..h {
        for x in 0..w {
            let byte = pixels[y * frame.line_size + x * bits / 8];
            let color = byte >> (8 - bits - x * bits % 8) & (0xff >> (8 - bits)) as u8;
            let at = match (swizzled, four) {
                (false, _) => y * w + x,
                (true, false) => swizzle8(x, y, w * 2),
                (true, true) => swizzle4(x, y, w * 2),
            };
            // With 16 colours the lower half of a byte is the first pixel.
            data[at >> four as usize] |= if four { color << (4 * (at & 1)) } else { color };
        }
    }
    let info = reader.info();
    let mut palette = vec![0; if four { 64 } else { 1024 }];
    let alpha = info.trns.as_deref().unwrap_or(&[]);
    let colors = info.palette.as_deref().ok_or("PNG has no palette")?.chunks_exact(3);
    for (i, rgb) in colors.take(palette.len() / 4).enumerate() {
        // The PS2 stores the middle two blocks of 8 of every 32 colours swapped, and calls 128 opaque.
        let at = if four { i } else { i & !0x18 | (i & 8) << 1 | (i & 16) >> 1 } * 4;
        palette[at..at + 3].copy_from_slice(rgb);
        palette[at + 3] = (alpha.get(i).copied().unwrap_or(255) as u16).div_ceil(2) as u8;
    }
    Ok(pack((w, h), if four { 0x14 } else { 0x13 }, swizzled, &data, &palette))
}

/// Where a pixel of a 256 colour image goes when it's sent to the PS2 as if it was truecolour, `stride` bytes wide.
fn swizzle8(x: usize, y: usize, stride: usize) -> usize {
    let bit = |v: usize, i: usize| v >> i & 1;
    let p = bit(x, 0) << 2
        | bit(x, 1) << 4
        | (bit(x, 2) ^ bit(y, 1) ^ bit(y, 2)) << 5
        | bit(x, 3) << 1
        | bit(y, 0) << 3
        | bit(y, 1);
    word(x / 16, y / 16, y, p >> 2, stride) + (p & 3)
}

/// The same for 16 colours, counted in half bytes.
fn swizzle4(x: usize, y: usize, stride: usize) -> usize {
    let bit = |v: usize, i: usize| v >> i & 1;
    let p = bit(x, 0) << 3
        | bit(x, 1) << 5
        | (bit(x, 2) ^ bit(y, 1) ^ bit(y, 2)) << 6
        | bit(x, 3) << 1
        | bit(x, 4) << 2
        | bit(y, 0) << 4
        | bit(y, 1);
    let (block_x, block_y) = (x / 128 * 8 + y / 16 % 8, y / 128 * 4 + x / 32 % 4);
    word(block_x, block_y, y, p >> 3, stride) * 2 + (p & 7)
}

/// The byte where word `q` of a column starts. Blocks are 8 by 8 words, columns 8 by 2.
fn word(block_x: usize, block_y: usize, y: usize, q: usize, stride: usize) -> usize {
    let (x, row) = (q & 1 | (q >> 2) << 1, q >> 1 & 1);
    (block_y * 8 + (y >> 2 & 3) * 2 + row) * stride + (block_x * 8 + x) * 4
}

fn pack((w, h): (usize, usize), format: u16, swizzled: bool, pixels: &[u8], palette: &[u8]) -> Vec<u8> {
    let mut out = b"IMGD".to_vec();
    let len = pixels.len() as u32;
    for v in [0x100, 64, len, 64 + len, palette.len() as u32, u32::MAX] {
        out.extend(v.to_le_bytes());
    }
    let (pow_w, pow_h) = (w.ilog2() as u16, h.ilog2() as u16);
    let (clut_w, clut_h, clut_format, kind, clut_kind) = match format {
        0 => (16, 16, 0x13, 3, 0),
        0x14 => (8, 2, 0, 4, 3),
        _ => (16, 16, 0, 5, 3),
    };
    let flags = if swizzled { 7 } else { 3 };
    for v in [
        w as u16, h as u16, pow_w, pow_h, w as u16 / 64, format, 0xffff, 0xffff, clut_w, clut_h, 1, clut_format, kind,
        clut_kind, 0, 0, flags, 0,
    ] {
        out.extend(v.to_le_bytes());
    }
    out.extend(pixels);
    out.extend(palette);
    out
}

/// Swaps image `index` of an IMGZ and keeps the others. An index past the end adds the image.
pub fn replace(imgz: &[u8], index: usize, image: Vec<u8>) -> Res<Vec<u8>> {
    if !imgz.is_empty() && !imgz.starts_with(b"IMGZ") {
        return Err("the original is not an image list".into());
    }
    let count = i32_at(imgz, 12).unwrap_or(0) as u32 as usize;
    let mut images = Vec::new();
    for i in 0..count {
        let at = |o: usize| i32_at(imgz, 16 + i * 8 + o).map(|v| v as usize).ok_or("damaged image list");
        let (off, len) = (at(0)?, at(4)?);
        images.push(imgz.get(off..off.saturating_add(len)).ok_or("damaged image list")?);
    }
    match images.get_mut(index) {
        Some(old) => *old = &image,
        None => images.push(&image),
    }
    let mut out = b"IMGZ".to_vec();
    for v in [0x100, 16, images.len() as u32] {
        out.extend(v.to_le_bytes());
    }
    let head = (16 + images.len() * 8).next_multiple_of(16).max(i32_at(imgz, 16).unwrap_or(0) as usize);
    let mut off = head;
    for i in &images {
        out.extend((off as u32).to_le_bytes());
        out.extend((i.len() as u32).to_le_bytes());
        off += i.len();
    }
    out.resize(head, 0);
    out.extend(images.concat());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(color);
        e.set_depth(depth);
        if color == png::ColorType::Indexed {
            e.set_palette(vec![1, 2, 3, 4, 5, 6]);
        }
        e.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn every_kind_of_png_becomes_an_image() {
        use png::{BitDepth::*, ColorType::*};
        let body = |w, h, color, depth, data: &[u8]| imgd(&png(w, h, color, depth, data), false).unwrap()[64..].to_vec();
        assert_eq!(body(2, 1, Rgb, Eight, &[1, 2, 3, 4, 5, 6]), [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(body(2, 1, Grayscale, Eight, &[9, 8]), [9, 9, 9, 255, 8, 8, 8, 255]);
        // Fewer than 16 colours still use the 16 colour format, first pixel in the lower half.
        assert_eq!(body(4, 1, Indexed, Four, &[0x10, 0x01])[..10], [0x01, 0x10, 1, 2, 3, 128, 4, 5, 6, 128]);
        assert_eq!(body(8, 1, Indexed, One, &[0b10000001])[..4], [0x01, 0, 0, 0x10]);
        assert_eq!(body(2, 1, Indexed, Eight, &[1, 0])[..6], [1, 0, 1, 2, 3, 128]);

        // Swizzling moves pixels around without losing any.
        for (h, swizzle) in [(64, swizzle8 as fn(usize, usize, usize) -> usize), (128, swizzle4)] {
            let mut seen: Vec<_> = (0..256 * h).map(|i| swizzle(i % 256, i / 256, 512)).collect();
            seen.sort();
            assert!(seen.into_iter().eq(0..256 * h));
        }
        assert!(imgd(&png(64, 64, Indexed, Eight, &[0; 4096]), true).is_err());
    }

    #[test]
    fn image_lists_grow_from_nothing() {
        let one = replace(&[], 0, vec![1; 16]).unwrap();
        assert_eq!(one[16..24], [32, 0, 0, 0, 16, 0, 0, 0]);
        let two = replace(&one, 5, vec![2; 16]).unwrap();
        assert_eq!((two[12], two[32]), (2, 1));
        assert_eq!(replace(&two, 1, vec![3; 16]).unwrap()[48..], [3; 16]);
        assert!(replace(b"nope", 0, vec![]).is_err());
    }
}
