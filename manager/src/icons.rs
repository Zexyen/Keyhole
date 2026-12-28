//! Mod icons, loaded in the background because some are huge.
use crate::mods::Mod;
use eframe::egui::{ColorImage, Context, TextureFilter, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::{fs, thread};

/// Pixels on the longest side, enough for the largest place an icon is shown.
const SIDE: u32 = 512;

pub struct Icons {
    /// By mod name. `None` while loading, and for mods without a readable icon.
    known: HashMap<String, Option<TextureHandle>>,
    tx: Sender<(String, TextureHandle)>,
    rx: Receiver<(String, TextureHandle)>,
}

/// Many an icon.png is really a JPEG, so the name can't be trusted.
fn load(ctx: &Context, dir: &Path) -> Option<TextureHandle> {
    let mut icon = image::load_from_memory(&fs::read(dir.join("icon.png")).ok()?).ok()?;
    if icon.width().max(icon.height()) > SIDE {
        icon = icon.thumbnail(SIDE, SIDE);
    }
    let icon = icon.into_rgba8();
    let image = ColorImage::from_rgba_unmultiplied([icon.width() as usize, icon.height() as usize], &icon);
    Some(ctx.load_texture("icon", image, TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))))
}

impl Icons {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { known: HashMap::new(), tx, rx }
    }

    /// Takes in what has loaded and starts on mods not seen before.
    pub fn update(&mut self, ctx: &Context, mods: &[Mod]) {
        for (name, icon) in self.rx.try_iter() {
            self.known.insert(name, Some(icon));
        }
        let new = mods.iter().rev().filter(|m| !self.known.contains_key(&m.name));
        let new: Vec<_> = new.map(|m| (m.name.clone(), m.dir.clone())).collect();
        if new.is_empty() {
            return;
        }
        self.known.extend(new.iter().map(|(name, _)| (name.clone(), None)));
        let (ctx, tx) = (ctx.clone(), self.tx.clone());
        thread::spawn(move || {
            for (name, dir) in new {
                let Some(icon) = load(&ctx, &dir) else { continue };
                if tx.send((name, icon)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    pub fn get(&self, name: &str) -> Option<&TextureHandle> {
        self.known.get(name)?.as_ref()
    }

    /// Tries a mod again whose folder was renamed, maybe before its icon was read.
    pub fn retry(&mut self, name: &str) {
        if self.get(name).is_none() {
            self.known.remove(name);
        }
    }
}
