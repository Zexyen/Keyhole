//! The window. What it shows is drawn as one picture, and ordinary buttons on top of it show their part of that, so the
//! keyboard, the mouse and screen readers work with it.
use crate::art::{self, Art, Frame};
use crate::collections::{self, COLLECTIONS, ITEMS, Item, MELON, MODS, ORIGINAL, QUIT};
use crate::modlist::{Mods, ROWS};
use crate::pad::{DOWN, LEFT, Pad, Press, RIGHT, UP};
use crate::settings::{Config, SETTINGS};
use crate::sound::{self, Sound, Sounds};
use crate::places;
use crate::player::Player;
use dinput8::pkg::Archives;
use keyhole_manager::mods::{MELON_FILES, Res, install_melon};
use keyhole_manager::update;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, GlobalLock, GlobalSize, GlobalUnlock, MapViewOfFile, OpenFileMappingW};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE};
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

// Colors are 0xRRGGBB.
const PANEL: u32 = 0x080a12;
const TEXT: u32 = 0xd4d8e2;
const BRIGHT: u32 = 0xffffff;
const QUIET: u32 = 0x9299aa;
/// The id of the first item's button. Windows uses 1 for Enter and 2 for Escape.
const FIRST: i32 = 100;
/// The same for the settings.
const FIRST_SETTING: i32 = 200;
/// Two more lines after the settings.
const BINDINGS: usize = SETTINGS.len();
const BACK: usize = BINDINGS + 1;
/// How wide the value of a setting is, with its arrows.
const VALUE: f32 = 210.0;
/// The ids of the lines with the mods, which come after everything else as their number changes.
const FIRST_MOD: i32 = 300;
/// The lines above the mods.
const GAME: usize = 0;
const INSTALL: usize = 1;
const UPDATE: usize = 2;
const LEAVE: usize = 3;
const ABOVE: usize = 4;
/// How wide the switch of a mod is, with the arrows that move it.
const SWITCH: f32 = 110.0;

// Where the icons are on their sheet: confirm and cancel for each kind of controller, and its left button.
const PAD_ICONS: [[(usize, usize); 3]; 3] =
    [[(65, 19), (11, 19), (173, 19)], [(405, 19), (351, 19), (513, 19)], [(745, 19), (692, 19), (852, 19)]];
const PAD_SIDES: [(usize, usize); 3] = [(75, 217), (416, 217), (755, 217)];
const ENTER: (usize, usize) = (765, 665);
const ESCAPE: (usize, usize) = (711, 797);
const KEY_S: (usize, usize) = (117, 599);
const KEY_LEFT: (usize, usize) = (657, 665);
const KEY_RIGHT: (usize, usize) = (711, 665);

/// The place of the picked item, or less than 0.
static CHOICE: AtomicI32 = AtomicI32::new(-1);
static PAD: Mutex<Pad> = Mutex::new(Pad::new());
/// When the other list was opened.
static SWITCHED: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

/// What the window can show, each with its own buttons.
#[derive(Clone, Copy, PartialEq)]
enum List {
    Games,
    Settings,
    Mods,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn mix(a: u32, b: u32, part: f32) -> u32 {
    let one = |shift: u32| {
        let (a, b) = ((a >> shift & 255) as f32, (b >> shift & 255) as f32);
        ((a + (b - a) * part) as u32) << shift
    };
    one(16) | one(8) | one(0)
}

pub fn error(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), w!("Keyhole"), MB_ICONERROR) };
}

/// Only there when the collection started this menu.
pub fn shared_memory(name: &str) -> Option<HANDLE> {
    let memory = unsafe { OpenFileMappingW(FILE_MAP_WRITE, 0, wide(name).as_ptr()) };
    (!memory.is_null()).then_some(memory)
}

pub fn write(memory: HANDLE, code: i32) {
    unsafe {
        let view = MapViewOfFile(memory, FILE_MAP_WRITE, 0, 0, 4).Value.cast::<i32>();
        if view.is_null() {
            return error("The game did not start: the collection's shared memory can't be opened");
        }
        view.write_volatile(code);
    }
}

/// Opens a link, which on Linux reaches Steam through Proton.
pub fn open(link: &str) -> Result<(), String> {
    let result = unsafe { ShellExecuteW(null_mut(), w!("open"), wide(link).as_ptr(), null(), null(), SW_SHOW) } as usize;
    // Anything up to 32 is an error.
    if result > 32 { Ok(()) } else { Err(format!("Steam can't be reached (error {result})")) }
}

fn screen() -> (i32, i32) {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    }
}

fn settings(home: usize, here: &Path, (width, height): (i32, i32)) -> Option<Config> {
    let mut config = places::config(&COLLECTIONS[home], here, (width as i16, height as i16))?;
    if let Err(e) = config.update(here) {
        error(&e);
    }
    Some(config)
}

/// For a game that starts without showing the menu.
pub fn update_settings(home: usize, here: &Path) {
    settings(home, here, screen());
}

