#![windows_subsystem = "windows"]
mod mods;

use eframe::egui::{self, Align, Button, Layout, RichText, ScrollArea, TextEdit};
use mods::Mod;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::{fs, thread};

const LAUNCH: &str = r#"WINEDLLOVERRIDES="dinput8=n,b" %command%"#;

fn main() -> eframe::Result {
    eframe::run_native("Keyhole", Default::default(), Box::new(|cc| Ok(Box::new(Manager::new(cc)))))
}

fn is_game(dir: &Path) -> bool {
    dir.join("Image/dt").is_dir()
}

struct Manager {
    game: String,
    /// The DLL shipped next to the manager.
    dll: Option<Vec<u8>>,
    problem: Result<Option<&'static str>, String>,
    mods: Vec<Mod>,
    repo: String,
    message: Result<String, String>,
    /// A download that is running.
    job: Option<Receiver<Result<String, String>>>,
    /// The folder dialog that is open. It sends nothing when cancelled.
    picking: Option<Receiver<PathBuf>>,
    /// The mod waiting for a yes or no.
    removing: Option<usize>,
}

impl Manager {
    fn new(cc: &eframe::CreationContext) -> Self {
        let here = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).unwrap_or_default();
        let saved = || cc.storage.and_then(|s| s.get_string("game")).unwrap_or_default();
        let mut m = Self {
            game: if is_game(&here) { here.display().to_string() } else { saved() },
            dll: fs::read(here.join("dinput8.dll")).ok(),
            problem: Ok(None),
            mods: vec![],
            repo: String::new(),
            message: Ok(String::new()),
            job: None,
            picking: None,
            removing: None,
        };
        m.refresh();
        m
    }

    fn game(&self) -> PathBuf {
        self.game.trim().into()
    }

    fn folder(&self) -> PathBuf {
        self.game().join("mods")
    }

    fn refresh(&mut self) {
        self.mods.clear();
        if is_game(&self.game()) {
            self.problem = mods::problem(&self.game(), self.dll.as_deref());
            match mods::list(&self.folder()) {
                Ok(l) => self.mods = l,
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
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
        self.job = Some(rx);
    }

    /// Runs beside the window, which would look frozen while it waits for the dialog.
    fn pick_folder(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (ctx, start) = (ctx.clone(), self.game());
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
        self.picking = Some(rx);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let label = ui.label("Game folder");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(self.picking.is_none(), Button::new("Browse...")).clicked() {
                    self.pick_folder(ui.ctx());
                }
                let field = ui.add(TextEdit::singleline(&mut self.game).desired_width(f32::INFINITY));
                if field.labelled_by(label.id).changed() {
                    self.refresh();
                }
            });
        });
        if !is_game(&self.game()) {
            ui.label("Choose the folder the game is installed in, the one with KINGDOM HEARTS II FINAL MIX.exe.");
            return;
        }
        match self.problem.clone() {
            Ok(None) => (),
            Ok(Some(p)) => {
                ui.horizontal(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, p);
                    if ui.button("Set up").clicked() {
                        let r = mods::set_up(&self.game(), self.dll.as_deref());
                        self.done(r.map(|()| "The game is ready for mods".into()));
                    }
                });
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        if cfg!(target_os = "linux") {
            ui.horizontal(|ui| {
                ui.label("Steam launch option:");
                ui.code(LAUNCH);
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(LAUNCH.into());
                }
            });
        }
        ui.horizontal(|ui| {
            let label = ui.label("Add a mod");
            let field = ui.add(TextEdit::singleline(&mut self.repo).hint_text("author/repository on GitHub"));
            let enter = field.labelled_by(label.id).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Install").clicked() || enter {
                let (folder, repo) = (self.folder(), std::mem::take(&mut self.repo));
                self.message = Ok(format!("Installing {repo}..."));
                self.start(ui.ctx(), move || mods::install(&folder, &repo));
            }
            if ui.add_enabled(!self.mods.is_empty(), Button::new("Update all")).clicked() {
                let folder = self.folder();
                self.message = Ok("Looking for updates...".into());
                self.start(ui.ctx(), move || mods::update_all(&folder));
            }
            if ui.button("Open mods folder").clicked() {
                let open = if cfg!(windows) { "explorer" } else { "xdg-open" };
                let opened = fs::create_dir_all(self.folder()).and_then(|()| Command::new(open).arg(self.folder()).spawn());
                if let Err(e) = opened {
                    self.message = Err(format!("{open}: {e}"));
                }
            }
            if ui.button("Refresh").clicked() {
                self.done(Ok(String::new()));
            }
        });
    }

    /// The winning mod is on top, the way OpenKH shows them.
    fn list(&mut self, ui: &mut egui::Ui) {
        if self.mods.is_empty() {
            ui.label("No mods yet. Install one above, or put its folder in the mods folder.");
            return;
        }
        ui.weak("When two mods change the same thing, the higher one wins. Changes apply the next time the game starts.");
        let (mut switch, mut swap) = (None, None);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let last = self.mods.len() - 1;
            for (i, m) in self.mods.iter().enumerate().rev() {
                ui.push_id(&m.name, |ui| {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i < last, Button::new("Up")).clicked() {
                            swap = Some((i, i + 1));
                        }
                        if ui.add_enabled(i > 0, Button::new("Down")).clicked() {
                            swap = Some((i, i - 1));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Remove").clicked() {
                                self.removing = Some(i);
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(false), |ui| {
                                let mut on = m.on;
                                if ui.checkbox(&mut on, RichText::new(&m.title).strong()).on_hover_text(&m.name).changed() {
                                    switch = Some((i, on));
                                }
                                let about = egui::Label::new(RichText::new(m.about.replace(['\r', '\n'], " ")).weak());
                                ui.add(about.truncate());
                            });
                        });
                    });
                });
            }
        });
        if let Some((i, on)) = switch {
            let r = mods::set_enabled(&self.mods[i], on);
            self.done(r.map(|()| String::new()));
        }
        if let Some((a, b)) = swap {
            self.mods.swap(a, b);
            let r = mods::save_order(&self.folder(), self.mods.iter().map(|m| &m.name[..]));
            self.done(r.map(|()| String::new()));
        }
    }

    fn confirm_removal(&mut self, ui: &mut egui::Ui) {
        let Some(m) = self.removing.and_then(|i| self.mods.get(i)) else { return };
        let answer = egui::Modal::new(egui::Id::unique("remove")).show(ui.ctx(), |ui| {
            ui.heading(format!("Remove {}?", m.title));
            ui.label(if m.dir.is_symlink() {
                "It is a link, so the folder it points at stays."
            } else {
                "Its folder and everything in it will be deleted."
            });
            ui.horizontal(|ui| {
                let yes = ui.button("Remove").clicked();
                let no = ui.button("Cancel").clicked();
                (yes || no).then_some(yes)
            })
            .inner
        });
        if answer.inner == Some(true) {
            let r = mods::remove(m).map(|()| format!("Removed {}", m.title));
            self.done(r);
        }
        if answer.inner.is_some() || answer.should_close() {
            self.removing = None;
        }
    }
}

impl eframe::App for Manager {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if let Some(job) = &self.job {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("The download stopped unexpectedly".into())),
                Ok(r) => Some(r),
            };
            if let Some(r) = result {
                self.job = None;
                self.done(r);
            }
        }
        match self.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(dir)) => {
                self.picking = None;
                self.game = dir.display().to_string();
                self.done(Ok(String::new()));
            }
            Some(Err(TryRecvError::Disconnected)) => self.picking = None,
            _ => (),
        }
        let idle = self.job.is_none();
        egui::Panel::top("toolbar").show(ui, |ui| ui.add_enabled_ui(idle, |ui| self.toolbar(ui)));
        egui::Panel::bottom("message").show(ui, |ui| {
            ui.horizontal(|ui| {
                if !idle {
                    ui.spinner();
                }
                match &self.message {
                    Ok(m) => ui.label(m),
                    Err(e) => ui.colored_label(ui.visuals().error_fg_color, e),
                }
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if is_game(&self.game()) {
                ui.add_enabled_ui(idle, |ui| self.list(ui));
            }
        });
        self.confirm_removal(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("game", self.game.clone());
    }
}
