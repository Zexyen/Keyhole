//! Puts the icon in the Windows exes, which Explorer shows.
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=../manager/icon.rc");
    println!("cargo::rerun-if-changed=../appimage/keyhole.ico");
    let target = |key: &str| std::env::var(format!("CARGO_CFG_TARGET_{key}")).unwrap_or_default();
    // shortcut: MSVC builds have no icon, use Microsoft's rc.exe there if one is ever released.
    if target("OS") != "windows" || target("ENV") != "gnu" {
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap() + "/icon.o";
    let windres = if cfg!(windows) { "windres" } else { "x86_64-w64-mingw32-windres" };
    let status = Command::new(windres).args(["../manager/icon.rc", &out]).status().expect("windres comes with MinGW");
    assert!(status.success(), "windres failed");
    println!("cargo::rustc-link-arg-bins={out}");
}