/// Everything the window shows.
struct View {
    /// Which items there are, with how far down they are.
    rows: Vec<(usize, f32)>,
    headings: Vec<(&'static str, f32)>,
    row: f32,
    width: usize,
    height: usize,
    /// Pixels in one unit. The layout is 720 units high, or less on a screen that isn't wide.
    unit: f32,
    dc: HDC,
    pixels: *mut u32,
    /// The original menus' files, for each of the collections.
    archives: [Option<Archives>; 2],
    /// The game whose cover is showing. It stays for the items that have none.
    game: &'static Item,
    art: Option<Art>,
    icons: Option<Art>,
    config: Option<Config>,
    mods: Mods,
    /// The version of Keyhole that is newer than this one.
    update: Option<String>,
    newer: Receiver<Option<String>>,
    /// The folder Melon Mix goes in, and its download while that's running.
    remix: PathBuf,
    melon: Option<Receiver<Res<()>>>,
    /// What Melon Mix is doing or still needs.
    status: String,
    sounds: Option<Sounds>,
    music: Player,
    /// What is playing, as Windows reads it from here until it's done.
    playing: Vec<u8>,
    /// The id of the button that is drawn as selected.
    selected: i32,
    /// A controller was used last, so show its buttons.
    pad: bool,
}

/// Which list the button with this id is in, and where.
fn line(id: i32) -> (List, usize) {
    match id {
        FIRST_MOD.. => (List::Mods, (id - FIRST_MOD) as usize),
        FIRST_SETTING.. => (List::Settings, (id - FIRST_SETTING) as usize),
        _ => (List::Games, (id - FIRST).max(0) as usize),
    }
}

/// The mod that the button with this id is for.
fn mod_line(id: i32) -> Option<usize> {
    let (list, i) = line(id);
    i.checked_sub(ABOVE).filter(|_| list == List::Mods)
}

/// The arrows of a line, and how wide its value is with them.
fn arrows(id: i32) -> Option<(f32, [&'static str; 2])> {
    match line(id) {
        (List::Settings, 0..BINDINGS) | (List::Mods, GAME) => Some((VALUE, ["\u{2039}", "\u{203a}"])),
        (List::Mods, ABOVE..) => Some((SWITCH, ["\u{25b2}", "\u{25bc}"])),
        _ => None,
    }
}

impl View {
    fn new(home: usize, here: &Path, other: Option<PathBuf>, item: usize, width: usize, height: usize) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // Less than 0 puts the first line at the top.
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..std::mem::zeroed()
            };
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() {
                return None;
            }
            SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as _);
            let unit = (height as f32 / 720.0).min(width as f32 / 1100.0);
            let folders = [0, 1].map(|i| if i == home { Some(here) } else { other.as_deref() });
            let archives = [0, 1].map(|i| art::open(folders[i]?, COLLECTIONS[i].archive));
            let (rows, headings, row) = lay_out(|i| i.home.is_none_or(|h| folders[h].is_some()));
            let mut config = settings(home, here, (width as i32, height as i32));
            if let Some(config) = &mut config {
                config.other = other.clone();
            }
            let (tx, newer) = channel();
            std::thread::spawn(move || tx.send(update::newer()));
            let folders = folders.map(|f| f.map(Path::to_path_buf));
            let remix = folders[0].clone().unwrap_or_default();
            Some(Self {
                mods: Mods::new(folders.clone(), item),
                update: None,
                newer,
                remix,
                melon: None,
                status: String::new(),
                rows,
                headings,
                row,
                width,
                height,
                unit,
                dc,
                pixels: pixels.cast(),
                icons: archives[home].as_ref().and_then(art::icons),
                sounds: archives[home].as_ref().and_then(sound::read),
                archives,
                music: Player::new(folders, config.as_ref().map_or(1.0, Config::music)),
                game: &ITEMS[0],
                art: None,
                config,
                playing: vec![],
                selected: FIRST,
                pad: buttons().is_some(),
            })
        }
    }

    fn px(&self, units: f32) -> i32 {
        (units * self.unit).round() as i32
    }

    /// Which part of a game's picture to show, and the width left for the list.
    fn split(&self, game: &Item) -> ((usize, usize), usize) {
        let left = |part: usize, frame: &Frame| self.width.saturating_sub(self.height * part / frame.height);
        // A screen that is wide enough gets the whole picture, the others only the cover in it. It's the same for every
        // game, so the list doesn't jump.
        let wide = COLLECTIONS.iter().all(|c| left(c.frame.width, &c.frame) * 100 >= self.width * 35);
        let frame = &COLLECTIONS[game.home.unwrap_or(0)].frame;
        let from = game.cover.as_ref().map_or(0, |c| c.from);
        let part = if wide { (0, frame.width) } else { (from, frame.cover) };
        (part, left(part.1, frame))
    }

    /// How wide a list is. The mods get the whole screen, with what the selected one is about next to them.
    fn edge(&self, list: List, game: &Item) -> usize {
        if list == List::Mods { self.width * 3 / 5 } else { self.split(game).1 }
    }

    /// Where a button goes.
    fn place(&self, id: i32) -> RECT {
        let (y, height) = match line(id) {
            (List::Games, i) => (self.rows.iter().find(|r| r.0 == i).map_or(0.0, |r| r.1), self.row - 2.0),
            (List::Settings, i) => {
                let gap = [10, 14, BINDINGS].iter().filter(|start| i >= **start).count();
                (108.0 + 23.5 * i as f32 + [0.0, 29.0, 58.0, 72.0][gap], 23.0)
            }
            (List::Mods, i @ 0..ABOVE) => (84.0 + 25.0 * i as f32, 24.0),
            (List::Mods, i) => match (i - ABOVE).checked_sub(self.mods.top) {
                Some(row @ 0..ROWS) => (220.0 + 25.0 * row as f32, 24.0),
                // Below the screen. It can't be hidden, as then the focus couldn't get there.
                _ => (self.height as f32 / self.unit, 24.0),
            },
        };
        let list = line(id).0;
        let most = if list == List::Mods { self.width as i32 } else { self.px(700.0) };
        let right = most.min(self.edge(list, &ITEMS[0]) as i32 - self.px(24.0));
        RECT { left: self.px(38.0), top: self.px(y), right, bottom: self.px(y + height) }
    }

    fn play(&mut self, sound: Sound, wait: bool) {
        // The games are quiet too when their sound effects are turned off.
        let volume = self.config.as_ref().map_or(1.0, Config::volume);
        let Some(wav) = self.sounds.as_ref().filter(|_| volume > 0.0).and_then(|s| s.wav(sound, volume)) else { return };
        unsafe {
            // It has to let go of the last one before that can be replaced.
            PlaySoundW(null(), null_mut(), 0);
            self.playing = wav;
            PlaySoundW(self.playing.as_ptr().cast(), null_mut(), SND_MEMORY | SND_NODEFAULT | if wait { SND_SYNC } else { SND_ASYNC });
        }
    }

    /// Whether Melon Mix can start. Otherwise it's downloaded, or the status says what's missing.
    fn melon_ready(&mut self) -> bool {
        if self.melon.is_some() {
            return false;
        }
        let [exe, rom] = MELON_FILES.map(|f| self.remix.join(f).is_file());
        if !exe {
            let (tx, rx) = channel();
            let folder = self.remix.clone();
            // Melon Mix's own exe looks for this to know that it's in Wine.
            let linux = Path::new(r"C:\windows\system32\winepath.exe").exists();
            std::thread::spawn(move || tx.send(install_melon(&folder, linux)));
            (self.melon, self.status) = (Some(rx), "Downloading Melon Mix, this can take a few minutes...".into());
        } else if !rom {
            self.status = format!("Put your ROM at {}", MELON_FILES[1]);
        }
        exe && rom
    }

    /// How the download went, if it just ended.
    fn melon_finished(&mut self) -> Option<Res<()>> {
        let result = match self.melon.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("The download stopped unexpectedly".into()),
            Ok(result) => result,
        };
        self.melon = None;
        self.status.clear();
        // Not started right away, as they can be doing something else by now.
        if result.is_ok() && self.melon_ready() {
            self.status = "Melon Mix is installed, select it again to play".into();
        }
        Some(result)
    }

    /// The name of a button and what's on its right.
    fn label(&self, id: i32) -> (&str, String) {
        match line(id) {
            (List::Games, i) => (ITEMS[i].title, ITEMS[i].note.into()),
            (List::Settings, BINDINGS) => ("Key bindings and calibration", "Original menu".into()),
            (List::Settings, BACK) | (List::Mods, LEAVE) => ("Back", String::new()),
            (List::Settings, i) => (SETTINGS[i].name, self.config.as_ref().map_or(String::new(), |c| c.value(&SETTINGS[i]))),
            (List::Mods, GAME) => ("Game", self.mods.game.title.into()),
            (List::Mods, INSTALL) => ("Install", "From a copied GitHub link".into()),
            (List::Mods, UPDATE) => ("Update all", String::new()),
            (List::Mods, i) => self.mods.list.get(i - ABOVE).map_or(("", String::new()), |m| (&m.title, if m.on { "On" } else { "Off" }.into())),
        }
    }

    /// What a button is called for screen readers.
    fn name(&self, id: i32) -> Vec<u16> {
        let (title, value) = self.label(id);
        wide(format!("{title} {value}").trim())
    }

    fn canvas(&mut self) -> &mut [u32] {
        unsafe {
            // Windows may still be drawing text.
            GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, self.width * self.height)
        }
    }

    /// Returns the room it took.
    fn text(&self, text: &str, place: RECT, size: f32, weight: i32, color: u32, align: u32) -> RECT {
        unsafe {
            let (charset, quality) = (DEFAULT_CHARSET as _, ANTIALIASED_QUALITY as _);
            // Wine has no Segoe UI, it would show a serif font.
            let font = CreateFontW(-self.px(size), 0, 0, 0, weight, 0, 0, 0, charset, 0, 0, quality, 0, w!("Arial"));
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, color.swap_bytes() >> 8);
            let (text, mut place) = (wide(text), place);
            let flags = DT_NOPREFIX | if align & DT_WORDBREAK == 0 { DT_SINGLELINE | DT_VCENTER } else { DT_WORDBREAK | DT_EDITCONTROL };
            DrawTextW(self.dc, text.as_ptr(), -1, &mut place, flags | align | DT_END_ELLIPSIS);
            DrawTextW(self.dc, text.as_ptr(), -1, &mut place, flags | DT_CALCRECT);
            SelectObject(self.dc, old);
            DeleteObject(font);
            place
        }
    }

    /// Buttons and what they do. Returns where the next ones can go.
    fn hint(&mut self, mut x: i32, icons: &[(usize, usize)], name: &str, does: &str) -> i32 {
        let (y, size, width) = (self.px(672.0), self.px(26.0), self.width);
        let sheet = self.icons.take();
        let place = |left, right| RECT { left, top: y - size / 2, right, bottom: y + size / 2 };
        if let Some(sheet) = &sheet {
            for from in icons {
                sheet.icon(*from, self.canvas(), width, x as usize, (y - size / 2) as usize, size as usize);
                x += size + self.px(3.0);
            }
        } else {
            x = self.text(name, place(x, width as i32), 15.0, 700, BRIGHT, DT_LEFT).right;
        }
        self.icons = sheet;
        self.text(does, place(x + self.px(6.0), width as i32), 15.0, 400, TEXT, DT_LEFT).right + self.px(22.0)
    }

    fn hints(&mut self, list: List) {
        let (kind, swapped) = self.config.as_ref().map_or((0, false), |c| (c.icons(), c.swapped()));
        let [mut confirm, mut cancel, open] = PAD_ICONS[kind].map(|i| [i]);
        if swapped {
            (confirm, cancel) = (cancel, confirm);
        }
        // What each one is called when there are no icons.
        let mut names = [["A", "B"], ["Enter", "Esc"]][usize::from(!self.pad)];
        if swapped && self.pad {
            names.reverse();
        }
        let keys = [ENTER, ESCAPE, KEY_S].map(|i| [i]);
        let [confirm, cancel, open] = if self.pad { [confirm, cancel, open] } else { keys };
        let mut x = self.px(38.0);
        if list != List::Games {
            let is_mod = mod_line(self.selected).is_some();
            if list == List::Mods && arrows(self.selected).is_none() || is_mod {
                x = self.hint(x, &confirm, names[0], if is_mod { "On/Off" } else { "Select" });
            }
            if list == List::Settings || arrows(self.selected).is_some() {
                let sides: &[_] = if self.pad { &[PAD_SIDES[kind]] } else { &[KEY_LEFT, KEY_RIGHT] };
                x = self.hint(x, sides, "Left/Right", if is_mod { "Move up/down" } else { "Change" });
            }
            self.hint(x, &cancel, names[1], "Back");
        } else {
            x = self.hint(x, &confirm, names[0], "Play");
            if self.config.is_some() {
                x = self.hint(x, &open, if self.pad { "X" } else { "S" }, "Settings");
            }
            self.hint(x, &cancel, names[1], "Quit");
        }
    }

    fn draw(&mut self, selected: i32) {
        self.selected = selected;
        let (list, item) = line(selected);
        let game = ITEMS.get(item).filter(|i| list == List::Games && i.cover.is_some());
        if let Some(game) = game.filter(|g| self.art.is_none() || !std::ptr::eq(self.game, *g)) {
            self.game = game;
            let read = |home: usize| art::cover(self.archives[home].as_ref()?, game.cover.as_ref()?.name, &COLLECTIONS[home].frame);
            self.art = game.home.and_then(read);
            self.music.select(item);
        }
        let accent = self.game.cover.as_ref().map_or(BRIGHT, |c| c.color);
        let (width, height, part, panel) = (self.width, self.height, self.split(self.game).0, self.edge(list, self.game));
        let (bar, edge) = (self.place(selected), self.px(2.0).max(1) as usize);
        let (art, frame) = (self.art.take(), &COLLECTIONS[self.game.home.unwrap_or(0)].frame);
        let canvas = self.canvas();
        for (y, row) in canvas.chunks_exact_mut(width).enumerate() {
            // A little of the game's color comes up from the bottom.
            row.fill(mix(PANEL, accent, 0.10 * y as f32 / height as f32));
            if (bar.top..bar.bottom).contains(&(y as i32)) {
                let (left, right) = (bar.left as usize, bar.right as usize);
                for (x, pixel) in row.iter_mut().enumerate().take(right).skip(left) {
                    *pixel = mix(*pixel, accent, 0.30 * (right - x) as f32 / (right - left) as f32);
                }
                row[left..left + 2 * edge].fill(accent);
            }
        }
        if let Some(art) = art.as_ref().filter(|_| list != List::Mods) {
            art.draw(frame, part, canvas, width, panel, width - panel);
        }
        if art.is_some() || list == List::Mods {
            for row in canvas.chunks_exact_mut(width) {
                row[panel..panel + edge].fill(accent);
            }
        }
        self.art = art;

        let right = bar.right;
        let at = |v: &Self, y: f32, h: f32| RECT { left: v.px(38.0), top: v.px(y), right, bottom: v.px(y + h) };
        let (title, headings, size, note) = match list {
            List::Games => ("KINGDOM HEARTS", self.headings.clone(), if self.row < 40.0 { 19.0 } else { 22.0 }, 14.0),
            List::Settings => ("Settings", vec![("Display", 84.0), ("Sound", 348.0), ("Controls", 471.0)], 16.0, 16.0),
            List::Mods => ("Mods", vec![("The higher one wins", 194.0)], 16.0, 16.0),
        };
        self.text(title, at(self, 30.0, 38.0), 30.0, 700, BRIGHT, DT_LEFT);
        if list == List::Games {
            let update = self.update.as_ref().map(|v| format!("Keyhole v{v} is out, update it in the mod manager"));
            let text = if self.status.is_empty() { update.unwrap_or_default() } else { self.status.clone() };
            self.text(&text, at(self, 691.0, 20.0), 14.0, 700, accent, DT_LEFT);
        }
        if list == List::Mods {
            self.details(mod_line(selected).unwrap_or(0), accent);
            self.text(self.mods.text(), at(self, 602.0, 50.0), 14.0, 400, TEXT, DT_WORDBREAK);
        }
        for (heading, y) in headings {
            self.text(heading, at(self, y, 22.0), 13.0, 700, accent, DT_LEFT);
        }
        for id in self.ids(list) {
            let (mut place, on, (title, value)) = (self.place(id), id == selected, self.label(id));
            place.left += self.px(if on { 24.0 } else { 14.0 });
            place.right -= self.px(14.0);
            if place.top >= height as i32 {
                continue;
            }
            let (color, weight) = if on { (BRIGHT, 700) } else { (TEXT, 400) };
            if let Some((width, [back, forward])) = arrows(id) {
                let box_ = RECT { left: place.right - self.px(width), ..place };
                // A mod can have a title of any length.
                self.text(title, RECT { right: box_.left, ..place }, size, weight, color, DT_LEFT);
                self.text(&value, box_, note, weight, if value == "Off" { QUIET } else { color }, DT_CENTER);
                if on {
                    let size = if mod_line(id).is_some() { 14.0 } else { 22.0 };
                    self.text(back, box_, size, 700, accent, DT_LEFT);
                    self.text(forward, box_, size, 700, accent, DT_RIGHT);
                }
            } else {
                self.text(title, place, size, weight, color, DT_LEFT);
                self.text(&value, place, note, 400, if on { TEXT } else { QUIET }, DT_RIGHT);
            }
        }
        self.hints(list);
    }

    /// What a mod is about, next to the list.
    fn details(&self, i: usize, accent: u32) {
        let Some(m) = self.mods.list.get(i) else { return };
        let left = self.edge(List::Mods, self.game) as i32 + self.px(28.0);
        let room = |top, bottom| RECT { left, top, right: self.width as i32 - self.px(28.0), bottom };
        // A title of more than three lines would leave no room for the rest.
        let mut y = self.text(&m.title, room(self.px(84.0), self.px(168.0)), 24.0, 700, BRIGHT, DT_WORDBREAK).bottom.min(self.px(168.0));
        for (text, color) in [(m.author.as_ref().map(|a| format!("By {a}")), accent), ((!m.on).then(|| "Turned off".into()), QUIET)] {
            if let Some(text) = text {
                let top = y + self.px(4.0);
                self.text(&text, room(top, top + self.px(20.0)), 15.0, 400, color, DT_LEFT);
                y = top + self.px(20.0);
            }
        }
        let about = if m.about.is_empty() { "This mod has no description." } else { &m.about };
        self.text(about, room(y + self.px(14.0), self.px(655.0)), 16.0, 400, TEXT, DT_WORDBREAK);
    }

    /// The buttons of one of the lists.
    fn ids(&self, list: List) -> Vec<i32> {
        let count = |first: i32, count: usize| (first..first + count as i32).collect();
        match list {
            List::Games => self.rows.iter().map(|r| FIRST + r.0 as i32).collect(),
            List::Settings => count(FIRST_SETTING, if self.config.is_some() { BACK + 1 } else { 0 }),
            List::Mods => count(FIRST_MOD, ABOVE + self.mods.list.len()),
        }
    }

    /// Copies a part of the picture to the same place in the window.
    fn show(&self, to: HDC, x: i32, y: i32, part: RECT) {
        unsafe { BitBlt(to, part.left, part.top, part.right - part.left, part.bottom - part.top, self.dc, x + part.left, y + part.top, SRCCOPY) };
    }
}

