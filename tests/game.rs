//! Needs a real install: KEYHOLE_GAME=<game folder> cargo test --release -- --ignored
use dinput8::overlay::{Overlay, Slot};
use dinput8::pkg::{Archives, hash, read_entry};
use dinput8::recipe::Change;
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    std::env::var_os("KEYHOLE_GAME").expect("set KEYHOLE_GAME").into()
}

/// "Modding" a file with its own original bytes must reproduce the HD table the game shipped.
#[test]
#[ignore]
fn unchanged_files_keep_their_hd_tables() {
    let names = std::fs::read_to_string(std::env::var_os("KEYHOLE_NAMES").expect("set KEYHOLE_NAMES")).unwrap();
    let archives = Archives::open(&root().join("Image/dt"), "kh2").unwrap();
    let overlay = Overlay::load(archives, Path::new("/nonexistent"), "kh2", &|_| ());
    assert!(overlay.is_err(), "a missing mods folder must be reported");
    let archives = Archives::open(&root().join("Image/dt"), "kh2").unwrap();
    let overlay = Overlay { archives, slots: vec![] };
    let tmp = std::env::temp_dir().join(format!("keyhole-{}", std::process::id()));
    let mut files = 0;
    let mut wrong = Vec::new();
    for path in names.lines() {
        let Some(o) = overlay.archives.read(&hash(path)).unwrap() else { continue };
        if o.assets.is_empty() {
            continue;
        }
        std::fs::write(&tmp, &o.data).unwrap();
        let slot =
            Slot { path: path.into(), hash: hash(path), is_new: false, changes: vec![Change::File(tmp.clone())], hd: vec![] };
        let built = read_entry(&mut Cursor::new(overlay.build(&slot, &|_| ()).unwrap()), 0).unwrap();
        files += 1;
        let table = |a: &[dinput8::pkg::Asset]| -> Vec<_> {
            a.iter().map(|a| (a.name.clone(), a.target, a.stored.clone())).collect()
        };
        if built.data != o.data || table(&built.assets) != table(&o.assets) {
            wrong.push(path);
        }
    }
    std::fs::remove_file(&tmp).unwrap();
    println!("{files} files with HD assets, {} differ: {:?}", wrong.len(), &wrong[..wrong.len().min(20)]);
    assert!(files > 1000 && wrong.is_empty());
}

