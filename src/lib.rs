//! Built for Windows this is a dinput8.dll proxy. It redirects the four CRT calls the game reads
//! its archives with, found by name in the import table, so it depends on no game version.
//! It also runs the plugins and scripts of mods, like OpenKH's Panacea.
pub mod bar;
pub mod cutscenes;
pub mod games;
pub mod intro;
pub mod overlay;
pub mod pkg;
pub mod plugins;
pub mod recipe;
pub mod vfs;

#[cfg(windows)]
mod hook;
