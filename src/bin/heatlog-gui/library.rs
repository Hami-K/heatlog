//! The Library: the games on this PC, found from the launchers' records,
//! and a page per game with its recordings and patterns.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icons;

use heatlog::library::{self, saved, Game, Launcher};
use heatlog::tweaks;

use crate::exe_icon;
use crate::kit;
use crate::theme::{font, pal, GAP};
use crate::{App, Nav};

/// The games, and each one's icon if its program had one.
type Found = (Vec<Game>, Vec<Option<exe_icon::Pixels>>);

#[derive(Default)]
pub struct Library {
    pub games: Vec<Game>,
    /// Each game's icon, by name, read from its program on disk.
    pub icons: std::collections::HashMap<String, egui::TextureHandle>,
    rx: Option<Receiver<Found>>,
    pub loaded: bool,
    /// How many games are hidden, for "Show them again".
    hidden: usize,
    /// The game whose page is open, by name.
    pub open: Option<String>,
    adding: bool,
    new_name: String,
    new_exe: String,
    /// The open game's tweaks, read from the registry once when its page
    /// opens rather than every frame.
    tweaks: Option<Tweaks>,
    /// "Choose its program": the folder's programs, read when the menu
    /// opens rather than every frame.
    candidates: Option<Vec<String>>,
}

struct Tweaks {
    game: String,
    /// The game's program on disk; None when it can't be found.
    exe: Option<PathBuf>,
    fast_gpu: bool,
    fso_off: bool,
}

impl Tweaks {
    fn read(game: &Game) -> Self {
        let exe = library::exe_path(game);
        Self {
            game: game.name.clone(),
            fast_gpu: exe.as_deref().is_some_and(tweaks::on_fast_gpu),
            fso_off: exe.as_deref().is_some_and(tweaks::fso_off),
            exe,
        }
    }
}

impl Library {
    /// Reads the launchers' records off the UI thread: it starts `reg`
    /// a few times, which takes a moment.
    pub fn load(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let games = library::games();
            let icons = games
                .iter()
                .map(|g| library::exe_path(g).and_then(|exe| exe_icon::of_exe(&exe)))
                .collect();
            let _ = tx.send((games, icons));
            ctx.request_repaint();
        });
        self.rx = Some(rx);
        self.loaded = false;
    }

    pub fn drain(&mut self, ctx: &egui::Context) {
        if let Some((games, icons)) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.icons = games
                .iter()
                .zip(icons)
                .filter_map(|(g, icon)| Some((g.name.clone(), texture(ctx, &g.name, icon?))))
                .collect();
            self.games = games;
            let mut hidden = saved::load().hidden;
            hidden.sort();
            hidden.dedup();
            self.hidden = hidden.len();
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

pub fn texture(
    ctx: &egui::Context,
    name: &str,
    (w, h, rgba): exe_icon::Pixels,
) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    ctx.load_texture(format!("icon-{name}"), image, egui::TextureOptions::LINEAR)
}

/// A program's icon at `size`, or the same space left empty.
pub fn icon(ui: &mut Ui, texture: Option<&egui::TextureHandle>, size: f32) {
    match texture {
        Some(t) => {
            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(size, size)));
        }
        None => {
            // Same footprint as a real icon, so every row's text lines up.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                icons::GAME_CONTROLLER,
                egui::FontId::proportional(size * 0.8),
                pal(ui).muted,
            );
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
        show_hidden(ui, app);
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
                icon(ui, app.library.icons.get(&game.name), 32.0);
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
                    let (hide_text, why) = match game.launcher {
                        Launcher::Added => ("Remove", "Take this game out of the Library"),
                        _ => ("Hide", "Not a game? Hide it from the Library"),
                    };
                    if ui
                        .add(egui::Button::new(kit::muted(ui, hide_text)).frame(false))
                        .on_hover_text(why)
                        .clicked()
                    {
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
            _ if s.hidden.contains(&game.dir) => {}
            _ => s.hidden.push(game.dir.clone()),
        });
        // The rescan takes a few seconds: take it off the list now.
        app.library.games.retain(|g| g.name != game.name);
        if game.launcher != Launcher::Added {
            app.library.hidden += 1;
        }
    }
    show_hidden(ui, app);
    None
}

