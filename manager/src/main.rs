#![windows_subsystem = "windows"]
mod icons;
mod kde;
mod pad;
mod play;

use dinput8::games::{GAMES, Game};
use dinput8::overlay::list_dir;
use eframe::egui::{self, Align, Button, Color32, FocusDirection, Id, Key, Layout, Response, RichText, ScrollArea, Stroke, StrokeKind, TextEdit, Theme, ThemePreference, Visuals, vec2};
use icons::Icons;
use keyhole_manager::mods::{self, Mod, Preset, RELEASES, is_game, release};
use keyhole_manager::update;
use pad::Pad;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;
use std::{fs, thread};

const LAUNCH: &str = r#"WINEDLLOVERRIDES="dinput8=n,b" %command%"#;
/// Screens with no more lines than a Steam Deck's get the touch layout.
const SMALL: f32 = 800.0;
/// Icon size in the PC layout's list.
const ICON: f32 = 40.0;
/// The focused control has to stand out from across a room.
const FOCUS: f32 = 3.0;

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../appimage/keyhole.png")).expect("the icon is a PNG");
    let window = egui::ViewportBuilder::default()
        // Wayland takes the icon from the .desktop file with this name.
        .with_app_id("keyhole")
        .with_icon(icon)
        .with_inner_size([1100.0, 700.0])
        .with_min_inner_size([800.0, 480.0]);
    let options = eframe::NativeOptions { viewport: window, ..Default::default() };
    eframe::run_native("Keyhole", options, Box::new(|cc| Ok(Box::new(Manager::open(cc)))))
}

/// Goes by the screen's real pixels, so a small window or a scaled laptop screen still counts as a PC.
fn small_screen(ctx: &egui::Context, raw: &egui::RawInput) -> bool {
    let window = raw.screen_rect.map(|r| r.size());
    // The shorter side, because the Deck's screen is built in sideways.
    raw.viewport().monitor_size.or(window).is_none_or(|s| (s.min_elem() * ctx.pixels_per_point()).round() <= SMALL)
}

fn style(s: &mut egui::Style, small: bool, visuals: Visuals) {
    let base = egui::Style::default();
    (s.text_styles, s.spacing) = (base.text_styles, base.spacing);
    // Big enough for a finger, or just comfortable for a mouse.
    let (text, height, padding, check) = if small { (1.4, 48.0, 14.0, 28.0) } else { (1.15, 32.0, 10.0, 20.0) };
    s.text_styles.values_mut().for_each(|f| f.size *= text);
    s.spacing.interact_size.y = height;
    s.spacing.button_padding = vec2(padding, 6.0);
    s.spacing.item_spacing = vec2(8.0, 6.0);
    s.spacing.icon_width = check;
    s.spacing.icon_width_inner = check * 0.65;
    s.visuals = visuals;
}

fn plain(theme: Theme) -> Visuals {
    let mut v = theme.default_visuals();
    let focus = Stroke::new(FOCUS, if v.dark_mode { Color32::from_rgb(90, 170, 255) } else { Color32::from_rgb(0, 90, 200) });
    v.widgets.active.bg_stroke = focus;
    v.selection.stroke = focus;
    if !v.dark_mode {
        // A text field is white on almost white, so it needs an outline.
        v.widgets.inactive.bg_stroke = v.widgets.noninteractive.bg_stroke;
    }
    v
}

/// A full-width line that is only as tall as it has to be.
fn row(ui: &mut egui::Ui, height: f32, layout: Layout, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), layout.with_main_wrap(false), add);
}

fn field(ui: &mut egui::Ui, height: f32, text: &mut String, hint: &str) -> Response {
    let edit = TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY).min_size(vec2(0.0, height));
    let field = ui.add(edit.align(egui::Align2::LEFT_CENTER));
    if field.has_focus() {
        // egui outlines it in the color of selected text, which doesn't stand out in a KDE color scheme.
        let focus = ui.visuals().widgets.active;
        ui.painter().rect_stroke(field.rect, focus.corner_radius, focus.bg_stroke, StrokeKind::Inside);
    }
    field
}

fn launch_option(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(LAUNCH.into());
        }
        ui.code(LAUNCH);
    });
}

fn background<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// What a yes deletes.
enum Remove {
    /// Its place in the list.
    Mod(usize),
    /// Its name.
    Preset(String),
}

