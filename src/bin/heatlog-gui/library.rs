//! The Library: the games on this PC, found from the launchers' records,
//! and a page per game with its recordings and patterns.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, RichText, Sense, Ui};
use egui_phosphor::regular as icons;

use chrono::{DateTime, Local};
use heatlog::library::{self, saved, Game, Launcher};
use heatlog::tweaks::{self, Change};

use crate::exe_icon;
use crate::kit;
use crate::recordings::{self, Row};
use crate::theme::{self, font, pal, GAP};
use crate::{App, Nav};

/// The games, and each one's icon if its program had one.
/// The games to list, the hidden ones, and the icons of both in that order.
type Found = (Vec<Game>, Vec<Game>, Vec<Option<exe_icon::Pixels>>);

#[derive(Default)]
pub struct Library {
    pub games: Vec<Game>,
    /// Each game's icon, by name, read from its program on disk.
    pub icons: std::collections::HashMap<String, egui::TextureHandle>,
    rx: Option<Receiver<Found>>,
    pub loaded: bool,
    /// Detected games the user hid, listed under "Hidden games".
    pub hidden: Vec<Game>,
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
    pub filter: Filter,
    search: String,
    /// "Hidden games" folded open.
    hidden_open: bool,
}

struct Tweaks {
    game: String,
    /// The game's program on disk; None when it can't be found.
    exe: Option<PathBuf>,
    fast_gpu: bool,
    fso_off: bool,
    /// What heatlog changed for this program, for "Did it help?".
    changes: Vec<Change>,
}

impl Tweaks {
    fn read(game: &Game) -> Self {
        let exe = library::exe_path(game);
        Self {
            game: game.name.clone(),
            fast_gpu: exe.as_deref().is_some_and(tweaks::on_fast_gpu),
            fso_off: exe.as_deref().is_some_and(tweaks::fso_off),
            changes: changes_for(exe.as_deref()),
            exe,
        }
    }
}

impl Library {
    /// Reads the launchers' records off the UI thread: it starts `reg`
    /// a few times, which takes a moment.
    pub fn load(&mut self, ctx: &egui::Context) {
        self.scan(ctx, None);
    }

    /// Learns a game's program from one seen running, saves it, and reads
    /// the library again. It reads the launchers itself rather than using
    /// the list in memory, which is empty until the Library is opened.
    pub fn learn(&mut self, running: &str, ctx: &egui::Context) {
        self.scan(ctx, Some(running.to_string()));
    }

    fn scan(&mut self, ctx: &egui::Context, running: Option<String>) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let detected = library::detect();
            let mut saved = saved::load();
            if let Some(running) = running {
                if saved.learn(&saved.apply(detected.clone()), &running) {
                    let _ = saved::save(&saved);
                }
            }
            let hidden = saved.hidden_of(&detected);
            let games = saved.apply(detected);
            let icons = games
                .iter()
                .chain(&hidden)
                .map(|g| library::exe_path(g).and_then(|exe| exe_icon::of_exe(&exe)))
                .collect();
            let _ = tx.send((games, hidden, icons));
            ctx.request_repaint();
        });
        self.rx = Some(rx);
        self.loaded = false;
    }

    /// Starts reading the launchers' records unless that is done or under way.
    pub fn load_once(&mut self, ctx: &egui::Context) {
        if !self.loaded && self.rx.is_none() {
            self.load(ctx);
        }
    }

    pub fn drain(&mut self, ctx: &egui::Context) {
        if let Some((games, hidden, icons)) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.icons = games
                .iter()
                .chain(&hidden)
                .zip(icons)
                .filter_map(|(g, icon)| Some((g.name.clone(), texture(ctx, &g.name, icon?))))
                .collect();
            self.games = games;
            self.hidden = hidden;
            self.loaded = true;
            self.rx = None;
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

/// A program's icon at `size`, or the game's monogram in the same space.
pub fn icon(ui: &mut Ui, texture: Option<&egui::TextureHandle>, name: &str, size: f32) {
    match texture {
        Some(t) => {
            ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(size, size)));
        }
        None => {
            kit::monogram(ui, name, size);
        }
    }
}

fn in_games(app: &App, exe: &str) -> bool {
    app.settings_base
        .games
        .iter()
        .any(|g| g.eq_ignore_ascii_case(exe))
}

/// Which games the Library list shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Yours,
    NeedsPlay,
    Hidden,
}

/// What the recordings say about one game.
#[derive(Default)]
struct Stats<'a> {
    rows: Vec<&'a Row>,
    last: Option<&'a Row>,
    peak_gpu: Option<(f64, DateTime<Local>)>,
    /// Average FPS over the recordings that had it, and how many did.
    fps: Option<(f64, usize)>,
}