/// "N hidden · Show them again", the way back from Hide.
fn show_hidden(ui: &mut Ui, app: &mut App) {
    let n = app.library.hidden;
    if n == 0 {
        return;
    }
    ui.add_space(GAP / 2.0);
    ui.horizontal(|ui| {
        ui.label(kit::muted(
            ui,
            format!("{n} hidden as not game{}", if n == 1 { "" } else { "s" }),
        ));
        if kit::link(ui, "Show them again").clicked() {
            let ctx = ui.ctx().clone();
            app.error = app.library.change(&ctx, |s| s.hidden.clear());
            app.library.hidden = 0;
        }
    });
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
                     and it will find it in the game's folder, or choose it here.",
                ));
                let mut chosen = None;
                let menu = ui.menu_button("Choose its program", |ui| {
                    let found = app
                        .library
                        .candidates
                        .get_or_insert_with(|| library::candidates(game));
                    if found.is_empty() {
                        ui.label(kit::muted(ui, "No programs found in its folder."));
                    }
                    for exe in found.iter() {
                        if ui.button(exe).clicked() {
                            chosen = Some(exe.clone());
                            ui.close_menu();
                        }
                    }
                });
                if menu.inner.is_none() {
                    app.library.candidates = None;
                }
                if let Some(exe) = chosen {
                    let ctx = ui.ctx().clone();
                    let dir = game.dir.clone();
                    app.error = app.library.change(&ctx, |s| s.choose(&dir, &exe));
                }
            }
        }
    });
    ui.add_space(GAP);

    let Some(exe) = &game.exe else {
        return None;
    };
    tweaks_card(ui, app, game);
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

/// Per-game Windows settings. Windows applies them itself each time the
/// game starts; heatlog does nothing at launch and never touches the
/// game's own files or settings.
fn tweaks_card(ui: &mut Ui, app: &mut App, game: &Game) {
    let p = pal(ui);
    if app
        .library
        .tweaks
        .as_ref()
        .is_none_or(|t| t.game != game.name)
    {
        app.library.tweaks = Some(Tweaks::read(game));
    }
    let two_gpus = app.info.as_ref().is_some_and(|i| i.gpu2.is_some());
    let mut error = None;
    let Some(state) = app.library.tweaks.as_mut() else {
        return;
    };
    kit::card(ui, |ui| {
        kit::eyebrow(ui, "Tweaks");
        let Some(exe) = state.exe.clone() else {
            ui.label(kit::muted(
                ui,
                "heatlog can't find this game's program in its folder, so it can't change \
                 Windows' settings for it.",
            ));
            return;
        };
        let row = |ui: &mut Ui, on: &mut bool, title: &str, badge: &str, text: &str| {
            let mut changed = false;
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                changed = kit::toggle(ui, on, true).changed();
                ui.label(
                    RichText::new(title)
                        .font(font::semibold(15.0))
                        .color(p.text),
                );
                kit::pill(ui, p.muted, badge, true);
            });
            ui.label(kit::muted(ui, text));
            changed
        };
        // One GPU: Windows has nothing to choose between, so no switch.
        if two_gpus
            && row(
                ui,
                &mut state.fast_gpu,
                "Run on the high-performance GPU",
                "Big if it was on the integrated one",
                "Windows' graphics preference for this game, the same as Settings > Display > \
                 Graphics. On a laptop with two GPUs a game can end up on the slower, \
                 integrated one.",
            )
        {
            if let Err(e) = tweaks::set_fast_gpu(&exe, state.fast_gpu) {
                state.fast_gpu = !state.fast_gpu;
                error = Some(format!("{e:#}"));
            }
        }
        if row(
            ui,
            &mut state.fso_off,
            "Fullscreen optimisations off",
            "Varies by game",
            "The same switch as the program's Properties > Compatibility tab. Some games run \
             smoother without it, others don't: record before and after, and compare.",
        ) {
            if let Err(e) = tweaks::set_fso_off(&exe, state.fso_off) {
                state.fso_off = !state.fso_off;
                error = Some(format!("{e:#}"));
            }
        }
        ui.add_space(6.0);
        ui.label(kit::muted(
            ui,
            "Turning one off puts back exactly what was there before. Windows applies them \
             when the game starts; restart the game if it is running.",
        ));
    });
    ui.add_space(GAP);
    if error.is_some() {
        app.error = error;
    }
}