struct Manager {
    /// The game whose mods are showing.
    game: &'static Game,
    /// Where each of `RELEASES` is installed.
    folders: [String; 2],
    /// The DLL shipped next to the manager.
    dll: Option<Vec<u8>>,
    /// The game menu shipped next to the manager.
    menu: Option<Vec<u8>>,
    /// Whether any of the game folders can have that menu, and all of those have it.
    menu_state: Option<bool>,
    problem: Result<Option<&'static str>, String>,
    mods: Vec<Mod>,
    repo: String,
    message: Result<String, String>,
    /// A download that is running.
    job: Option<Receiver<Result<String, String>>>,
    /// The game, while it runs after "Play".
    playing: Option<Child>,
    /// The version of Keyhole that is newer than this one.
    update: Option<String>,
    newer: Option<Receiver<Option<String>>>,
    /// The folder dialog that is open, and which release it's for. It sends nothing when cancelled.
    picking: Option<(usize, Receiver<PathBuf>)>,
    /// What is waiting for a yes or no, and the button that asked.
    removing: Option<(Remove, Id)>,
    /// Gets the focus back once the question is gone.
    refocus: Option<Id>,
    settings: bool,
    /// The presets are showing instead of the mods.
    choosing: bool,
    presets: Vec<Preset>,
    /// The name typed for a preset.
    preset: String,
    /// The code pasted to import a preset.
    code: String,
    pad: Receiver<Pad>,
    /// Name of the mod the details are about.
    selected: String,
    icons: Icons,
    /// The layout in use, touch or PC.
    small: Option<bool>,
    /// What the colors were last picked for: the layout, whether the window has the focus, and the theme setting.
    look: Option<(bool, bool, ThemePreference)>,
    /// Where a controller enters the list, while the list is showing.
    entry: Option<Id>,
    /// The controls of the mod the focus is on, from left to right.
    row: Option<[Id; 5]>,
    /// A controller has been used, so its buttons are worth explaining.
    pad_used: bool,
    /// Select was pressed on the controller this frame.
    pressed: bool,
    step: Option<FocusDirection>,
    /// The focused control moved in the list, so scroll after it.
    follow: bool,
}

impl Manager {
    fn new(game: &'static Game, folders: [String; 2], dll: Option<Vec<u8>>, menu: Option<Vec<u8>>, pad: Receiver<Pad>) -> Self {
        let mut m = Self {
            game,
            folders,
            dll,
            menu,
            menu_state: None,
            problem: Ok(None),
            mods: vec![],
            repo: String::new(),
            message: Ok(String::new()),
            job: None,
            playing: None,
            update: None,
            newer: None,
            picking: None,
            removing: None,
            refocus: None,
            settings: false,
            choosing: false,
            presets: vec![],
            preset: String::new(),
            code: String::new(),
            pad,
            pad_used: false,
            selected: String::new(),
            icons: Icons::new(),
            small: None,
            look: None,
            entry: None,
            row: None,
            pressed: false,
            step: None,
            follow: false,
        };
        m.refresh();
        m
    }