fn stats<'a>(app: &'a App, exe: Option<&str>) -> Stats<'a> {
    let Some(exe) = exe else {
        return Stats::default();
    };
    let rows: Vec<&Row> = (app.recordings.rows.iter())
        .filter(|r| {
            r.game
                .as_deref()
                .is_some_and(|g| g.eq_ignore_ascii_case(exe))
        })
        .collect();
    let last = rows.iter().copied().max_by_key(|r| r.started);
    let peak_gpu = (rows.iter())
        .filter_map(|r| Some((r.extra.as_ref()?.gpu_peak_c?, r.started)))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let fps: Vec<f64> = rows
        .iter()
        .filter_map(|r| r.extra.as_ref()?.avg_fps)
        .collect();
    let fps = (!fps.is_empty()).then(|| (fps.iter().sum::<f64>() / fps.len() as f64, fps.len()));
    Stats {
        rows,
        last,
        peak_gpu,
        fps,
    }
}

/// "today, 01:43", "yesterday", "3 days ago", "last week", or a date.
fn ago(at: &DateTime<Local>) -> String {
    let days = (Local::now().date_naive() - at.date_naive()).num_days();
    match days {
        0 => format!("today, {}", at.format("%H:%M")),
        1 => "yesterday".into(),
        2..=6 => format!("{days} days ago"),
        7..=13 => "last week".into(),
        _ => at.format("%b %-d").to_string(),
    }
}

/// "Steam, Epic and Ubisoft Connect".
fn and_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

