//! The Library: the games on this PC, found from the launchers' records,
//! and a page per game with its recordings and patterns.

use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icons;

use heatlog::library::{self, saved, Game, Launcher};

use crate::kit;
use crate::theme::{font, pal, GAP};
use crate::{App, Nav};

#[derive(Default)]
pub struct Library {
    pub games: Vec<Game>,
    rx: Option<Receiver<Vec<Game>>>,
    pub loaded: bool,
    /// The game whose page is open, by name.
    pub open: Option<String>,
    adding: bool,
    new_name: String,
    new_exe: String,
}

impl Library {
    /// Reads the launchers' records off the UI thread: it starts `reg`
    /// a few times, which takes a moment.
    pub fn load(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(library::games());
            ctx.request_repaint();
        });
        self.rx = Some(rx);
    }

    pub fn drain(&mut self) {
        if let Some(games) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.games = games;
            self.loaded = true;
            self.rx = None;
        }
    }

    /// Learns a game's program from one seen running, and saves it.
    pub fn learn(&mut self, running: &str, ctx: &egui::Context) {
        let mut saved = saved::load();
        if saved.learn(&self.games, running) && saved::save(&saved).is_ok() {
            self.load(ctx);
        }
    }

    fn change(
        &mut self,
        ctx: &egui::Context,
        edit: impl FnOnce(&mut saved::Saved),
    ) -> Option<String> {
        let mut saved = saved::load();
        edit(&mut saved);
        match saved::save(&saved) {
            Ok(()) => {
                self.load(ctx);
                None
            }
            Err(e) => Some(format!("could not save the library: {e:#}")),
        }
    }
}

fn in_games(app: &App, exe: &str) -> bool {
    app.settings_base
        .games
        .iter()
        .any(|g| g.eq_ignore_ascii_case(exe))
}

pub fn library(ui: &mut Ui, app: &mut App) -> Option<Nav> {
    if !app.library.loaded && app.library.rx.is_none() {
        app.library.load(ui.ctx());
    }
    if let Some(name) = app.library.open.clone() {
        if let Some(game) = app.library.games.iter().find(|g| g.name == name).cloned() {
            return game_page(ui, app, &game);
        }
        app.library.open = None;
    }
    let p = pal(ui);
    let count = app.library.games.len();
    let subtitle = match app.library.loaded {
        false => "Looking for games...".to_string(),
        true => format!(
            "{count} game{} on this PC, from your launchers' own records",
            if count == 1 { "" } else { "s" }
        ),
    };
    kit::page_header(ui, "Library", &subtitle, 300.0, |ui| {
        if kit::outline_button(ui, "Add a game").clicked() {
            app.library.adding = !app.library.adding;
        }
        if kit::outline_button(ui, "Look again")
            .on_hover_text("Read the launchers' records again")
            .clicked()
        {
            app.library.load(ui.ctx());
        }
    });

    if app.library.adding {
        kit::card(ui, |ui| {
            ui.label(RichText::new("Add a game").font(font::semibold(16.0)));
            ui.label(kit::muted(
                ui,
                "For a game no launcher lists. Its program name is in Task Manager \
                 (Details tab, Name column) while it runs.",
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut app.library.new_name).hint_text("GTA IV"));
                ui.add(egui::TextEdit::singleline(&mut app.library.new_exe).hint_text("GTAIV.exe"));
                let name = app.library.new_name.trim().to_string();
                let exe = app.library.new_exe.trim().to_string();
                let ok = !name.is_empty() && exe.to_ascii_lowercase().ends_with(".exe");
                if ui.add_enabled(ok, egui::Button::new("Add")).clicked() {
                    let ctx = ui.ctx().clone();
                    app.error = app.library.change(&ctx, |s| {
                        s.added.push(saved::Added { name, exe });
                    });
                    app.library.adding = false;
                    app.library.new_name.clear();
                    app.library.new_exe.clear();
                }
            });
        });
        ui.add_space(GAP);
    }

    if app.library.loaded && count == 0 {
        kit::card(ui, |ui| {
            ui.label(
                RichText::new("No games found")
                    .font(font::heading(20.0))
                    .color(p.text),
            );
            ui.label(kit::muted(
                ui,
                "heatlog reads Steam, Epic, Ubisoft Connect, the EA app, GOG, Xbox and \
                 Battle.net. Add a game by hand for any other launcher.",
            ));
        });
        return None;
    }

    let mut open = None;
    let mut toggle = None;
    let mut hide = None;
    kit::card(ui, |ui| {
        for (i, game) in app.library.games.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let title = ui.add(
                        egui::Label::new(
                            RichText::new(&game.name)
                                .font(font::semibold(15.0))
                                .color(p.text),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if title
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open = Some(game.name.clone());
                    }
                    let program = match &game.exe {
                        Some(exe) => exe.clone(),
                        None => "Program not known yet: play it once".to_string(),
                    };
                    ui.label(kit::muted(
                        ui,
                        format!("{} · {program}", game.launcher.name()),
                    ));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(icons::CARET_RIGHT)
                        .on_hover_text("Open")
                        .clicked()
                    {
                        open = Some(game.name.clone());
                    }
                    let hide_text = match game.launcher {
                        Launcher::Added => "Remove",
                        _ => "Not a game",
                    };
                    if kit::link(ui, hide_text).clicked() {
                        hide = Some(game.clone());
                    }
                    if let Some(exe) = &game.exe {
                        let mut on = in_games(app, exe);
                        if kit::toggle(ui, &mut on, true)
                            .on_hover_text("Auto-record it, and name its recordings after it")
                            .changed()
                        {
                            toggle = Some((exe.clone(), on));
                        }
                        ui.label(kit::muted(ui, "Your games"));
                    }
                });
            });
        }
    });

    if let Some(name) = open {
        app.library.open = Some(name);
    }
    if let Some((exe, on)) = toggle {
        app.set_game(exe, on);
    }
    if let Some(game) = hide {
        let ctx = ui.ctx().clone();
        app.error = app.library.change(&ctx, |s| match game.launcher {
            Launcher::Added => s.added.retain(|a| a.name != game.name),
            _ => s.hidden.push(game.dir.clone()),
        });
    }
    None
}