    fn open(cc: &eframe::CreationContext) -> Self {
        let here = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).unwrap_or_default();
        let saved = |key: &str| cc.storage.and_then(|s| s.get_string(key)).filter(|v| !v.is_empty());
        // One game stands for its release, because they are always installed together.
        let folder = |of: &Game| {
            let found = || mods::find_game(of).map(|g| g.display().to_string());
            let known = || saved(RELEASES[release(of)].key).or_else(found).unwrap_or_default();
            if is_game(&here, of) { here.display().to_string() } else { known() }
        };
        let [_, _, kh2, _, kh3d] = &GAMES;
        let last = saved("selected").and_then(|id| GAMES.iter().find(|g| g.id == id));
        let shipped = |name: &str| fs::read(here.join(name)).ok();
        let (dll, menu) = (shipped("dinput8.dll"), shipped("keyhole-menu.exe"));
        let mut m = Self::new(last.unwrap_or(kh2), [folder(kh2), folder(kh3d)], dll, menu, pad::listen(cc.egui_ctx.clone()));
        if update::app().is_some() {
            m.newer = Some(background(&cc.egui_ctx, || {
                update::clean_up();
                update::newer()
            }));
        }
        m
    }

    fn folder(&self) -> PathBuf {
        // Windows opens the wrong folder when a typed path has forward slashes, and this turns them around.
        PathBuf::from(self.folders[release(self.game)].trim()).components().collect()
    }

    fn mods_folder(&self) -> PathBuf {
        list_dir(&self.folder().join("mods"), self.game.id)
    }

    fn ready(&self) -> bool {
        is_game(&self.folder(), self.game)
    }

    fn reload(&mut self) {
        self.icons = Icons::new();
        self.done(Ok(String::new()));
    }

    fn refresh(&mut self) {
        self.mods.clear();
        self.presets.clear();
        self.menu_state = None;
        if self.ready() {
            let game = self.folder();
            let menus = self.menu_folders();
            self.menu_state = (!menus.is_empty()).then(|| menus.iter().all(|g| mods::has_menu(g)));
            self.problem = mods::problem(&game, self.dll.as_deref(), self.menu.as_deref());
            match mods::list(&self.mods_folder(), self.game) {
                Ok(l) => self.mods = l,
                Err(e) => self.message = Err(e),
            }
            match mods::presets(&self.mods_folder()) {
                Ok(p) => self.presets = p,
                Err(e) => self.message = Err(e),
            }
        }
    }

    /// Shows how an action went, then what is really on disk.
    fn done(&mut self, result: Result<String, String>) {
        self.message = result;
        self.refresh();
    }

    fn start(&mut self, ctx: &egui::Context, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
        self.job = Some(background(ctx, work));
    }

    /// Runs beside the window, which would look frozen while it waits for the dialog.
    fn pick_folder(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (ctx, start) = (ctx.clone(), self.folder());
        thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose the game folder");
            if start.is_dir() {
                dialog = dialog.set_directory(start);
            }
            if let Some(dir) = dialog.pick_folder() {
                let _ = tx.send(dir);
            }
            drop(tx);
            ctx.request_repaint();
        });
        self.picking = Some((release(self.game), rx));
    }

    /// Steam's on-screen keyboard only opens by itself for apps that ask for it.
    fn keyboard(&mut self, field: &Response) {
        let touched = field.clicked() && field.ctx.input(|i| i.pointer.any_click());
        if (touched || self.pressed && field.has_focus()) && std::env::var_os("SteamDeck").is_some_and(|v| v == "1") {
            if let Err(e) = Command::new("steam").arg("steam://open/keyboard").spawn() {
                self.message = Err(format!("The keyboard did not open, press Steam + X: {e}"));
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        self.games(ui);
        let ready = self.ready();
        if ready {
            self.actions(ui);
        }
        if let (Some(version), Some(app)) = (self.update.clone(), update::app()) {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Update Keyhole").clicked() {
                    self.message = Ok(format!("Downloading Keyhole v{version}..."));
                    let ctx = ui.ctx().clone();
                    self.start(ui.ctx(), move || {
                        update::install(&app, &version)?;
                        Command::new(&app).spawn().map_err(|e| format!("Updated, close Keyhole and open it again: {e}"))?;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        Ok("Restarting...".into())
                    });
                } else {
                    ui.label(format!("Keyhole v{version} is out. It restarts after the update."));
                }
            });
        }
        if self.settings || !ready {
            self.settings(ui, ready);
        }
        if !ready {
            ui.label(format!("Choose the folder {} is installed in, the one with {}.", self.game.title, self.game.exe));
            return;
        }
        match self.problem.clone() {
            Ok(None) => (),
            Ok(Some(p)) => {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Set up").clicked() {
                        let (game, dll, menu) = (self.folder(), self.dll.clone(), self.menu.clone());
                        self.message = Ok("Setting up...".into());
                        self.start(ui.ctx(), move || mods::set_up(&game, dll.as_deref(), menu.as_deref()).map(|()| "Set up is done".into()));
                    }
                    ui.colored_label(ui.visuals().warn_fg_color, p);
                });
                if !self.settings {
                    self.game_menu(ui);
                }
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        if self.needs_launch_option() {
            ui.label("Play loads your mods. To also have them when you start the game from Steam, right-click it there, choose Properties, and paste this under Launch Options:");
            launch_option(ui);
            ui.weak("This moves to Settings once the game has started with Keyhole.");
        }
    }

    /// Both collections get the same menu, as it's one list with the games of both.
    fn menu_folders(&self) -> Vec<PathBuf> {
        let folders = self.folders.iter().filter(|f| !f.trim().is_empty()).map(|f| PathBuf::from(f.trim()).components().collect());
        folders.filter(|f: &PathBuf| mods::can_have_menu(f)).collect()
    }

    /// Installs or removes Keyhole's game menu right away, like the switch of a mod.
    fn game_menu(&mut self, ui: &mut egui::Ui) {
        let Some(mut on) = self.menu_state else { return };
        let text = "Replace the slow game menus with Keyhole's, which has all the games in one list";
        let works = on || self.menu.is_some();
        if ui.add_enabled(works, egui::Checkbox::new(&mut on, text)).changed() {
            let done = mods::set_menus(&self.menu_folders(), self.menu.as_deref(), on);
            self.done(done.map(|()| if on { "Keyhole's game menu is installed" } else { "The original game menus are back" }.into()));
        }
        if !works {
            ui.weak("keyhole-menu.exe is not next to the manager. It's in the same download.");
        }
    }

    fn needs_launch_option(&self) -> bool {
        cfg!(target_os = "linux") && self.problem.is_ok() && mods::never_ran(&self.folder())
    }

    /// Buttons instead of a menu, so a controller or a finger gets to any game in one go.
    fn games(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for game in &GAMES {
                let now = game.id == self.game.id;
                if ui.add(Button::selectable(now, game.title)).clicked() && !now {
                    self.game = game;
                    self.preset.clear();
                    self.reload();
                }
            }
        });
    }

    fn actions(&mut self, ui: &mut egui::Ui) {
        let height = ui.spacing().interact_size.y;
        row(ui, height, Layout::right_to_left(Align::Center), |ui| {
            if ui.add_enabled(self.playing.is_none(), Button::new("Play")).clicked() {
                match play::start(&self.folder(), self.game) {
                    Ok(game) => (self.playing, self.message) = (Some(game), Ok(format!("Starting {}...", self.game.title))),
                    Err(e) => self.message = Err(e),
                }
            }
            if ui.toggle_value(&mut self.settings, "Settings").changed() {
                self.choosing = false;
            }
            if ui.toggle_value(&mut self.choosing, "Presets").changed() {
                self.settings = false;
            }
            if ui.add_enabled(!self.mods.is_empty(), Button::new("Update all")).clicked() {
                let folder = self.mods_folder();
                self.message = Ok("Looking for updates...".into());
                self.start(ui.ctx(), move || mods::update_all(&folder));
            }
            let install = ui.button("Install").clicked();
            let field = field(ui, height, &mut self.repo, "Add a mod: author/repository on GitHub");
            self.keyboard(&field);
            if install || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let (folder, game, repo) = (self.mods_folder(), self.game, std::mem::take(&mut self.repo));
                self.message = Ok(format!("Installing {repo}..."));
                self.start(ui.ctx(), move || mods::install(&folder, game, &repo));
            }
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui, ready: bool) {
        let height = ui.spacing().interact_size.y;
        row(ui, height, Layout::left_to_right(Align::Center), |ui| {
            let label = ui.label("Game folder");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(self.picking.is_none(), Button::new("Browse...")).clicked() {
                    self.pick_folder(ui.ctx());
                }
                let field = field(ui, height, &mut self.folders[release(self.game)], "").labelled_by(label.id);
                self.keyboard(&field);
                if field.changed() {
                    self.icons = Icons::new();
                    self.refresh();
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Theme");
            let mut theme = ui.ctx().options(|o| o.theme_preference);
            for (choice, name) in [(ThemePreference::System, "System"), (ThemePreference::Light, "Light"), (ThemePreference::Dark, "Dark")] {
                if ui.selectable_value(&mut theme, choice, name).changed() {
                    ui.ctx().set_theme(choice);
                    ui.ctx().request_repaint();
                }
            }
        });
        if !ready {
            return;
        }
        self.game_menu(ui);
        if cfg!(target_os = "linux") && !self.needs_launch_option() {
            ui.label("Steam launch option:");
            launch_option(ui);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open mods folder").clicked() {
                let open = if cfg!(windows) { "explorer" } else { "xdg-open" };
                let opened = fs::create_dir_all(self.mods_folder()).and_then(|()| Command::new(open).arg(self.mods_folder()).spawn());
                if let Err(e) = opened {
                    self.message = Err(format!("{open}: {e}"));
                }
            }
            if ui.button("Refresh").clicked() {
                self.reload();
            }
        });
    }

    /// Falls back to the winning mod.
    fn current(&self) -> Option<usize> {
        self.mods.iter().position(|m| m.name == self.selected).or(self.mods.len().checked_sub(1))
    }

    fn details(&self, ui: &mut egui::Ui) {
        let Some(m) = self.current().map(|i| &self.mods[i]) else { return };
        let room = vec2(ui.available_width(), ui.available_height() * 0.4);
        // A new mod starts at its top.
        ScrollArea::vertical().id_salt(&m.name).auto_shrink(false).show(ui, |ui| {
            // The PC layout has it next to the title in the list.
            if let Some(icon) = self.icons.get(&m.name).filter(|_| self.small == Some(true)) {
                ui.add(egui::Image::new(icon).fit_to_original_size(1.0).max_size(room));
            }
            ui.heading(&m.title);
            if let Some(author) = &m.author {
                ui.label(format!("By {author}"));
            }
            if !m.on {
                ui.weak("Turned off");
            }
            ui.separator();
            ui.label(if m.about.is_empty() { "This mod has no description." } else { &m.about });
            ui.separator();
            ui.weak(match m.dir.read_link() {
                Ok(target) => format!("Folder: {} (a link to {})", m.name, target.display()),
                Err(_) => format!("Folder: {}", m.name),
            });
        });
    }

    /// The winning mod is on top, the way OpenKH shows them.
    fn list(&mut self, ui: &mut egui::Ui) {
        let Some(selected) = self.current() else {
            ui.label(format!("No mods yet. Install one above, or put its folder in {}", self.mods_folder().display()));
            return;
        };
        ui.weak("When two mods change the same thing, the higher one wins. Changes apply the next time the game starts.");
        let (mut switch, mut swap) = (None, None);
        let follow = std::mem::take(&mut self.follow);
        let small = self.small == Some(true);
        let control = ui.spacing().interact_size.y;
        let height = if small { control } else { ICON };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let last = self.mods.len() - 1;
            for (i, m) in self.mods.iter().enumerate().rev() {
                // A fixed id, so the focus stays with the mod when it moves to another row.
                ui.scope_builder(egui::UiBuilder::new().scope_id(Id::unique(("mod", &m.name))), |ui| {
                    row(ui, height, Layout::right_to_left(Align::Center), |ui| {
                        let remove = ui.button("Remove");
                        if remove.clicked() {
                            self.removing = Some((Remove::Mod(i), remove.id));
                        }
                        // Dimmed instead of disabled at the ends, or a controller would skip to another row's button.
                        let arrow = |ui: &mut egui::Ui, text: &str, works: bool| {
                            let text = RichText::new(text);
                            ui.button(if works { text } else { text.weak() })
                        };
                        let down = arrow(ui, "Down", i > 0);
                        let up = arrow(ui, "Up", i < last);
                        if up.clicked() && i < last {
                            swap = Some((i, i + 1));
                        }
                        if down.clicked() && i > 0 {
                            swap = Some((i, i - 1));
                        }
                        let left = Layout::left_to_right(Align::Center);
                        let (check, title) = ui
                            .with_layout(left, |ui| {
                                let mut on = m.on;
                                let check = ui.add_sized([control, control], egui::Checkbox::without_text(&mut on));
                                check.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &m.title));
                                if check.changed() {
                                    switch = Some((i, on));
                                }
                                if !small {
                                    let (place, icon) = ui.allocate_exact_size(vec2(ICON, ICON), egui::Sense::CLICK);
                                    if let Some(texture) = self.icons.get(&m.name) {
                                        let size = texture.resolution_vec2();
                                        let fit = egui::Rect::from_center_size(place.center(), size * (ICON / size.max_elem()));
                                        egui::Image::new(texture).paint_at(ui, fit);
                                    }
                                    if icon.clicked() {
                                        self.selected = m.name.clone();
                                    }
                                }
                                let text = RichText::new(&m.title).strong();
                                let title = Button::selectable(i == selected, text).truncate();
                                // As wide as the row allows, to be easy to touch.
                                let fill = left.with_main_justify(true).with_main_align(Align::Min);
                                (check, ui.with_layout(fill, |ui| ui.add(title)).inner)
                            })
                            .inner;
                        if i == selected {
                            self.entry = Some(title.id);
                        }
                        let row = [&check, &title, &up, &down, &remove];
                        for r in row {
                            if r.has_focus() {
                                self.row = Some(row.map(|r| r.id));
                            }
                            if r.clicked() || r.has_focus() {
                                self.selected = m.name.clone();
                            }
                            if r.gained_focus() || follow && r.has_focus() {
                                r.scroll_to_me(None);
                            }
                        }
                    });
                });
            }
        });
        if let Some((i, on)) = switch {
            let r = mods::set_enabled(&self.mods[i], on);
            self.icons.retry(&self.mods[i].name);
            self.done(r.map(|()| String::new()));
        }
        if let Some((a, b)) = swap {
            self.mods.swap(a, b);
            self.follow = true;
            let r = mods::save_order(&self.mods_folder(), self.mods.iter().map(|m| &m.name[..]));
            self.done(r.map(|()| String::new()));
        }
    }

    fn presets(&mut self, ui: &mut egui::Ui) {
        let height = ui.spacing().interact_size.y;
        ui.weak("A preset remembers which mods are on, and their order. Loading one turns every other mod off.");
        row(ui, height, Layout::right_to_left(Align::Center), |ui| {
            let known = self.presets.iter().any(|p| p.name == self.preset.trim());
            let save = ui.button(if known { "Replace" } else { "Save" }).clicked();
            let field = field(ui, height, &mut self.preset, "Name for the mods that are on now");
            self.keyboard(&field);
            if save || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let r = mods::save_preset(&self.mods_folder(), &self.preset, &self.mods);
                self.done(r.map(|()| format!("Saved {}", self.preset.trim())));
            }
        });
        row(ui, height, Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Import ZIP...").clicked() {
                let (folder, game) = (self.mods_folder(), self.game);
                self.message = Ok("Importing...".into());
                self.start(ui.ctx(), move || {
                    let dialog = rfd::FileDialog::new().set_title("Choose an exported preset").add_filter("ZIP", &["zip"]);
                    dialog.pick_file().map_or(Ok(String::new()), |zip| mods::import_zip(&folder, game, &zip))
                });
            }
            let import = ui.button("Import").clicked();
            let field = field(ui, height, &mut self.code, "Paste a preset code from someone else");
            self.keyboard(&field);
            if import || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let (folder, game, code) = (self.mods_folder(), self.game, std::mem::take(&mut self.code));
                self.message = Ok("Importing...".into());
                self.start(ui.ctx(), move || mods::import(&folder, game, &code, None));
            }
        });
        ui.weak("Importing installs the mods you don't have. Mods can run programs, so only import presets from people you trust.");
        let (mut load, mut export) = (None, None);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, p) in self.presets.iter().enumerate() {
                ui.scope_builder(egui::UiBuilder::new().scope_id(Id::unique(("preset", &p.name))), |ui| {
                    row(ui, height, Layout::right_to_left(Align::Center), |ui| {
                        let remove = ui.button("Remove");
                        if remove.clicked() {
                            self.removing = Some((Remove::Preset(p.name.clone()), remove.id));
                        }
                        let open = ui.button("Load");
                        if open.clicked() {
                            load = Some(i);
                        }
                        let share = ui.button("Export");
                        if share.clicked() {
                            export = Some(i);
                        }
                        for r in [&remove, &open, &share] {
                            if r.gained_focus() {
                                r.scroll_to_me(None);
                            }
                        }
                        let count = p.mods.len();
                        ui.weak(if count == 1 { "1 mod".into() } else { format!("{count} mods") });
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(&p.name).truncate()));
                    });
                });
            }
        });
        if let Some(i) = export {
            self.export(ui.ctx(), i);
        }
        if let Some(i) = load {
            let r = mods::load_preset(&self.mods_folder(), &self.presets[i], &self.mods);
            // Ready to be replaced after a change to its mods.
            self.preset = self.presets[i].name.clone();
            self.choosing = false;
            self.icons = Icons::new();
            self.done(r);
        }
    }

    /// Copies a code, or saves a ZIP if some of the mods aren't on GitHub.
    fn export(&mut self, ctx: &egui::Context, i: usize) {
        let preset = &self.presets[i];
        let export = match mods::export(self.game, preset, &self.mods) {
            Ok(e) => e,
            Err(e) => return self.message = Err(e),
        };
        if !export.needs_zip() {
            self.message = Ok(format!("Copied a code for {}, paste it to whoever you want to share it with", preset.name));
            return ctx.copy_text(export.code);
        }
        let file: String = preset.name.chars().map(|c| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).collect();
        self.message = Ok("Some of these mods aren't on GitHub, so this makes a ZIP with them in it...".into());
        self.start(ctx, move || {
            let dialog = rfd::FileDialog::new().set_title("Export the preset").set_file_name(format!("{file}.zip"));
            let Some(to) = dialog.add_filter("ZIP", &["zip"]).save_file() else { return Ok(String::new()) };
            mods::write_zip(&to, &export).map(|()| format!("Exported to {}", to.display()))
        });
    }

    fn confirm_removal(&mut self, ui: &mut egui::Ui) {
        let Some((what, asked)) = &self.removing else { return };
        let asked = *asked;
        let (name, warning) = match what {
            Remove::Mod(i) => {
                let Some(m) = self.mods.get(*i) else { return };
                let link = "It is a link, so the folder it points at stays.";
                (&m.title, if m.dir.is_symlink() { link } else { "Its folder and everything in it will be deleted." })
            }
            Remove::Preset(name) => (name, "The mods in it stay installed."),
        };
        let answer = egui::Modal::new(egui::Id::unique("remove")).show(ui.ctx(), |ui| {
            ui.heading(format!("Remove {name}?"));
            ui.label(warning);
            ui.horizontal(|ui| {
                let (yes, no) = (ui.button("Remove"), ui.button("Cancel"));
                if !yes.has_focus() && !no.has_focus() {
                    no.request_focus();
                }
                (yes.clicked() || no.clicked()).then_some(yes.clicked())
            })
            .inner
        });
        if answer.inner == Some(true) {
            let r = match what {
                Remove::Mod(i) => mods::remove(&self.mods[*i]),
                Remove::Preset(name) => mods::delete_preset(&self.mods_folder(), name),
            };
            let removed = format!("Removed {name}");
            self.done(r.map(|()| removed));
        }
        if answer.inner.is_some() || answer.should_close() {
            self.removing = None;
            self.refocus = Some(asked);
        }
    }
}