pub fn library(ui: &mut Ui, app: &mut App) -> Option<Nav> {
    app.library.load_once(ui.ctx());
    if let Some(name) = app.library.open.clone() {
        if let Some(game) = app.library.games.iter().find(|g| g.name == name).cloned() {
            return game_page(ui, app, &game);
        }
        app.library.open = None;
    }
    let p = pal(ui);
    let count = app.library.games.len();
    let mut launchers: Vec<&str> = (app.library.games.iter())
        .filter(|g| g.launcher != Launcher::Added)
        .map(|g| g.launcher.name())
        .collect();
    launchers.sort();
    launchers.dedup();
    let subtitle = match app.library.loaded {
        false => "Looking for games...".to_string(),
        true => format!(
            "{count} game{} found{} · read from your launchers, nothing changed",
            if count == 1 { "" } else { "s" },
            match launchers.is_empty() {
                true => String::new(),
                false => format!(" in {}", and_list(&launchers)),
            }
        ),
    };
    kit::page_header(ui, "Library", &subtitle, 300.0, |ui| {
        if kit::primary_button(ui, "Add a game", egui::Vec2::ZERO).clicked() {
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
        add_game_card(ui, app);
    }

    if app.library.loaded && count == 0 && app.library.hidden.is_empty() {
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

    // Filters and search.
    let search = app.library.search.trim().to_lowercase();
    let matches = |g: &Game| search.is_empty() || g.name.to_lowercase().contains(&search);
    let yours: Vec<Game> = (app.library.games.iter())
        .filter(|g| g.exe.as_deref().is_some_and(|e| in_games(app, e)))
        .filter(|g| matches(g))
        .cloned()
        .collect();
    let others: Vec<Game> = (app.library.games.iter())
        .filter(|g| !g.exe.as_deref().is_some_and(|e| in_games(app, e)))
        .filter(|g| matches(g))
        .cloned()
        .collect();
    let needs = others.iter().filter(|g| g.exe.is_none()).count();
    let hidden: Vec<Game> = (app.library.hidden.iter())
        .filter(|g| matches(g))
        .cloned()
        .collect();
    let filter = app.library.filter;
    let search_field = |ui: &mut Ui, search: &mut String| {
        let width = ui.available_width().clamp(160.0, 300.0);
        let hint = format!("{}  Search games", icons::MAGNIFYING_GLASS);
        kit::text_field(ui, search, &hint, width);
    };
    // The search box sits beside the chips when there is room, else below.
    let mut search_below = false;
    ui.horizontal_wrapped(|ui| {
        let chips = [
            (Filter::All, None, None, "All", yours.len() + others.len()),
            (Filter::Yours, None, None, "Your games", yours.len()),
            (
                Filter::NeedsPlay,
                None,
                Some(p.amber),
                "Needs one play",
                needs,
            ),
            (
                Filter::Hidden,
                Some(icons::EYE_SLASH),
                None,
                "Hidden",
                hidden.len(),
            ),
        ];
        for (value, icon, dot, label, n) in chips {
            if kit::filter_chip(ui, icon, dot, label, n, filter == value).clicked() {
                app.library.filter = value;
            }
        }
        search_below = kit::room_left(ui) < 180.0;
        if !search_below {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                search_field(ui, &mut app.library.search);
            });
        }
    });
    if search_below {
        ui.add_space(10.0);
        search_field(ui, &mut app.library.search);
    }
    ui.add_space(GAP + 8.0);

    let mut act = Act::None;
    if matches!(filter, Filter::All | Filter::Yours) && !yours.is_empty() {
        section_title(
            ui,
            "Your games",
            "recorded automatically, with alt-tab detection",
        );
        kit::flow(ui, yours.len(), 440.0, 246.0, |ui, i, rect| {
            your_game_card(ui, app, &yours[i], rect, &mut act);
        });
        ui.add_space(GAP + 12.0);
    }
    let shown: Vec<&Game> = match filter {
        Filter::All => others.iter().collect(),
        Filter::NeedsPlay => others.iter().filter(|g| g.exe.is_none()).collect(),
        _ => Vec::new(),
    };
    if !shown.is_empty() {
        let (title, note) = match filter {
            Filter::NeedsPlay => (
                "Needs one play",
                "heatlog learns which program is the game the first time it runs",
            ),
            _ => (
                "Also on this PC",
                "click a game for its page and per-game tweaks",
            ),
        };
        section_title(ui, title, note);
        kit::flow(ui, shown.len(), 300.0, 172.0, |ui, i, rect| {
            other_game_card(ui, app, shown[i], rect, &mut act);
        });
        ui.add_space(GAP + 12.0);
    }
    if matches!(filter, Filter::All | Filter::Hidden) && !hidden.is_empty() {
        hidden_games(ui, app, &hidden, filter == Filter::Hidden, &mut act);
    }
    let nothing = match filter {
        Filter::All => yours.is_empty() && shown.is_empty() && hidden.is_empty(),
        Filter::Yours => yours.is_empty(),
        Filter::NeedsPlay => shown.is_empty(),
        Filter::Hidden => hidden.is_empty(),
    };
    if nothing && app.library.loaded {
        kit::card(ui, |ui| {
            ui.label(kit::muted(ui, "No games here."));
        });
    }

    match act {
        Act::None => {}
        Act::Open(name) => app.library.open = Some(name),
        Act::Toggle(exe, on) => app.set_game(exe, on),
        Act::Hide(game) => hide(ui, app, game),
        Act::Unhide(game) => {
            app.library.hidden.retain(|g| g.name != game.name);
            let ctx = ui.ctx().clone();
            app.error = app.library.change(&ctx, |s| s.unhide(&game.dir));
            app.library.games.push(game);
            app.library.games.sort_by_key(|g| g.name.to_lowercase());
        }
    }
    None
}

/// What a click on the Library list asks for, done after drawing.
enum Act {
    None,
    Open(String),
    Toggle(String, bool),
    Hide(Game),
    Unhide(Game),
}

fn hide(ui: &Ui, app: &mut App, game: Game) {
    let ctx = ui.ctx().clone();
    app.error = app.library.change(&ctx, |s| match game.launcher {
        Launcher::Added => s.added.retain(|a| a.name != game.name),
        _ if s.hidden.contains(&game.dir) => {}
        _ => s.hidden.push(game.dir.clone()),
    });
    // The rescan takes a few seconds: move it across now.
    app.library.games.retain(|g| g.name != game.name);
    if game.launcher != Launcher::Added {
        app.library.hidden.push(game);
        app.library.hidden.sort_by_key(|g| g.name.to_lowercase());
    }
}

fn section_title(ui: &mut Ui, title: &str, note: &str) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(font::semibold(19.0))
                .color(p.text),
        );
        ui.label(kit::muted(ui, note));
    });
    ui.add_space(10.0);
}