/// Reads through the hooks the way the game does: scan the .hed, seek the .pkg, read.
#[test]
#[ignore]
fn game_sees_merged_mods_new_files_and_live_edits() {
    let game = root();
    let dt = game.join("Image/dt");
    let original = |p: &str| Archives::open(&dt, "kh2").unwrap().read(&hash(p)).unwrap().unwrap();
    let mods = std::env::temp_dir().join(format!("keyhole-mods-{}", std::process::id()));
    let put = |rel: &str, d: &[u8]| {
        let p = mods.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    };
    // Two mods each ship a whole 00battle.bin with a different stat changed.
    let base = original("00battle.bin").data;
    let (at_a, at_b) = (base.len() / 2 & !3, base.len() / 4 & !3);
    let (mut a, mut b) = (base.clone(), base.clone());
    a[at_a] ^= 0x55;
    b[at_b] ^= 0x55;
    put("a/kh2/00battle.bin", &a);
    put("b/kh2/00battle.bin", &b);
    put("b/kh2/obj/BRAND_NEW.bin", b"first version");
    put("_off/kh2/03system.bin", b"disabled mod");
    // An OpenKH mod on top of them: a table edit, and a new file made from one of the game's own.
    let recipe = b"title: test\nassets:\n- name: 00battle.bin\n  method: binarc\n  source:\n  - name: enmp\n    type: List\n    \
        method: listpatch\n    source:\n    - {name: Enmp.yml, type: enmp}\n- name: obj\\COPY.mdlx\n  method: copy\n  source:\n  \
        - {name: obj/P_EX100.mdlx, type: internal}\n- name: msg/jp/none.bar\n  method: binarc\n  source: []\n";
    put("c/mod.yml", recipe);
    put("c/Enmp.yml", b"- {Id: 1, Level: 77}");

    let vfs = dinput8::vfs::Vfs::new(mods.clone(), Box::new(|_| ()));
    let (hed_path, pkg_path) = (dt.join("kh2_first.hed"), dt.join("kh2_first.pkg"));
    vfs.opened(3, &hed_path);
    vfs.opened(4, &pkg_path);
    let no_real = || -> i64 { panic!("the .hed must be virtual") };
    let len = vfs.seek(3, 0, 2, no_real);
    vfs.seek(3, 0, 0, no_real);
    let mut hed = vec![0; len as usize];
    assert_eq!(vfs.read(3, &mut hed, |_| panic!()) as i64, len);
    let offset = |p: &str| {
        let e = hed.chunks_exact(32).find(|e| e[..16] == hash(p)).unwrap();
        i64::from_le_bytes(e[16..24].try_into().unwrap())
    };
    let load = |p: &str| {
        let at = offset(p);
        assert_eq!(vfs.seek(4, at, 0, || panic!()), at);
        let mut h = [0; 16];
        assert_eq!(vfs.read(4, &mut h, |_| panic!()), 16);
        let int = |i: usize| i32::from_le_bytes(h[i..i + 4].try_into().unwrap());
        assert_eq!(int(8), -2, "stored raw");
        let body = at + 16 + int(4) as i64 * 48;
        vfs.seek(4, body, 0, || panic!());
        let mut d = vec![0; int(0) as usize];
        assert_eq!(vfs.read(4, &mut d, |_| panic!()), int(0));
        d
    };
    // Both edits survive. The container is repacked, so compare entry data rather than positions.
    let merged = load("00battle.bin");
    let differs = |x: &[u8], y: &[u8]| x.iter().zip(y).filter(|(p, q)| p != q).count();
    assert_eq!(merged.len(), base.len());
    assert_eq!((differs(&merged, &a), differs(&merged, &b), differs(&merged, &base)), (2, 2, 3));
    assert_eq!(load("obj/COPY.mdlx"), original("obj/P_EX100.mdlx").data);
    assert!(!hed.chunks_exact(32).any(|e| e[..16] == hash("msg/jp/none.bar")), "nothing to edit there");

    assert_eq!(load("obj/BRAND_NEW.bin"), b"first version");
    put("b/kh2/obj/BRAND_NEW.bin", b"edited while running");
    assert_eq!(load("obj/BRAND_NEW.bin"), b"edited while running");

    // Untouched files go to the real archive, even right after a virtual read.
    assert_eq!(vfs.seek(4, offset("03system.bin"), 0, || 77), 77);
    assert_eq!(vfs.read(4, &mut [0; 4], |_| 4), 4);
    std::fs::remove_dir_all(&mods).unwrap();
}

/// Each game's per-frame method must be found in the exe as Windows loads it.
#[test]
#[ignore]
fn every_game_has_a_frame_slot() {
    let int = |d: &[u8], o: usize| dinput8::pkg::i32_at(d, o).unwrap() as u32 as usize;
    let mut games = 0;
    for exe in std::fs::read_dir(root()).unwrap().map(|e| e.unwrap().path()) {
        if dinput8::plugins::game(&exe).is_none() {
            continue;
        }
        let file = std::fs::read(&exe).unwrap();
        let pe = int(&file, 0x3c);
        let mut image = vec![0; int(&file, pe + 80)];
        image[..0x400].copy_from_slice(&file[..0x400]);
        let sections = (0..int(&file, pe + 4) >> 16).map(|i| pe + 24 + (int(&file, pe + 20) & 0xffff) + i * 40);
        let mut code = 0..0;
        for s in sections {
            let (at, from) = (int(&file, s + 12), int(&file, s + 20));
            let len = int(&file, s + 8).min(int(&file, s + 16));
            image[at..at + len].copy_from_slice(&file[from..from + len]);
            if file[s..].starts_with(b".text") {
                code = at..at + len;
            }
        }
        let base = u64::from_le_bytes(file[pe + 48..pe + 56].try_into().unwrap());
        let slot = dinput8::plugins::frame_slot(&image, base).unwrap();
        let method = u64::from_le_bytes(image[slot..slot + 8].try_into().unwrap()) - base;
        println!("{}: {slot:#x} -> {method:#x}", exe.display());
        assert!(code.contains(&(method as usize)));
        games += 1;
    }
    assert!(games > 0);
}