impl eframe::App for Manager {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let small = small_screen(ctx, raw);
        self.small = Some(small);
        let theme = ctx.options(|o| o.theme_preference);
        // shortcut: a new KDE color scheme shows up when the window gains or loses the focus, watch the file if that's too late.
        let look = Some((small, raw.focused, theme));
        if self.look != look {
            self.look = look;
            let kde = if cfg!(target_os = "linux") && theme == ThemePreference::System { kde::visuals() } else { None };
            for theme in [Theme::Dark, Theme::Light] {
                let visuals = kde.clone().unwrap_or_else(|| plain(theme));
                ctx.style_mut_of(theme, |s| style(s, small, visuals));
            }
        }
        // Arrow keys move the same way the D-pad does, except inside a text field.
        if !ctx.text_edit_focused() {
            raw.events.retain(|e| {
                let egui::Event::Key { key, pressed: true, modifiers: egui::Modifiers::NONE, .. } = e else { return true };
                self.step = Some(match key {
                    Key::ArrowUp => FocusDirection::Up,
                    Key::ArrowDown => FocusDirection::Down,
                    Key::ArrowLeft => FocusDirection::Left,
                    Key::ArrowRight => FocusDirection::Right,
                    _ => return true,
                });
                false
            });
        }
        self.pressed = false;
        for p in self.pad.try_iter() {
            self.pad_used = true;
            let key = match p {
                Pad::Move(d) => {
                    self.step = Some(d);
                    continue;
                }
                Pad::Select => {
                    self.pressed = true;
                    Key::Space
                }
                Pad::Back if self.removing.is_some() => Key::Escape,
                // Escape would also drop the focus.
                Pad::Back => {
                    (self.settings, self.choosing) = (false, false);
                    continue;
                }
            };
            for pressed in [true, false] {
                raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() });
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if let Some(id) = self.refocus {
            // A dialog keeps the focus from everything behind it for one frame after it closes.
            if ui.memory(|m| m.top_modal_layer().is_none()) {
                ui.memory_mut(|m| m.request_focus(id));
                self.refocus = None;
            }
            ui.ctx().request_repaint();
        }
        let step = self.step.take();
        if let Some(d) = step {
            // Not sent as arrow keys, because a text field would keep those for its cursor.
            let focused = ui.memory(|m| m.focused());
            // Everything in a row is equally far below the wide text field, so say where to go.
            let enter = focused.is_none() || self.row.is_none() && d == FocusDirection::Down && self.problem == Ok(None);
            // A title is so wide that egui finds the buttons above the list closer than the ones beside it.
            let beside = self.row.and_then(|row| {
                let at = row.iter().position(|id| Some(*id) == focused)?;
                match d {
                    FocusDirection::Left => Some(row[at.saturating_sub(1)]),
                    FocusDirection::Right => Some(row[(at + 1).min(row.len() - 1)]),
                    _ => None,
                }
            });
            match beside.or(self.entry.filter(|_| enter && self.removing.is_none())) {
                Some(id) => ui.memory_mut(|m| m.request_focus(id)),
                None => ui.memory_mut(|m| m.move_focus(if focused.is_some() { d } else { FocusDirection::Next })),
            }
        }
        if let Some(job) = &self.job {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("The download stopped unexpectedly".into())),
                Ok(r) => Some(r),
            };
            if let Some(r) = result {
                self.job = None;
                self.icons = Icons::new();
                self.done(r);
            }
        }
        if let Some(found) = self.newer.as_ref().and_then(|n| n.try_recv().ok()) {
            (self.update, self.newer) = (found, None);
        }
        if let Some(game) = &mut self.playing {
            match game.try_wait() {
                // Nothing else wakes the window when the game closes.
                Ok(None) => ui.ctx().request_repaint_after(Duration::from_secs(1)),
                Ok(Some(status)) => (self.playing, self.message) = (None, Ok(format!("The game closed ({status})"))),
                Err(e) => (self.playing, self.message) = (None, Err(e.to_string())),
            }
        }
        match self.picking.as_ref().map(|(of, rx)| (*of, rx.try_recv())) {
            Some((of, Ok(dir))) => {
                self.picking = None;
                self.folders[of] = dir.display().to_string();
                self.reload();
            }
            Some((_, Err(TryRecvError::Disconnected))) => self.picking = None,
            _ => (),
        }
        let idle = self.job.is_none();
        egui::Panel::top("toolbar").show(ui, |ui| ui.add_enabled_ui(idle, |ui| self.toolbar(ui)));
        egui::Panel::bottom("message").show(ui, |ui| {
            // A long list of failed updates must not push the mods off a small screen.
            ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if !idle {
                        ui.spinner();
                    }
                    match &self.message {
                        Ok(m) if m.is_empty() && self.pad_used => ui.weak("D-pad: move    A: select    B: back"),
                        Ok(m) => ui.label(m),
                        Err(e) => ui.colored_label(ui.visuals().error_fg_color, e),
                    }
                });
            });
        });
        self.entry = None;
        self.row = None;
        // On a small screen there is no room for the settings and the mods.
        let show = self.ready() && !self.settings;
        self.icons.update(ui.ctx(), &self.mods);
        if show && !self.choosing && !self.mods.is_empty() {
            let width = ui.available_width() * 0.4;
            egui::Panel::right("details").resizable(false).exact_size(width).show(ui, |ui| self.details(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if show {
                ui.add_enabled_ui(idle, |ui| if self.choosing { self.presets(ui) } else { self.list(ui) });
            }
        });
        self.confirm_removal(ui);
        // The focus lands at the end of this frame, so the list scrolls to it in the next one.
        if step.is_some() || ui.input(|i| i.key_pressed(Key::Tab)) {
            self.follow = true;
            ui.ctx().request_repaint();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("selected", self.game.id.into());
        for (release, folder) in RELEASES.iter().zip(&self.folders) {
            storage.set_string(release.key, folder.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;
    use std::sync::mpsc::Sender;

    struct Rig {
        ctx: egui::Context,
        app: Manager,
        pad: Sender<Pad>,
        screen: egui::Vec2,
    }

    impl Rig {
        fn frame(&mut self) {
            let screen = egui::Rect::from_min_size(Default::default(), self.screen);
            let mut raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            self.app.raw_input_hook(&self.ctx, &mut raw);
            let app = &mut self.app;
            self.ctx.run_ui(raw, |ui| app.ui(ui, &mut eframe::Frame::_new_kittest())).textures_delta.clear();
        }
        fn press(&mut self, p: Pad) {
            self.pad.send(p).unwrap();
            (0..40).for_each(|_| self.frame());
        }
        fn focus(&self) -> Option<egui::Rect> {
            let id = self.ctx.memory(|m| m.focused())?;
            Some(self.ctx.read_response(id)?.rect)
        }
    }

    #[test]
    fn a_controller_reaches_everything_on_a_deck() {
        controller_reaches_everything("deck", vec2(1280.0, 800.0), 48.0);
    }

    #[test]
    fn a_controller_reaches_everything_on_a_pc() {
        controller_reaches_everything("pc", vec2(1920.0, 1080.0), 32.0);
    }

    #[test]
    fn the_layout_goes_by_the_real_screen() {
        let ctx = egui::Context::default();
        let small = |screen: Option<egui::Vec2>, window| {
            let mut raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Default::default(), window)), ..Default::default() };
            raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().monitor_size = screen;
            small_screen(&ctx, &raw)
        };
        let window = vec2(900.0, 500.0);
        assert!(small(Some(vec2(1280.0, 800.0)), window) && small(Some(vec2(800.0, 1280.0)), window));
        assert!(!small(Some(vec2(1920.0, 1080.0)), window), "a small window on a PC");
        assert!(small(None, window));
    }

    fn controller_reaches_everything(name: &str, screen: egui::Vec2, touch: f32) {
        let game = std::env::temp_dir().join(format!("keyhole-{name}-{}", std::process::id()));
        fs::create_dir_all(game.join("Image/dt")).unwrap();
        for i in 10..40 {
            fs::create_dir_all(game.join(format!("mods/m{i}/kh2"))).unwrap();
        }
        fs::create_dir_all(game.join("mods/bbs/other/bbs")).unwrap();
        for g in &GAMES[..4] {
            fs::write(game.join(g.exe), "").unwrap();
        }
        fs::write(game.join("dinput8.dll"), "keyhole.log Dream Drop Distance").unwrap();
        // One test has the launch option above the list and the other doesn't, as that moves everything.
        if name == "pc" {
            fs::write(game.join("keyhole.log"), "").unwrap();
        }
        let (pad, rx) = channel();
        let ctx = egui::Context::default();
        let mut t = Rig { ctx, app: Manager::new(&GAMES[2], [game.display().to_string(), String::new()], None, None, rx), pad, screen };
        let jpeg = game.join("mods/m39/icon.png");
        image::RgbImage::new(2, 2).save_with_format(jpeg, image::ImageFormat::Jpeg).unwrap();
        fs::write(game.join("mods/m38/icon.png"), "not a picture").unwrap();
        let top = |t: &Rig| t.app.mods.last().unwrap().name.clone();
        t.frame();

        // The first press lands on a title. The toolbar is one up, and down comes back.
        t.press(Pad::Move(FocusDirection::Down));
        let title = t.focus().unwrap();
        t.press(Pad::Move(FocusDirection::Up));
        assert!(t.focus().unwrap().bottom() < title.top());
        t.press(Pad::Move(FocusDirection::Down));
        assert_eq!(t.focus(), Some(title));
        let waited = std::time::Instant::now();
        while t.app.icons.get("m39").is_none() {
            assert!(waited.elapsed().as_secs() < 10, "the icon never loaded");
            t.frame();
        }
        assert!(t.app.icons.get("m38").is_none(), "a broken icon is left out");
        t.press(Pad::Select);
        assert!(t.app.mods.last().unwrap().on, "the title only selects");
        t.press(Pad::Move(FocusDirection::Left));
        t.press(Pad::Select);
        assert!(!t.app.mods.last().unwrap().on, "select turns the mod off");
        t.press(Pad::Select);

        // Each game has its own mods, and one that isn't installed asks for its folder.
        let title = t.focus().unwrap();
        let mut switch = |to: usize| {
            (0..3).for_each(|_| t.press(Pad::Move(FocusDirection::Up)));
            for d in [FocusDirection::Left, FocusDirection::Right] {
                let steps = if d == FocusDirection::Left { 4 } else { to };
                (0..steps).for_each(|_| t.press(Pad::Move(d)));
            }
            t.press(Pad::Select);
            (t.app.game.id, t.app.mods.len())
        };
        assert_eq!(switch(3), ("bbs", 1));
        assert_eq!(switch(2), ("kh2", 30));
        t.press(Pad::Move(FocusDirection::Down));
        t.press(Pad::Move(FocusDirection::Left));
        assert_eq!(t.focus(), Some(title), "back in the list");
        t.app.game = &GAMES[4];
        t.app.reload();
        t.frame();
        assert!(!t.app.ready() && t.app.mods.is_empty());
        t.app.game = &GAMES[2];
        t.app.reload();
        t.frame();

        t.app.settings = true;
        for theme in [Theme::Light, Theme::Dark] {
            t.ctx.set_theme(theme);
            t.frame();
            assert_eq!(t.ctx.global_style().visuals, plain(theme), "a chosen theme wins over KDE's colors");
        }
        t.press(Pad::Back);
        assert!(!t.app.settings);

        // "Up" does nothing for the first mod. "Down" moves it, and the focus follows.
        t.press(Pad::Move(FocusDirection::Right));
        t.press(Pad::Move(FocusDirection::Right));
        t.press(Pad::Select);
        assert_eq!(top(&t), "m39");
        t.press(Pad::Move(FocusDirection::Right));
        t.press(Pad::Select);
        assert_eq!(top(&t), "m38");
        t.press(Pad::Select);
        assert_eq!(t.app.mods[27].name, "m39");
        assert_eq!(t.app.selected, "m39");
        t.press(Pad::Move(FocusDirection::Down));
        assert_eq!(t.app.selected, "m36", "the details follow the focus");

        // Every mod can be reached, and stays on screen.
        for _ in 0..40 {
            t.press(Pad::Move(FocusDirection::Down));
            let r = t.focus().expect("focus was lost");
            assert!(r.top() >= 0.0 && r.bottom() <= screen.y, "off screen: {r:?}");
            assert!(r.height() >= touch, "too small to touch: {r:?}");
        }
        let before = t.focus();
        t.press(Pad::Move(FocusDirection::Right));
        t.press(Pad::Select);
        assert!(t.app.removing.is_some());
        t.press(Pad::Back);
        assert!(t.app.removing.is_none() && t.app.mods.len() == 30);
        assert_eq!(t.focus().unwrap().y_range(), before.unwrap().y_range(), "back where it was");

        // Cancel has the focus first, so a double press never deletes.
        t.press(Pad::Select);
        t.press(Pad::Select);
        assert!(t.app.removing.is_none() && t.app.mods.len() == 30);
        t.press(Pad::Select);
        t.press(Pad::Move(FocusDirection::Left));
        t.press(Pad::Select);
        assert_eq!(t.app.mods.len(), 29);

        // Presets are loaded and removed without a mouse too.
        mods::save_preset(&t.app.mods_folder(), "Pack", &t.app.mods[..3]).unwrap();
        t.app.reload();
        t.app.choosing = true;
        t.frame();
        (0..10).for_each(|_| t.press(Pad::Move(FocusDirection::Down)));
        (0..3).for_each(|_| t.press(Pad::Move(FocusDirection::Right)));
        t.press(Pad::Select);
        assert!(matches!(&t.app.removing, Some((Remove::Preset(name), _)) if name == "Pack"));
        t.press(Pad::Back);
        assert!(t.app.removing.is_none() && t.app.choosing);
        t.press(Pad::Move(FocusDirection::Left));
        t.press(Pad::Select);
        assert!(!t.app.choosing && t.app.mods.iter().filter(|m| m.on).count() == 3);
        fs::remove_dir_all(&game).unwrap();
    }
}