fn add_game_card(ui: &mut Ui, app: &mut App) {
    kit::card(ui, |ui| {
        ui.label(RichText::new("Add a game").font(font::semibold(16.0)));
        ui.label(kit::muted(
            ui,
            "For a game no launcher lists. Its program name is in Task Manager \
             (Details tab, Name column) while it runs.",
        ));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            kit::text_field(ui, &mut app.library.new_name, "GTA IV", 220.0);
            kit::text_field(ui, &mut app.library.new_exe, "GTAIV.exe", 220.0);
            let name = app.library.new_name.trim().to_string();
            let exe = app.library.new_exe.trim().to_string();
            let ok = !name.is_empty() && exe.to_ascii_lowercase().ends_with(".exe");
            if ui
                .add_enabled_ui(ok, |ui| kit::outline_button(ui, "Add"))
                .inner
                .clicked()
            {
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

/// A card that opens the game when clicked anywhere but its own buttons:
/// paints the card (lighter while hovered) and returns its inner area.
fn game_card_frame(ui: &mut Ui, rect: egui::Rect, game: &Game, act: &mut Act) -> egui::Rect {
    let p = pal(ui);
    let response = ui.interact(rect, ui.id().with(("card", &game.name)), Sense::click());
    let fill = match (
        ui.rect_contains_pointer(rect),
        response.is_pointer_button_down_on(),
    ) {
        (_, true) => p.raised,
        (true, _) => p.raised.gamma_multiply(0.7),
        _ => p.card,
    };
    ui.painter().rect(
        rect,
        theme::CARD_ROUNDING,
        fill,
        egui::Stroke::new(1.0_f32, p.border),
    );
    if response.clicked() {
        *act = Act::Open(game.name.clone());
    }
    rect.shrink(theme::PAD)
}

fn hide_button(ui: &mut Ui, game: &Game, act: &mut Act) {
    let (text, why) = match game.launcher {
        Launcher::Added => ("Remove", "Take this game out of the Library"),
        _ => ("Hide", "Not a game? Hide it from the Library"),
    };
    if kit::outline_button(ui, format!("{}  {text}", icons::EYE_SLASH))
        .on_hover_text(why)
        .clicked()
    {
        *act = Act::Hide(game.clone());
    }
}

fn card_child(ui: &mut Ui, inner: egui::Rect) -> Ui {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(inner.expand(4.0).intersect(ui.clip_rect()));
    child
}

fn your_game_card(ui: &mut Ui, app: &App, game: &Game, rect: egui::Rect, act: &mut Act) {
    let p = pal(ui);
    let inner = game_card_frame(ui, rect, game, act);
    let ui = &mut card_child(ui, inner);
    let exe = game.exe.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        icon(ui, app.library.icons.get(&game.name), &game.name, 56.0);
        ui.add_space(8.0);
        // Room kept for the caret, so a long program name is cut short
        // rather than pushing the card wider than its cell.
        let width = ui.available_width() - 28.0;
        ui.vertical(|ui| {
            ui.set_max_width(width);
            ui.add_space(4.0);
            kit::clipped(
                ui,
                RichText::new(&game.name)
                    .font(font::semibold(19.0))
                    .color(p.text),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(kit::muted(ui, format!("{} ·", game.launcher.name())));
                kit::clipped(
                    ui,
                    RichText::new(&exe).font(font::mono(13.0)).color(p.muted),
                );
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(icons::CARET_RIGHT).size(18.0).color(p.muted));
        });
    });
    kit::row_rule(ui);
    let s = stats(app, Some(&exe));
    let (dot, verdict) = recordings::verdict_label(s.last.and_then(|r| r.extra.as_ref()), false, p);
    let cells = [
        ("Recordings", s.rows.len().to_string(), None),
        (
            "Last played",
            s.last.map_or("Never".into(), |r| ago(&r.started)),
            None,
        ),
        (
            "Peak GPU",
            s.peak_gpu.map_or("–".into(), |(c, _)| format!("{c:.0} °C")),
            None,
        ),
        (
            "Last verdict",
            if s.last.is_some() {
                verdict
            } else {
                "–".into()
            },
            s.last.map(|_| dot),
        ),
    ];
    ui.columns(4, |cols| {
        for (col, (label, value, dot)) in cols.iter_mut().zip(cells) {
            col.label(kit::muted(col, label));
            col.horizontal(|ui| {
                if let Some(dot) = dot {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, dot);
                }
                kit::clipped(
                    ui,
                    RichText::new(value)
                        .font(font::semibold(16.0))
                        .color(p.text),
                );
            });
        }
    });
    kit::row_rule(ui);
    ui.horizontal(|ui| {
        // As tall as the buttons, so the switch and they share a centre.
        ui.set_min_height(36.0);
        let mut on = true;
        if kit::toggle(ui, &mut on, true)
            .on_hover_text("Auto-record it, and name its recordings after it")
            .changed()
        {
            *act = Act::Toggle(exe.clone(), on);
        }
        ui.label(RichText::new("Auto-record").color(p.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            hide_button(ui, game, act);
            if kit::outline_button(ui, format!("{}  Remove", icons::MINUS_CIRCLE))
                .on_hover_text("Take it out of Your games. It stays in the Library.")
                .clicked()
            {
                *act = Act::Toggle(exe.clone(), false);
            }
        });
    });
}

fn other_game_card(ui: &mut Ui, app: &App, game: &Game, rect: egui::Rect, act: &mut Act) {
    let p = pal(ui);
    let inner = game_card_frame(ui, rect, game, act);
    let ui = &mut card_child(ui, inner);
    ui.horizontal(|ui| {
        icon(ui, app.library.icons.get(&game.name), &game.name, 44.0);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            kit::clipped(
                ui,
                RichText::new(&game.name)
                    .font(font::semibold(16.0))
                    .color(p.text),
            );
            ui.label(kit::muted(ui, game.launcher.name()));
        });
    });
    ui.add_space(10.0);
    match &game.exe {
        Some(exe) => {
            kit::clipped(ui, RichText::new(exe).font(font::mono(13.0)).color(p.muted));
        }
        None => {
            ui.label(
                RichText::new(format!("{}  Play it once to finish setup", icons::INFO))
                    .color(p.amber),
            )
            .on_hover_text(
                "heatlog doesn't know which program is the game yet. Play it once, or open \
                 its page to choose the program.",
            );
        }
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if kit::outline_button(ui, "Add to Your games").clicked() {
            *act = match &game.exe {
                Some(exe) => Act::Toggle(exe.clone(), true),
                // The game's page is where its program can be chosen.
                None => Act::Open(game.name.clone()),
            };
        }
        hide_button(ui, game, act);
    });
}

