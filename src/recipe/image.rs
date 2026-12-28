//! `imgd` and `imgz`: PNG to the game's own image format.
use super::Res;
use crate::pkg::i32_at;

/// shortcut: 256 colour PNGs only, add colour reduction if mods ship truecolour ones.
pub fn imgd(png: &[u8]) -> Res<Vec<u8>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    if info.color_type != png::ColorType::Indexed || info.bit_depth != png::BitDepth::Eight {
        return Err("only PNGs with a 256 colour palette can be converted".into());
    }
    let (w, h) = (info.width as usize, info.height as usize);
    if !w.is_power_of_two() || !h.is_power_of_two() || w > 1024 || h > 1024 {
        return Err(format!("{w}x{h}: both sides must be a power of two up to 1024"));
    }
    let mut palette = [0u8; 1024];
    let alpha = info.trns.as_deref().unwrap_or(&[]);
    for (i, rgb) in info.palette.as_deref().ok_or("PNG has no palette")?.chunks_exact(3).take(256).enumerate() {
        // The PS2 stores the middle two blocks of 8 of every 32 colours swapped, and calls 128 opaque.
        let at = (i & !0x18 | (i & 8) << 1 | (i & 16) >> 1) * 4;
        palette[at..at + 3].copy_from_slice(rgb);
        palette[at + 3] = (alpha.get(i).copied().unwrap_or(255) as u16).div_ceil(2) as u8;
    }
    let mut pixels = vec![0; w * h];
    reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;

    let mut out = b"IMGD".to_vec();
    for v in [0x100, 64, pixels.len() as u32, 64 + pixels.len() as u32, 1024, u32::MAX] {
        out.extend(v.to_le_bytes());
    }
    let (w, h) = (w as u16, h as u16);
    for v in [w, h, w.ilog2() as u16, h.ilog2() as u16, w.div_ceil(64), 0x13, 0xffff, 0xffff, 16, 16, 1, 0, 5, 3, 0, 0, 3, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(pixels);
    out.extend(palette);
    Ok(out)
}

/// Swaps image `index` of an IMGZ and keeps the others.
pub fn replace(imgz: &[u8], index: usize, image: Vec<u8>) -> Res<Vec<u8>> {
    let count = if imgz.starts_with(b"IMGZ") { i32_at(imgz, 12).unwrap_or(0) as usize } else { 0 };
    if index >= count {
        return Err(format!("there is no image {index}"));
    }
    let mut images = Vec::new();
    for i in 0..count {
        let at = |o: usize| i32_at(imgz, 16 + i * 8 + o).map(|v| v as usize).ok_or("damaged image list");
        let (off, len) = (at(0)?, at(4)?);
        images.push(imgz.get(off..off.saturating_add(len)).ok_or("damaged image list")?);
    }
    images[index] = &image;
    let mut out = imgz[..16].to_vec();
    let mut off = i32_at(imgz, 16).unwrap() as usize;
    let head = off;
    for i in &images {
        out.extend((off as u32).to_le_bytes());
        out.extend((i.len() as u32).to_le_bytes());
        off += i.len();
    }
    out.resize(head, 0);
    out.extend(images.concat());
    Ok(out)
}