fn game_page(ui: &mut Ui, app: &mut App, game: &Game) -> Option<Nav> {
    let p = pal(ui);
    if kit::link(ui, &format!("{} Library", icons::CARET_LEFT)).clicked() {
        app.library.open = None;
        return None;
    }
    let mut detail = game.launcher.name().to_string();
    if !game.dir.as_os_str().is_empty() {
        detail += &format!(" · {}", game.dir.display());
    }
    kit::page_header(ui, &game.name, &detail, 0.0, |_| {});

    kit::card(ui, |ui| {
        ui.label(RichText::new("Your games").font(font::semibold(16.0)));
        match &game.exe {
            Some(exe) => {
                ui.horizontal(|ui| {
                    let mut on = in_games(app, exe);
                    if kit::toggle(ui, &mut on, true).changed() {
                        app.set_game(exe.clone(), on);
                    }
                    ui.label(
                        RichText::new(format!(
                            "Auto-record {exe} when it starts, and name its recordings after it"
                        ))
                        .color(p.text),
                    );
                });
            }
            None => {
                ui.label(kit::muted(
                    ui,
                    "heatlog doesn't know which program this game runs as yet. Record it once \
                     and it will find it in the game's folder.",
                ));
            }
        }
    });
    ui.add_space(GAP);

    let Some(exe) = &game.exe else {
        return None;
    };
    if let Some(line) = app.recordings.pattern(exe) {
        kit::card(ui, |ui| {
            kit::eyebrow(ui, "Patterns");
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(icons::REPEAT).color(p.muted));
                ui.label(RichText::new(line).font(font::medium(15.0)).color(p.text));
            });
        });
        ui.add_space(GAP);
    }

    let mut nav = None;
    kit::card(ui, |ui| {
        kit::eyebrow(ui, "Recordings");
        let rows: Vec<_> = app
            .recordings
            .rows
            .iter()
            .filter(|r| {
                r.game
                    .as_deref()
                    .is_some_and(|g| g.eq_ignore_ascii_case(exe))
            })
            .collect();
        if rows.is_empty() {
            ui.label(kit::muted(ui, "None yet."));
        }
        for row in rows {
            let fps = row
                .extra
                .as_ref()
                .and_then(|e| e.avg_fps)
                .map(|f| format!(" · {f:.0} FPS"))
                .unwrap_or_default();
            let text = format!(
                "{} · {}{fps}",
                row.started.format("%a %b %-d, %H:%M"),
                heatlog::report::fmt_time(row.duration_secs)
            );
            if kit::link(ui, &text).clicked() {
                nav = Some(Nav::Open(row.path.clone()));
            }
        }
    });
    nav
}