/// "Hidden games  N": a card that folds open, each game with Unhide.
fn hidden_games(ui: &mut Ui, app: &mut App, hidden: &[Game], open: bool, act: &mut Act) {
    let p = pal(ui);
    let unfolded = open || app.library.hidden_open;
    let mut flip = false;
    kit::card(ui, |ui| {
        let header = ui.horizontal(|ui| {
            ui.label(RichText::new(icons::EYE_SLASH).size(18.0).color(p.muted));
            ui.label(
                RichText::new("Hidden games")
                    .font(font::semibold(16.0))
                    .color(p.text),
            );
            ui.label(kit::muted(ui, hidden.len().to_string()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let caret = if unfolded {
                    icons::CARET_UP
                } else {
                    icons::CARET_DOWN
                };
                ui.label(RichText::new(caret).size(16.0).color(p.muted));
            });
        });
        let header = ui.interact(
            header.response.rect,
            ui.id().with("hidden-header"),
            Sense::click(),
        );
        flip = header.clicked() && !open;
        if !unfolded {
            return;
        }
        for game in hidden {
            kit::row_rule(ui);
            ui.horizontal(|ui| {
                ui.set_min_height(40.0);
                icon(ui, app.library.icons.get(&game.name), &game.name, 32.0);
                ui.add_space(4.0);
                ui.label(RichText::new(&game.name).color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kit::outline_button(ui, "Unhide")
                        .on_hover_text("Show it in the Library again")
                        .clicked()
                    {
                        *act = Act::Unhide(game.clone());
                    }
                });
            });
        }
    });
    if flip {
        app.library.hidden_open = !app.library.hidden_open;
    }
    ui.add_space(GAP);
}