/// Places the items that there are below each other, closer together when there are more.
fn lay_out(there: impl Fn(&Item) -> bool) -> (Vec<(usize, f32)>, Vec<(&'static str, f32)>, f32) {
    let items: Vec<_> = ITEMS.iter().enumerate().filter(|(_, i)| there(i)).collect();
    let row = if items.len() > 10 { 35.0 } else { 46.0 };
    let (mut rows, mut headings, mut y, mut under) = (vec![], vec![], 70.0, "");
    for (i, item) in items {
        if item.heading != under {
            y += 14.0;
            under = item.heading;
            if !under.is_empty() {
                headings.push((under, y));
                y += 25.0;
            }
        }
        rows.push((i, y));
        y += row;
    }
    (rows, headings, row)
}

fn add_button(window: HWND, id: i32, name: &[u16], p: RECT, more: u32) {
    let style = WS_CHILD | WS_TABSTOP | more | (BS_OWNERDRAW | BS_NOTIFY) as u32;
    unsafe {
        let module = GetModuleHandleW(null());
        CreateWindowExW(0, w!("BUTTON"), name.as_ptr(), style, p.left, p.top, p.right - p.left, p.bottom - p.top, window, id as _, module, null());
    }
}

/// Shows the menu with the focus on an item, and returns the place of the one that was picked.
pub fn choose(home: usize, here: &Path, other: Option<PathBuf>, selected: usize) -> Option<usize> {
    unsafe {
        // The whole screen, like the games, so it's also readable on a TV or a Steam Deck.
        let (width, height) = screen();
        let module = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(message),
            hInstance: module,
            hIcon: LoadIconW(module, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: w!("KeyholeMenu"),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let style = WS_POPUP | WS_CLIPCHILDREN;
        let window = CreateWindowExW(0, class.lpszClassName, w!("Kingdom Hearts"), style, 0, 0, width, height, null_mut(), null_mut(), module, null());
        // Proton's Xalia puts a second selector on top of the buttons and moves it with the same controller, unless this is set.
        SetPropW(window, w!("__xalia__supports_gamepad"), 1 as _);
        let view = View::new(home, here, other, selected, width as usize, height as usize);
        let (Some(mut view), false) = (view, window.is_null()) else {
            error("The menu's window could not be opened");
            return None;
        };
        let (items, settings, mods) = (view.ids(List::Games), view.ids(List::Settings), view.ids(List::Mods));
        // The last one can be from a collection that isn't there anymore.
        let selected = Some(FIRST + selected as i32).filter(|id| items.contains(id)).unwrap_or(items[0]);
        for id in items.iter().chain(&settings).chain(&mods).copied() {
            // The arrow keys move inside a group, which the first one starts. The other lists are hidden until they're opened.
            let group = if id == items[0] || id == FIRST_SETTING || id == FIRST_MOD { WS_GROUP } else { 0 };
            let shown = if id < FIRST_SETTING { WS_VISIBLE } else { 0 };
            add_button(window, id, &view.name(id), view.place(id), shown | group);
        }
        // For an item without a cover, so it doesn't start with an empty screen.
        view.draw(items[0]);
        view.draw(selected);
        VIEW.set(Some(view));
        SetFocus(GetDlgItem(window, selected));
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        SetTimer(window, 1, 30, None);
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if matches!(msg.message, WM_KEYDOWN | WM_LBUTTONDOWN) {
                show_prompts(window, false);
            }
            if !key(window, &msg) && IsDialogMessageW(window, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    // The music has to be gone before the original menu starts.
    VIEW.set(None);
    usize::try_from(CHOICE.load(Ordering::Relaxed)).ok()
}

/// The buttons that are down on any controller, with the left stick as a D-pad. Nothing when there is no controller.
fn buttons() -> Option<u16> {
    (0..4).fold(None, |all, i| unsafe {
        let mut state: XINPUT_STATE = std::mem::zeroed();
        if XInputGetState(i, &mut state) != 0 {
            return all;
        }
        let stick = |value: i16, more: u16, less: u16| match value {
            16384.. => more,
            ..=-16384 => less,
            _ => 0,
        };
        let pad = state.Gamepad;
        Some(all.unwrap_or(0) | pad.wButtons | stick(pad.sThumbLY, UP, DOWN) | stick(pad.sThumbLX, RIGHT, LEFT))
    })
}

fn redraw(window: HWND) {
    VIEW.with_borrow_mut(|v| {
        let v = v.as_mut().unwrap();
        v.draw(v.selected);
    });
    unsafe { RedrawWindow(window, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN) };
}

fn show_prompts(window: HWND, pad: bool) {
    let changed = VIEW.with_borrow_mut(|v| std::mem::replace(&mut v.as_mut().unwrap().pad, pad) != pad);
    if changed {
        redraw(window);
    }
}

fn play(sound: Sound, wait: bool) {
    VIEW.with_borrow_mut(|v| v.as_mut().unwrap().play(sound, wait));
}

/// The keys that ordinary buttons don't know. Says whether it was one.
fn key(window: HWND, msg: &MSG) -> bool {
    let list = line(selected()).0;
    if msg.message != WM_KEYDOWN {
        return false;
    }
    const S: u16 = b'S' as u16;
    // This bit means the key was already down.
    let held = msg.lParam & 1 << 30 != 0;
    match msg.wParam as u16 {
        // Holding Escape in another list would go back and then quit, as it repeats in the list behind them.
        VK_ESCAPE | VK_RETURN | VK_SPACE | S if held => (),
        VK_LEFT if list != List::Games => change(window, false),
        VK_RIGHT if list != List::Games => change(window, true),
        // Otherwise it would be a click, which goes by where the mouse is.
        VK_SPACE => pick(window),
        S if list == List::Games => open_settings(window),
        _ => return false,
    }
    true
}

fn selected() -> i32 {
    VIEW.with_borrow(|v| v.as_ref().unwrap().selected)
}

fn close(window: HWND, item: usize) {
    CHOICE.store(item as i32, Ordering::Relaxed);
    VIEW.with_borrow(|v| v.as_ref().unwrap().music.change(|m| m.stop(0.4)));
    // The window stays until it's done, as the sound would stop with this program.
    play(if ITEMS[item].code == QUIT { Sound::Cancel } else { Sound::Start }, true);
    unsafe { DestroyWindow(window) };
}

/// Without a file to change, the original menu opens. It makes one, after asking for the first settings.
fn original(window: HWND) {
    close(window, ITEMS.iter().rposition(|i| i.code == ORIGINAL).unwrap());
}

fn open_settings(window: HWND) {
    if VIEW.with_borrow(|v| v.as_ref().unwrap().config.is_none()) {
        return original(window);
    }
    switch(window, FIRST_SETTING);
    play(Sound::Open, false);
}

fn open_mods(window: HWND) {
    VIEW.with_borrow_mut(|v| v.as_mut().unwrap().mods.open());
    arrange(window);
    switch(window, FIRST_MOD);
    play(Sound::Open, false);
}

/// Makes the buttons of the mods match the list, which can have other mods in it now or have moved.
fn arrange(window: HWND) {
    // Windows sends messages during all of this, and those need the view too.
    let (lines, shown) = VIEW.with_borrow(|v| {
        let v = v.as_ref().unwrap();
        let lines: Vec<_> = v.ids(List::Mods).into_iter().map(|id| (id, v.name(id), v.place(id))).collect();
        (lines, line(v.selected).0 == List::Mods)
    });
    let end = FIRST_MOD + lines.len() as i32;
    unsafe {
        if selected() >= end {
            SetFocus(GetDlgItem(window, FIRST_MOD));
        }
        for (id, name, p) in lines {
            let button = GetDlgItem(window, id);
            if button.is_null() {
                add_button(window, id, &name, p, if shown { WS_VISIBLE } else { 0 });
            } else {
                SetWindowTextW(button, name.as_ptr());
                MoveWindow(button, p.left, p.top, p.right - p.left, p.bottom - p.top, 0);
            }
        }
        let gone = (end..).map(|id| GetDlgItem(window, id)).take_while(|b| !b.is_null());
        gone.for_each(|b| _ = DestroyWindow(b));
    }
    redraw(window);
}

/// Shows the list that a button is in, with the focus on that one.
fn switch(window: HWND, to: i32) {
    let button = |id| unsafe { GetDlgItem(window, id) };
    let show = |on: bool, list: List| {
        let ids = VIEW.with_borrow(|v| v.as_ref().unwrap().ids(list));
        ids.into_iter().for_each(|id| _ = unsafe { ShowWindow(button(id), if on { SW_SHOWNA } else { SW_HIDE }) });
    };
    let list = line(to).0;
    show(true, list);
    // Before the others are hidden, as that would take the focus away.
    unsafe { SetFocus(button(to)) };
    [List::Games, List::Settings, List::Mods].into_iter().filter(|l| *l != list).for_each(|l| show(false, l));
    SWITCHED.store(unsafe { GetTickCount64() }, Ordering::Relaxed);
}

/// Steam can send a controller's button as a key too, so one press would go back and then quit, or open the settings and change one.
fn just_switched() -> bool {
    unsafe { GetTickCount64() }.saturating_sub(SWITCHED.load(Ordering::Relaxed)) < 300
}

fn back(window: HWND) {
    if just_switched() {
        return;
    }
    let item = |code: i32| ITEMS.iter().position(|i| i.code == code).unwrap();
    let from = match line(selected()).0 {
        List::Games => return close(window, item(QUIT)),
        // Starting a game would end the download halfway.
        List::Mods if VIEW.with_borrow(|v| v.as_ref().unwrap().mods.busy()) => return,
        List::Mods => MODS,
        List::Settings => collections::SETTINGS,
    };
    switch(window, FIRST + item(from) as i32);
    play(Sound::Cancel, false);
}

/// Does what the selected button is for.
fn pick(window: HWND) {
    if just_switched() {
        return;
    }
    match line(selected()) {
        (List::Games, i) if ITEMS[i].code == collections::SETTINGS => open_settings(window),
        (List::Games, i) if ITEMS[i].code == MODS => open_mods(window),
        (List::Games, i) if ITEMS[i].code == QUIT => back(window),
        (List::Games, i) if ITEMS[i].code == MELON && !VIEW.with_borrow_mut(|v| v.as_mut().unwrap().melon_ready()) => {
            play(Sound::Click, false);
            redraw(window);
        }
        (List::Games, i) => close(window, i),
        (List::Settings, BINDINGS) => original(window),
        (List::Settings, BACK) | (List::Mods, LEAVE) => back(window),
        (List::Settings, _) | (List::Mods, GAME) => change(window, true),
        (List::Mods, INSTALL) => {
            let link = copied(window);
            change_mods(window, |m| m.install(&link));
        }
        (List::Mods, UPDATE) => change_mods(window, Mods::update),
        (List::Mods, i) => change_mods(window, |m| m.toggle(i - ABOVE)),
    }
}

/// The text on the clipboard, or nothing.
fn copied(window: HWND) -> String {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(window) == 0 {
            return String::new();
        }
        let data = GetClipboardData(CF_UNICODETEXT);
        let text = if data.is_null() { null() } else { GlobalLock(data).cast::<u16>().cast_const() };
        let mut found = String::new();
        if !text.is_null() {
            let all = std::slice::from_raw_parts(text, GlobalSize(data) / 2);
            found = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
            GlobalUnlock(data);
        }
        CloseClipboard();
        found
    }
}

fn change_mods(window: HWND, change: impl FnOnce(&mut Mods)) {
    VIEW.with_borrow_mut(|v| change(&mut v.as_mut().unwrap().mods));
    play(Sound::Click, false);
    arrange(window);
}

fn change(window: HWND, forward: bool) {
    let id = selected();
    let setting = match line(id) {
        (List::Settings, i) => SETTINGS.get(i),
        (List::Mods, GAME) => return change_mods(window, |m| m.change_game(forward)),
        (List::Mods, i @ ABOVE..) => {
            let to = VIEW.with_borrow_mut(|v| v.as_mut().unwrap().mods.shift(i - ABOVE, forward));
            arrange(window);
            // The focus goes with the mod, and that makes the sound.
            if let Some(to) = to {
                unsafe { SetFocus(GetDlgItem(window, FIRST_MOD + (ABOVE + to) as i32)) };
            }
            return;
        }
        _ => None,
    };
    let Some(setting) = setting else { return };
    let result = VIEW.with_borrow_mut(|v| v.as_mut().unwrap().config.as_mut().unwrap().change(setting, forward));
    match result {
        Ok(false) => (),
        Ok(true) => {
            VIEW.with_borrow(|v| {
                let v = v.as_ref().unwrap();
                v.music.change(|m| m.volume = v.config.as_ref().map_or(1.0, Config::music));
            });
            play(Sound::Click, false);
            let name = VIEW.with_borrow(|v| v.as_ref().unwrap().name(id));
            // Only screen readers see this.
            unsafe { SetWindowTextW(GetDlgItem(window, id), name.as_ptr()) };
            redraw(window);
        }
        Err(e) => error(&e),
    }
}

/// A click on the left half of a value goes back. A mod's switch is between its arrows, so there only those count.
fn click(window: HWND, id: i32) {
    if let Some((width, _)) = arrows(id) {
        let mut mouse = POINT { x: 0, y: 0 };
        let is_mod = mod_line(id).is_some();
        let (back, forward) = VIEW.with_borrow(|v| {
            let v = v.as_ref().unwrap();
            let (right, part) = (v.place(id).right - v.px(14.0), v.px(if is_mod { width / 3.0 } else { width / 2.0 }));
            let left = right - v.px(width);
            (left..left + part, right - part..right)
        });
        unsafe {
            GetCursorPos(&mut mouse);
            ScreenToClient(window, &mut mouse);
        }
        if !is_mod || back.contains(&mouse.x) || forward.contains(&mouse.x) {
            return change(window, !back.contains(&mouse.x));
        }
    }
    pick(window);
}

/// Whether the mouse really moved. Windows also says so when something else moved under it.
unsafe fn mouse_moved() -> bool {
    static LAST: Mutex<Option<(i32, i32)>> = Mutex::new(None);
    let mut now = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut now) };
    LAST.lock().unwrap().replace((now.x, now.y)).is_some_and(|last| last != (now.x, now.y))
}

unsafe extern "system" fn message(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => match ((w & 0xffff) as i32, (w >> 16) as u32) {
                // Enter arrives here, as the focus is on a button that isn't a default one.
                (IDOK, _) => pick(window),
                (IDCANCEL, _) => back(window),
                // The focus also comes back to the same button, when switching windows.
                (id, BN_SETFOCUS) if id != selected() => {
                    let scrolled = VIEW.with_borrow_mut(|v| {
                        let v = v.as_mut().unwrap();
                        v.selected = id;
                        v.mods.forget_message();
                        if v.melon.is_none() {
                            v.status.clear();
                        }
                        mod_line(id).is_some_and(|i| v.mods.show(i))
                    });
                    if scrolled { arrange(window) } else { redraw(window) }
                    play(if id < FIRST_SETTING { Sound::Cursor } else { Sound::Click }, false);
                }
                (id, BN_CLICKED) => click(window, id),
                _ => (),
            },
            WM_TIMER => {
                let (finished, newer, melon) = VIEW.with_borrow_mut(|v| {
                    let v = v.as_mut().unwrap();
                    let newer = v.newer.try_recv().ok().flatten();
                    v.update = newer.clone().or(v.update.take());
                    (v.mods.finished(), newer.is_some(), v.melon_finished())
                });
                if finished {
                    arrange(window);
                } else if newer || melon.is_some() {
                    redraw(window);
                }
                if let Some(Err(e)) = melon {
                    error(&e);
                }
                // A controller that drops out for a moment hasn't let go of its buttons, otherwise they'd count again.
                let press = buttons().and_then(|b| PAD.lock().unwrap().press(b, GetTickCount64()));
                // Presses meant for another window must not reach this one behind it.
                let Some(press) = press.filter(|_| GetForegroundWindow() == window) else { return 0 };
                show_prompts(window, true);
                let confirm = VIEW.with_borrow(|v| {
                    let swapped = v.as_ref().unwrap().config.as_ref().is_some_and(Config::swapped);
                    if swapped { Press::Side } else { Press::Bottom }
                });
                let games = line(selected()).0 == List::Games;
                match press {
                    Press::Up | Press::Down => _ = SetFocus(GetNextDlgTabItem(window, GetFocus(), (press == Press::Up) as i32)),
                    Press::Left | Press::Right if !games => change(window, press == Press::Right),
                    Press::Left | Press::Right => (),
                    Press::Settings if games => open_settings(window),
                    Press::Settings => (),
                    p if p == confirm => pick(window),
                    _ => back(window),
                }
            }
            // How the arrow keys and Tab ask to move the focus. Only real dialogs do that by themselves.
            WM_NEXTDLGCTL => _ = SetFocus(if l != 0 { w as _ } else { GetNextDlgTabItem(window, GetFocus(), w as _) }),
            WM_MOUSEWHEEL => match line(selected()).0 {
                List::Games => (),
                List::Mods => _ = SetFocus(GetNextDlgTabItem(window, GetFocus(), ((w >> 16) as i16 > 0) as i32)),
                List::Settings => {
                    // The controller or the keyboard can have moved the focus away from the setting under the mouse.
                    let mut mouse = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut mouse);
                    let under = WindowFromPoint(mouse);
                    if GetParent(under) == window && under != GetFocus() {
                        SetFocus(under);
                    }
                    change(window, (w >> 16) as i16 > 0);
                }
            }
            // Arrives for the button under the mouse too, so pointing at a game shows its cover.
            WM_SETCURSOR => {
                if mouse_moved() && w as HWND != window && w as HWND != GetFocus() && GetForegroundWindow() == window {
                    SetFocus(w as _);
                }
                return DefWindowProcW(window, msg, w, l);
            }
            // Switching windows takes the focus off the button, and it isn't given back by itself.
            WM_ACTIVATE => {
                static LAST: AtomicI32 = AtomicI32::new(0);
                if w & 0xffff == 0 {
                    LAST.store(GetDlgCtrlID(GetFocus()), Ordering::Relaxed);
                } else if LAST.load(Ordering::Relaxed) >= FIRST {
                    SetFocus(GetDlgItem(window, LAST.load(Ordering::Relaxed)));
                }
            }
            WM_DRAWITEM => {
                let item = &*(l as *const DRAWITEMSTRUCT);
                VIEW.with_borrow(|v| {
                    let v = v.as_ref().unwrap();
                    let place = v.place(item.CtlID as i32);
                    v.show(item.hDC, place.left, place.top, item.rcItem);
                });
            }
            WM_PAINT => {
                let mut paint = std::mem::zeroed();
                let dc = BeginPaint(window, &mut paint);
                VIEW.with_borrow(|v| {
                    if let Some(v) = v {
                        v.show(dc, 0, 0, paint.rcPaint);
                    }
                });
                EndPaint(window, &paint);
            }
            // The picture covers all of it, and clearing it first would flicker.
            WM_ERASEBKGND => return 1,
            // The buttons do clear theirs, which would flash white.
            WM_CTLCOLORBTN => return GetStockObject(NULL_BRUSH) as _,
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, msg, w, l),
        }
        0
    }
}
