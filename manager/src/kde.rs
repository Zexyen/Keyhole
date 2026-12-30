//! The colors of KDE's color scheme, so the manager looks like the rest of the desktop.
use eframe::egui::{Color32, Rgba, Stroke, Visuals};
use std::path::PathBuf;
use std::{env, fs, iter};

/// Every copy of a file in the XDG folders joined together, with the one that wins first.
fn read(kind: &str, home: &str, dirs: &str, file: &str) -> String {
    let set = |key: String| env::var(key).ok().filter(|v| !v.is_empty());
    let own = set(format!("XDG_{kind}_HOME")).map(PathBuf::from);
    let own = own.unwrap_or_else(|| env::home_dir().unwrap_or_default().join(home));
    let shared = set(format!("XDG_{kind}_DIRS")).unwrap_or(dirs.into());
    let folders = iter::once(own).chain(env::split_paths(&shared));
    folders.filter_map(|d| fs::read_to_string(d.join(file)).ok()).collect::<Vec<_>>().join("\n")
}

fn get<'a>(text: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut here = "";
    text.lines().map(str::trim).find_map(|l| {
        if l.starts_with('[') {
            here = l;
        }
        let (k, v) = l.split_once('=')?;
        (here == group && k.trim() == key).then_some(v.trim())
    })
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let [a, b] = [a, b].map(|c| Rgba::from(c).intensity() + 0.05);
    a.max(b) / a.min(b)
}

/// Some schemes have a focus or warning color that is the same as the background, so this moves it towards the text's.
fn visible(color: Color32, on: Color32, text: Color32, least: f32) -> Color32 {
    (0..10).map(|i| color.lerp_to_gamma(text, i as f32 / 10.0)).find(|c| contrast(*c, on) >= least).unwrap_or(text)
}

fn look(scheme: &str) -> Option<Visuals> {
    let color = |group: &str, key: &str| {
        let value = get(scheme, &format!("[Colors:{group}]"), key)?;
        let parts: Vec<u8> = value.split(',').map_while(|n| n.trim().parse().ok()).collect();
        match parts[..] {
            [r, g, b, ..] => Some(Color32::from_rgb(r, g, b)),
            _ => Color32::from_hex(value).ok(),
        }
    };
    let (back, text) = (color("Window", "BackgroundNormal")?, color("Window", "ForegroundNormal")?);
    let (button, button_text) = (color("Button", "BackgroundNormal")?, color("Button", "ForegroundNormal")?);
    let view = color("View", "BackgroundNormal")?;
    // Only a tint, because the focus is often the same color and has to show up on a selected mod.
    let selected = back.lerp_to_gamma(color("Selection", "BackgroundNormal")?, 0.3);
    let focus = visible(color("Window", "DecorationFocus")?, selected, text, 3.0);
    let hover = visible(color("Window", "DecorationHover")?, back, text, 3.0);

    let mut v = if back.intensity() < text.intensity() { Visuals::dark() } else { Visuals::light() };
    // Buttons can have the same color as the window, so they need an outline.
    let line = Stroke::new(1.0, back.lerp_to_gamma(text, 0.25));
    for (widget, fill, text, line) in [
        (&mut v.widgets.noninteractive, back, text, line),
        (&mut v.widgets.inactive, button, button_text, line),
        (&mut v.widgets.hovered, back.lerp_to_gamma(hover, 0.15), text, Stroke::new(1.0, hover)),
        (&mut v.widgets.active, back.lerp_to_gamma(focus, 0.15), text, Stroke::new(crate::FOCUS, focus)),
    ] {
        (widget.bg_fill, widget.weak_bg_fill, widget.bg_stroke) = (fill, fill, line);
        widget.fg_stroke.color = text;
    }
    (v.selection.bg_fill, v.selection.stroke.color) = (selected, text);
    (v.panel_fill, v.window_fill, v.window_stroke) = (back, back, line);
    (v.extreme_bg_color, v.code.bg_color) = (view, view);
    v.warn_fg_color = visible(color("Window", "ForegroundNeutral")?, back, text, 4.5);
    v.error_fg_color = visible(color("Window", "ForegroundNegative")?, back, text, 4.5);
    Some(v)
}

/// `None` where KDE was never used.
pub fn visuals() -> Option<Visuals> {
    let globals = read("CONFIG", ".config", "/etc/xdg", "kdeglobals");
    look(&globals).or_else(|| {
        // A scheme that came with a global theme is only named there, and KDE's default isn't mentioned at all.
        let kde = env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d == "KDE"));
        let name = get(&globals, "[General]", "ColorScheme").or(kde.then_some("BreezeLight"))?;
        look(&read("DATA", ".local/share", "/usr/local/share:/usr/share", &format!("color-schemes/{name}.colors")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEME: &str = "[Colors:Button]\nBackgroundNormal=17,19,28\nForegroundNormal=226,225,239\n\
        [Colors:Selection]\nBackgroundNormal=185,195,255\n[Colors:View]\nBackgroundNormal=#0a0b0c\n\
        [Colors:Window][Inactive]\nBackgroundNormal=1,1,1\n\
        [Colors:Window]\nBackgroundNormal=17,19,28,255\nForegroundNormal=226,225,239\nDecorationFocus=17,19,28\n\
        DecorationHover=185,195,255\nForegroundNeutral=17,19,28\nForegroundNegative=255,180,171\n";

    #[test]
    fn a_scheme_becomes_the_look() {
        let v = look(&format!("{SCHEME}\n{}", SCHEME.replace("226,225,239", "0,0,0"))).unwrap();
        assert!(v.dark_mode, "the first file wins");
        assert_eq!(v.panel_fill, Color32::from_rgb(17, 19, 28), "not the one for inactive windows");
        assert_eq!(v.extreme_bg_color, Color32::from_rgb(10, 11, 12));
        assert_eq!(v.error_fg_color, Color32::from_rgb(255, 180, 171));
        assert!(contrast(v.warn_fg_color, v.panel_fill) >= 4.5 && contrast(v.widgets.active.bg_stroke.color, v.selection.bg_fill) >= 3.0);
        assert!(!look(&SCHEME.replace("17,19,28", "250,250,250").replace("226,225,239", "0,0,0")).unwrap().dark_mode);
        assert!(look("[General]\nColorScheme=BreezeDark").is_none());
    }
}