fn game_page(ui: &mut Ui, app: &mut App, game: &Game) -> Option<Nav> {
    let p = pal(ui);
    if kit::link(ui, &format!("{} Library", icons::CARET_LEFT)).clicked() {
        app.library.open = None;
        return None;
    }
    ui.add_space(12.0);
    if app
        .library
        .tweaks
        .as_ref()
        .is_none_or(|t| t.game != game.name)
    {
        app.library.tweaks = Some(Tweaks::read(game));
    }
    let listed = game.exe.as_deref().is_some_and(|e| in_games(app, e));
    let mut act = Act::None;

    // Header: icon, name, where it comes from, and its two buttons, which
    // go below when the name would have too little room beside them.
    let buttons = |ui: &mut Ui, act: &mut Act| {
        hide_button(ui, game, act);
        if !game.dir.as_os_str().is_empty()
            && kit::outline_button(ui, format!("{}  Open folder", icons::FOLDER))
                .on_hover_text(crate::names::shown_path(&game.dir))
                .clicked()
        {
            heatlog::shell::open(&game.dir);
        }
    };
    let buttons_below = ui.available_width() - 108.0 < 300.0 + 280.0;
    ui.horizontal(|ui| {
        icon(ui, app.library.icons.get(&game.name), &game.name, 96.0);
        ui.add_space(12.0);
        let text_w = match buttons_below {
            true => ui.available_width(),
            false => ui.available_width() - 300.0,
        };
        ui.allocate_ui_with_layout(
            egui::vec2(text_w, 96.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.add_space(6.0);
                kit::clipped(
                    ui,
                    RichText::new(&game.name)
                        .font(font::heading(34.0))
                        .color(p.text),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let chip = ui.painter().layout_no_wrap(
                        game.launcher.name().to_string(),
                        font::medium(14.0),
                        p.text,
                    );
                    let (r, _) = ui.allocate_exact_size(
                        egui::vec2(chip.size().x + 28.0, 30.0),
                        Sense::hover(),
                    );
                    ui.painter()
                        .rect_stroke(r, 15.0, egui::Stroke::new(1.0_f32, p.border));
                    ui.painter().galley(
                        egui::pos2(r.left() + 14.0, r.center().y - chip.size().y / 2.0),
                        chip,
                        p.text,
                    );
                    ui.add_space(6.0);
                    match &game.exe {
                        Some(exe) => {
                            ui.label(RichText::new(exe).font(font::mono(14.0)).color(p.text));
                        }
                        None => {
                            ui.label(RichText::new("Program not known yet").color(p.amber));
                        }
                    }
                    if listed {
                        ui.label(kit::muted(ui, "·"));
                        let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 20.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, p.green);
                        ui.label(RichText::new("In Your games").color(p.green));
                    }
                });
            },
        );
        if !buttons_below {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                buttons(ui, &mut act);
            });
        }
    });
    if buttons_below {
        ui.add_space(12.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 40.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| buttons(ui, &mut act),
        );
    }
    ui.add_space(GAP + 8.0);

    let s = stats(app, game.exe.as_deref());
    let (dot, verdict) = recordings::verdict_label(s.last.and_then(|r| r.extra.as_ref()), false, p);
    kit::stat_strip(
        ui,
        &[
            kit::Stat {
                label: "Recordings",
                value: s.rows.len().to_string(),
                sub: s.last.map_or("none yet".into(), |r| {
                    format!("last one {}", ago(&r.started))
                }),
                dot: None,
            },
            kit::Stat {
                label: "Average FPS",
                value: s.fps.map_or("–".into(), |(f, _)| format!("{f:.0}")),
                sub: match s.fps {
                    Some((_, n)) => format!("{n} of {} recordings had FPS", s.rows.len()),
                    None => "no recording had FPS".into(),
                },
                dot: None,
            },
            kit::Stat {
                label: "Peak GPU",
                value: s.peak_gpu.map_or("–".into(), |(c, _)| format!("{c:.0} °C")),
                sub: s.peak_gpu.map_or(String::new(), |(_, at)| {
                    at.format("%b %-d, %H:%M").to_string()
                }),
                dot: None,
            },
            kit::Stat {
                label: "Last verdict",
                value: if s.last.is_some() {
                    verdict
                } else {
                    "–".into()
                },
                sub: s.last.map_or(String::new(), |r| ago(&r.started)),
                dot: s.last.map(|_| dot),
            },
        ],
    );
    let rows: Vec<Row> = s.rows.iter().map(|r| (*r).clone()).collect();
    if let Some(line) = game
        .exe
        .as_deref()
        .and_then(|exe| app.recordings.pattern(exe))
    {
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(icons::REPEAT).color(p.muted));
            ui.label(RichText::new(line).font(font::medium(15.0)).color(p.text));
        });
    }
    ui.add_space(GAP + 12.0);

    let first_change = (app.library.tweaks.iter())
        .flat_map(|t| &t.changes)
        .filter_map(|c| c.at)
        .min();
    let mut nav = None;
    kit::split(
        ui,
        900.0,
        0.6,
        false,
        |ui| nav = recordings_table(ui, first_change, &rows),
        |ui| {
            auto_record_card(ui, app, game);
            if game.exe.is_some() {
                tweaks_card(ui, app, &rows);
            }
        },
    );
    if let Act::Hide(game) = act {
        app.library.open = None;
        hide(ui, app, game);
    }
    nav
}

/// The game's recordings as a table; a click anywhere on a row opens it.
/// Rows started after `first_change` (heatlog's first per-game change
/// still in place) say "After tweak".
fn recordings_table(
    ui: &mut Ui,
    first_change: Option<DateTime<Local>>,
    rows: &[Row],
) -> Option<Nav> {
    let p = pal(ui);
    let mut nav = None;
    section_title(ui, "Recordings", "click one to open it");
    let mut rows: Vec<&Row> = rows.iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.started));
    kit::card(ui, |ui| {
        if rows.is_empty() {
            ui.label(kit::muted(
                ui,
                "None yet. Play the game with auto-record on.",
            ));
            return;
        }
        let width = ui.available_width();
        let cols = [0.0, 0.30, 0.42, 0.54, 0.67];
        let x = |rect: egui::Rect, i: usize| rect.left() + width * cols[i];
        let (head, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::hover());
        for (i, label) in ["When", "Length", "Avg FPS", "Peak GPU", "Verdict"]
            .iter()
            .enumerate()
        {
            ui.painter().text(
                egui::pos2(x(head, i), head.center().y),
                egui::Align2::LEFT_CENTER,
                *label,
                font::body(14.0),
                p.muted,
            );
        }
        for row in rows {
            kit::row_rule(ui);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 48.0), Sense::hover());
            let surface = rect.expand2(egui::vec2(theme::PAD - 6.0, 6.0));
            if kit::click_surface(ui, surface, ("rec", &row.path), 8.0).clicked() {
                nav = Some(Nav::Open(row.path.clone()));
            }
            let painter = ui.painter();
            let mid = rect.center().y;
            let after = first_change.is_some_and(|c| row.started > c);
            let when_y = if after { mid - 10.0 } else { mid };
            let day = painter.text(
                egui::pos2(x(rect, 0), when_y),
                egui::Align2::LEFT_CENTER,
                row.started.format("%a %b %-d").to_string(),
                font::semibold(15.0),
                p.text,
            );
            painter.text(
                egui::pos2(day.right() + 8.0, when_y),
                egui::Align2::LEFT_CENTER,
                row.started.format("%H:%M").to_string(),
                font::mono(14.0),
                p.muted,
            );
            if after {
                painter.text(
                    egui::pos2(x(rect, 0), mid + 12.0),
                    egui::Align2::LEFT_CENTER,
                    "After tweak",
                    font::body(13.0),
                    p.muted,
                );
            }
            let extra = row.extra.as_ref();
            painter.text(
                egui::pos2(x(rect, 1), mid),
                egui::Align2::LEFT_CENTER,
                heatlog::report::fmt_time(row.duration_secs),
                font::mono(15.0),
                p.text,
            );
            let (fps, fps_color) = match extra.and_then(|e| e.avg_fps) {
                Some(f) => (format!("{f:.0}"), p.text),
                None => ("No FPS".into(), p.muted),
            };
            painter.text(
                egui::pos2(x(rect, 2), mid),
                egui::Align2::LEFT_CENTER,
                fps,
                font::mono(15.0),
                fps_color,
            );
            painter.text(
                egui::pos2(x(rect, 3), mid),
                egui::Align2::LEFT_CENTER,
                extra
                    .and_then(|e| e.gpu_peak_c)
                    .map_or("–".into(), |c| format!("{c:.0} °C")),
                font::mono(15.0),
                p.text,
            );
            let (dot, label) = recordings::verdict_label(extra, false, p);
            painter.circle_filled(egui::pos2(x(rect, 4) + 4.0, mid), 4.0, dot);
            painter.text(
                egui::pos2(x(rect, 4) + 16.0, mid),
                egui::Align2::LEFT_CENTER,
                label,
                font::body(15.0),
                p.text,
            );
            painter.text(
                egui::pos2(rect.right() - 4.0, mid),
                egui::Align2::RIGHT_CENTER,
                icons::CARET_RIGHT,
                egui::FontId::proportional(16.0),
                p.muted,
            );
        }
    });
    nav
}

fn auto_record_card(ui: &mut Ui, app: &mut App, game: &Game) {
    let p = pal(ui);
    kit::card(ui, |ui| match &game.exe {
        Some(exe) => {
            ui.horizontal_top(|ui| {
                let mut on = in_games(app, exe);
                if kit::toggle(ui, &mut on, true).changed() {
                    app.set_game(exe.clone(), on);
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Auto-record")
                            .font(font::semibold(16.0))
                            .color(p.text),
                    );
                    ui.add(
                        egui::Label::new(kit::muted(
                            ui,
                            format!(
                                "Records when {exe} starts and names the recording after the game."
                            ),
                        ))
                        .wrap(),
                    );
                });
            });
        }
        None => {
            ui.label(
                RichText::new("Auto-record")
                    .font(font::semibold(16.0))
                    .color(p.text),
            );
            ui.add(
                egui::Label::new(kit::muted(
                    ui,
                    "heatlog doesn't know which program this game runs as yet. Record it once \
                     and it will find it in the game's folder, or choose it here.",
                ))
                .wrap(),
            );
            ui.add_space(6.0);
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
    });
    ui.add_space(GAP);
}

/// Per-game Windows settings. Windows applies them itself each time the
/// game starts; heatlog does nothing at launch and never touches the
/// game's own files or settings.
fn tweaks_card(ui: &mut Ui, app: &mut App, rows: &[Row]) {
    let p = pal(ui);
    let two_gpus = app.info.as_ref().is_some_and(|i| i.gpu2.is_some());
    let mut error = None;
    let Some(state) = app.library.tweaks.as_mut() else {
        return;
    };
    let mut changed = false;
    kit::card(ui, |ui| {
        kit::eyebrow(ui, "Tweaks");
        let Some(exe) = state.exe.clone() else {
            kit::row_rule(ui);
            ui.label(kit::muted(
                ui,
                "heatlog can't find this game's program in its folder, so it can't change \
                 Windows' settings for it.",
            ));
            return;
        };
        let row = |ui: &mut Ui, on: &mut bool, title: &str, text: &str, note: &str| {
            let mut flipped = false;
            kit::row_rule(ui);
            ui.horizontal_top(|ui| {
                flipped = kit::toggle(ui, on, true).changed();
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(font::semibold(16.0))
                            .color(p.text),
                    );
                    ui.add(egui::Label::new(kit::muted(ui, text)).wrap());
                });
            });
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, p.amber);
                ui.add(egui::Label::new(RichText::new(note).color(p.amber)).wrap());
            });
            flipped
        };
        // One GPU: Windows has nothing to choose between, so no switch.
        if two_gpus
            && row(
                ui,
                &mut state.fast_gpu,
                "Run on the high-performance GPU",
                "Windows' graphics preference for this game, the same as Settings > Display > \
                 Graphics.",
                "Big if it was on the integrated GPU · applies next time the game starts",
            )
        {
            changed = true;
            if let Err(e) = tweaks::set_fast_gpu(&exe, state.fast_gpu) {
                state.fast_gpu = !state.fast_gpu;
                error = Some(format!("{e:#}"));
            }
        }
        if row(
            ui,
            &mut state.fso_off,
            "Fullscreen optimisations off",
            "Same switch as Properties > Compatibility. Helps some games, not others.",
            "Results vary by game · applies next time the game starts",
        ) {
            changed = true;
            if let Err(e) = tweaks::set_fso_off(&exe, state.fso_off) {
                state.fso_off = !state.fso_off;
                error = Some(format!("{e:#}"));
            }
        }
        if let Some(at) = state.changes.iter().filter_map(|c| c.at).max() {
            ui.add_space(GAP);
            did_it_help(ui, at, rows);
        }
        ui.add_space(12.0);
        ui.label(kit::muted(
            ui,
            "Turning one off puts back exactly what was there before.",
        ));
    });
    if changed {
        if let Some(state) = app.library.tweaks.as_mut() {
            state.changes = changes_for(state.exe.as_deref());
        }
    }
    ui.add_space(GAP);
    if error.is_some() {
        app.error = error;
    }
}

/// Before and after a per-game tweak: the recordings either side of it.
fn did_it_help(ui: &mut Ui, at: DateTime<Local>, rows: &[Row]) {
    let p = pal(ui);
    let before = (rows.iter())
        .filter(|r| r.started < at)
        .max_by_key(|r| r.started);
    let after = (rows.iter())
        .filter(|r| r.started > at)
        .min_by_key(|r| r.started);
    egui::Frame::none()
        .fill(p.raised.gamma_multiply(0.6))
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .rounding(theme::CARD_ROUNDING - 4.0)
        .inner_margin(18.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Did it help?")
                    .font(font::semibold(15.0))
                    .color(p.text),
            );
            ui.add_space(6.0);
            let fps = |r: Option<&Row>| r.and_then(|r| r.extra.as_ref()?.avg_fps);
            match (fps(before), fps(after)) {
                (Some(b), Some(a)) => {
                    ui.horizontal(|ui| {
                        let side = |ui: &mut Ui, label: &str, v: f64| {
                            ui.vertical(|ui| {
                                ui.label(kit::muted(ui, label));
                                ui.label(
                                    RichText::new(format!("{v:.0}"))
                                        .font(font::mono_bold(24.0))
                                        .color(p.text),
                                );
                            });
                        };
                        side(ui, "Before", b);
                        ui.label(RichText::new(icons::CARET_RIGHT).color(p.muted));
                        side(ui, "After", a);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let pct = (a / b - 1.0) * 100.0;
                            ui.label(
                                RichText::new(format!("{pct:+.0}%"))
                                    .font(font::mono_bold(18.0))
                                    .color(if pct >= 0.0 { p.green } else { p.accent }),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(kit::muted(
                            ui,
                            "Average FPS, one recording each side. Record a few more matches \
                             before trusting it.",
                        ))
                        .wrap(),
                    );
                }
                _ => {
                    let text = match (before, after) {
                        (_, None) => {
                            "Play the game once more with auto-record on, and heatlog compares \
                             it with the recording before the change."
                        }
                        (None, _) => "There's no recording from before the change to compare with.",
                        _ => "Turn on FPS recording (Settings > Recording) to compare frame rates.",
                    };
                    ui.add(egui::Label::new(kit::muted(ui, text)).wrap());
                }
            }
        });
}

/// The logged changes heatlog made for this program.
fn changes_for(exe: Option<&std::path::Path>) -> Vec<Change> {
    let Some(exe) = exe else {
        return Vec::new();
    };
    let name = exe.to_string_lossy();
    tweaks::changes()
        .into_iter()
        .filter(|c| {
            (c.key == tweaks::GPU_KEY || c.key == tweaks::LAYERS_KEY)
                && c.name.eq_ignore_ascii_case(&name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchers_read_as_a_list() {
        assert_eq!(and_list(&["Steam"]), "Steam");
        assert_eq!(and_list(&["Epic", "Steam", "Xbox"]), "Epic, Steam and Xbox");
    }
}
