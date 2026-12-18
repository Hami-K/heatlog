//! The Recordings list: every saved session in a table, searchable and
//! filterable, each row opening its report.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use chrono::{DateTime, Local};
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Stroke, Ui};
use egui_phosphor::regular as icons;

use heatlog::report::{self, fmt_time, patterns, slowdowns};
use heatlog::session;

use crate::kit;
use crate::theme::{self, font, pal, GAP};
use crate::{names, App, Nav};

#[derive(Clone)]
pub struct RowExtra {
    /// The verdict level: "good", "warn", "bad" or "na".
    pub class: &'static str,
    pub gpu_peak_c: Option<f64>,
    pub cpu_peak_c: Option<f64>,
    /// GPU temperature over the session when one was recorded, otherwise
    /// CPU usage.
    pub spark: Vec<f64>,
    /// Each slowdown as a (start, end) share of the session.
    pub slowdowns: Vec<(f32, f32)>,
    /// Whether the GPU says when it slows down. When it does not, a
    /// quiet verdict means "cannot tell", not "low load".
    pub gpu_throttle_known: bool,
    /// Average frames per second, for sessions recorded with PresentMon.
    pub avg_fps: Option<f64>,
    /// The session as a per-game pattern sees it, when it was of a game.
    pub visit: Option<patterns::Visit>,
    /// The game, worked out from what was in front: a manual recording's
    /// header does not name one.
    pub game: Option<String>,
}

#[derive(Clone)]
pub struct Row {
    pub path: PathBuf,
    pub started: DateTime<Local>,
    pub duration_secs: u64,
    pub game: Option<String>,
    /// What the row is called: the game, or "Desktop session".
    pub title: String,
    pub extra: Option<RowExtra>,
}

pub struct Recordings {
    pub rows: Vec<Row>,
    rx: Option<Receiver<(usize, RowExtra)>>,
    pub error: Option<String>,
    /// Space on disk, worked out once per load rather than every frame.
    pub bytes: u64,
}

impl Recordings {
    /// Lists via the cheap peek; verdicts, peaks and sparklines need full
    /// analysis, so they fill in from a background thread.
    pub fn load(ctx: &egui::Context) -> Self {
        let dir = heatlog::config::load_or_create().and_then(|cfg| cfg.sessions_dir());
        let bytes = dir.as_ref().map(|d| session::total_bytes(d)).unwrap_or(0);
        let mut files = match dir.and_then(|d| session::list_files(&d)) {
            Ok(files) => files,
            Err(e) => {
                return Self {
                    rows: Vec::new(),
                    rx: None,
                    error: Some(format!("{e:#}")),
                    bytes,
                }
            }
        };
        files.reverse(); // newest first
        let rows: Vec<Row> = files
            .into_iter()
            .filter_map(|path| {
                let peek = session::peek(&path).ok()?;
                Some(Row {
                    path,
                    started: peek.meta.started,
                    duration_secs: peek.duration_secs,
                    title: names::session_title(peek.meta.game.as_deref()),
                    game: peek.meta.game,
                    extra: None,
                })
            })
            .collect();

        let (tx, rx) = mpsc::channel();
        // cloned so the worker owns its own path list
        let paths: Vec<PathBuf> = rows.iter().map(|r| r.path.clone()).collect();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (i, path) in paths.iter().enumerate() {
                let extra = session::read(path)
                    .ok()
                    .and_then(|s| analyze(&s))
                    .unwrap_or(RowExtra {
                        class: "na",
                        gpu_peak_c: None,
                        cpu_peak_c: None,
                        spark: Vec::new(),
                        slowdowns: Vec::new(),
                        gpu_throttle_known: true,
                        avg_fps: None,
                        visit: None,
                        game: None,
                    });
                if tx.send((i, extra)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self {
            rows,
            rx: Some(rx),
            error: None,
            bytes,
        }
    }

    /// What keeps happening in `game`, once every row is analysed.
    pub fn pattern(&self, game: &str) -> Option<String> {
        let mut visits = Vec::new();
        for row in &self.rows {
            visits.extend(row.extra.as_ref()?.visit.clone());
        }
        patterns::pattern(&visits, game, &names::display_name(game))
    }

    pub fn drain(&mut self) {
        if let Some(rx) = &self.rx {
            while let Ok((i, extra)) = rx.try_recv() {
                if let Some(row) = self.rows.get_mut(i) {
                    if row.game.is_none() && extra.game.is_some() {
                        row.game = extra.game.clone();
                        row.title = names::session_title(row.game.as_deref());
                    }
                    row.extra = Some(extra);
                }
            }
        }
    }
}

fn analyze(s: &session::Session) -> Option<RowExtra> {
    let summary = report::analyze(s).ok()?;
    let series: Vec<f64> = if s
        .samples
        .iter()
        .any(|x| x.gpu.as_ref().is_some_and(|g| g.temp_c.is_some()))
    {
        s.samples
            .iter()
            .filter_map(|x| x.gpu.as_ref().and_then(|g| g.temp_c))
            .map(f64::from)
            .collect()
    } else {
        s.samples
            .iter()
            .map(|x| f64::from(x.cpu.usage_pct))
            .collect()
    };
    let step = (series.len() / 60).max(1);
    let duration = summary.duration_secs.max(1) as f32;
    let found = slowdowns::find(s, &summary);
    Some(RowExtra {
        class: report::verdict(&summary).0,
        gpu_peak_c: summary
            .gpu
            .as_ref()
            .and_then(|g| g.temp_c.as_ref())
            .map(|t| t.peak),
        cpu_peak_c: summary.cpu_temp.as_ref().map(|t| t.peak),
        spark: series.iter().step_by(step).copied().collect(),
        slowdowns: found
            .iter()
            .map(|d| (d.start_secs as f32 / duration, d.end_secs as f32 / duration))
            .collect(),
        gpu_throttle_known: summary.gpu.as_ref().is_none_or(|g| g.throttle.is_some()),
        avg_fps: summary.fps.as_ref().map(|f| f.avg_fps),
        visit: patterns::visit_of(&summary, &found),
        game: summary.game.clone(),
    })
}

/// The verdict's dot colour and words. `long` is for the Overview card,
/// where there is room to say why.
pub fn verdict_label(
    extra: Option<&RowExtra>,
    long: bool,
    p: &theme::Palette,
) -> (Color32, String) {
    let Some(extra) = extra else {
        return (p.muted, "Analysing...".to_string());
    };
    let count = extra.slowdowns.len();
    let slowed = match (count, long) {
        (0, _) => "Slowed down".to_string(),
        (n, false) => format!("Slowed down {n}×"),
        (1, true) => "Slowed down once".to_string(),
        (n, true) => format!("Slowed down {n} times"),
    };
    match (extra.class, count) {
        ("bad", _) => (p.accent, slowed),
        ("warn", 0) => (
            p.amber,
            match long {
                true => "Ran warm, but kept its speed".to_string(),
                false => "Ran warm".to_string(),
            },
        ),
        ("warn", _) => (p.amber, slowed),
        ("good", _) => (p.green, "No slowdowns".to_string()),
        _ if !extra.gpu_throttle_known => (
            p.muted,
            match long {
                true => "GPU doesn't report slowdowns".to_string(),
                false => "Can't tell".to_string(),
            },
        ),
        _ => (
            p.muted,
            match long {
                true => "Low load: not enough to check for slowdowns".to_string(),
                false => "Low load".to_string(),
            },
        ),
    }
}

/// The session in twelve blocks, coloured where something slowed down.
/// Grey all through when the session could not be checked at all.
pub fn slowdown_strip(ui: &mut Ui, extra: Option<&RowExtra>) {
    let p = pal(ui);
    const BLOCKS: usize = 12;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), Sense::hover());
    let gap = 3.0;
    let w = (rect.width() - gap * (BLOCKS - 1) as f32) / BLOCKS as f32;
    for i in 0..BLOCKS {
        let (from, to) = (i as f32 / BLOCKS as f32, (i + 1) as f32 / BLOCKS as f32);
        let color = match extra {
            None => p.track,
            Some(e) if e.slowdowns.iter().any(|(a, b)| *a < to && *b >= from) => p.accent,
            Some(e) if e.class == "na" => p.border,
            Some(_) => p.green.gamma_multiply(0.6),
        };
        let x = rect.left() + i as f32 * (w + gap);
        ui.painter().rect_filled(
            Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, rect.height())),
            2.0,
            color,
        );
    }
}

// ------------------------------------------------------------------ page

#[derive(Clone, PartialEq, Default)]
pub enum Filter {
    #[default]
    All,
    Game(String),
    SlowedDown,
    ThisWeek,
}

impl Filter {
    fn keeps(&self, row: &Row) -> bool {
        match self {
            Filter::All => true,
            Filter::Game(title) => &row.title == title,
            Filter::SlowedDown => row.extra.as_ref().is_some_and(|e| !e.slowdowns.is_empty()),
            Filter::ThisWeek => Local::now().signed_duration_since(row.started).num_days() < 7,
        }
    }
}

fn matches(row: &Row, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || row.title.to_lowercase().contains(&query)
        || row
            .game
            .as_deref()
            .is_some_and(|g| g.to_lowercase().contains(&query))
        || names::short_date(&row.started)
            .to_lowercase()
            .contains(&query)
}

/// Column widths after the session column, which takes what is left.
const COLUMNS: [(&str, f32); 6] = [
    ("Length", 70.0),
    ("CPU peak", 90.0),
    ("GPU peak", 90.0),
    ("FPS", 60.0),
    ("Verdict", 170.0),
    ("Activity", 130.0),
];
const VERDICT: usize = 4;
const ACTIVITY: usize = 5;
/// The columns given up, in turn, when the table is too narrow: the
/// activity line, then both peaks. Session, length, FPS, verdict and
/// delete always stay.
const DROP_ORDER: [&[usize]; 2] = [&[ACTIVITY], &[1, 2]];
const SESSION_MIN: f32 = 150.0;
const DELETE_W: f32 = 40.0;
const ROW_H: f32 = 68.0;

/// Which columns fit in `width`, beside a session column of at least
/// `SESSION_MIN` and the delete button.
fn shown_columns(width: f32) -> [bool; 6] {
    let used = |shown: &[bool; 6]| -> f32 {
        let columns: f32 = (COLUMNS.iter().zip(shown))
            .filter(|(_, on)| **on)
            .map(|((_, w), _)| w)
            .sum();
        SESSION_MIN + columns + DELETE_W
    };
    let mut shown = [true; 6];
    for drop in DROP_ORDER {
        if used(&shown) <= width {
            break;
        }
        for &i in drop {
            shown[i] = false;
        }
    }
    shown
}

/// The width the shown columns and the delete button take.
fn fixed_width(shown: &[bool; 6]) -> f32 {
    (COLUMNS.iter().zip(shown))
        .filter(|(_, on)| **on)
        .map(|((_, w), _)| w)
        .sum::<f32>()
        + DELETE_W
}

pub fn recordings(ui: &mut Ui, app: &mut App) {
    let p = pal(ui);
    let count = app.recordings.rows.len();
    let subtitle = format!(
        "{count} recording{} · {:.1} MB on disk · newest first",
        if count == 1 { "" } else { "s" },
        app.recordings.bytes as f64 / (1024.0 * 1024.0)
    );
    kit::page_header(ui, "Recordings", &subtitle, 420.0, |ui| {
        if app.confirm_delete_all {
            if kit::primary_button(ui, "Delete all", egui::vec2(0.0, 36.0)).clicked() {
                app.delete_all_recordings(ui.ctx());
            }
            if kit::outline_button(ui, "Cancel").clicked() {
                app.confirm_delete_all = false;
            }
            ui.label(RichText::new(format!("Delete all {count}?")).color(p.text));
        } else if let Some(picked) = &app.picking {
            if kit::outline_button(ui, "Cancel").clicked() {
                app.picking = None;
            } else {
                ui.label(
                    RichText::new(format!("Pick two to compare ({} of 2)", picked.len()))
                        .color(p.text),
                );
            }
        } else {
            if count >= 2
                && kit::outline_button(ui, "Compare")
                    .on_hover_text("Pick two recordings to see side by side")
                    .clicked()
            {
                app.picking = Some(Vec::new());
            }
            if count > 0 && kit::outline_button(ui, "Delete all").clicked() {
                app.confirm_delete_all = true;
            }
            kit::text_field(
                ui,
                &mut app.list_query,
                &format!("{}  Search recordings", icons::MAGNIFYING_GLASS),
                220.0,
            );
        }
    });

    if let Some(error) = &app.recordings.error {
        kit::card(ui, |ui| {
            ui.label(RichText::new(error).color(p.accent));
        });
        return;
    }
    if count == 0 {
        kit::card(ui, |ui| {
            ui.label(
                RichText::new("No recordings yet")
                    .font(font::heading(20.0))
                    .color(p.text),
            );
            ui.label(kit::muted(
                ui,
                "Press Start recording on the Overview, or turn on Auto-record and launch a game.",
            ));
        });
        return;
    }

    filter_chips(ui, app);
    ui.add_space(GAP);
    pattern_card(ui, app);

    let shown: Vec<usize> = (0..count)
        .filter(|&i| {
            let row = &app.recordings.rows[i];
            app.list_filter.keeps(row) && matches(row, &app.list_query)
        })
        .collect();
    let mut open = None;
    let mut toggle = None;
    let mut delete = None;
    let mut confirm = app.confirm_delete.clone();
    kit::card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let shown_cols = shown_columns(width);
        let fixed = fixed_width(&shown_cols);
        header_row(ui, width - fixed, &shown_cols);
        if shown.is_empty() {
            ui.add_space(16.0);
            ui.label(kit::muted(ui, "No recordings match."));
            ui.add_space(8.0);
        }
        for (n, &i) in shown.iter().enumerate() {
            let row = &app.recordings.rows[i];
            let pending = confirm.as_deref() == Some(row.path.as_path());
            let picked = app.picking.as_ref().map(|p| p.contains(&row.path));
            let last = n + 1 == shown.len();
            let session_w = width - fixed;
            match table_row(ui, row, session_w, &shown_cols, pending, picked, last) {
                RowAction::None => {}
                RowAction::Open if picked.is_some() => toggle = Some(row.path.clone()),
                RowAction::Open => open = Some(row.path.clone()),
                RowAction::AskDelete => confirm = Some(row.path.clone()),
                RowAction::Delete => delete = Some(row.path.clone()),
                RowAction::Cancel => confirm = None,
            }
        }
    });
    app.confirm_delete = confirm;
    if let Some(path) = delete {
        app.delete_recording(&path, ui.ctx());
    }
    ui.add_space(GAP);
    let cleanup = match app.settings.delete_after_days {
        0 => "Auto-delete is off.".to_string(),
        days => format!("Recordings older than {days} days are deleted automatically."),
    };
    ui.label(kit::muted(
        ui,
        format!("Recordings shorter than 10 seconds aren't saved. {cleanup}"),
    ));
    if let Some(path) = open {
        app.go(Nav::Open(path));
    }
    if let (Some(path), Some(picked)) = (toggle, app.picking.as_mut()) {
        match picked.iter().position(|p| *p == path) {
            Some(i) => {
                picked.remove(i);
            }
            None => picked.push(path),
        }
        if let [a, b] = picked.as_slice() {
            match crate::compare::load(a, b) {
                Ok(c) => app.comparison = Some(Box::new(c)),
                Err(e) => app.error = Some(format!("{e:#}")),
            }
            app.picking = None;
        }
    }
}

/// What keeps happening per game, for the games the filter shows.
fn pattern_card(ui: &mut Ui, app: &App) {
    let mut games: Vec<&str> = Vec::new();
    for row in &app.recordings.rows {
        if let Some(game) = row.game.as_deref() {
            if app.list_filter.keeps(row) && !games.contains(&game) {
                games.push(game);
            }
        }
    }
    let lines: Vec<String> = games
        .iter()
        .filter_map(|g| app.recordings.pattern(g))
        .collect();
    if lines.is_empty() {
        return;
    }
    let p = pal(ui);
    kit::card(ui, |ui| {
        kit::eyebrow(ui, "Patterns");
        for line in lines {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(icons::REPEAT).color(p.muted));
                ui.label(RichText::new(line).font(font::medium(15.0)).color(p.text));
            });
        }
    });
    ui.add_space(GAP);
}

fn filter_chips(ui: &mut Ui, app: &mut App) {
    let mut games: Vec<String> = Vec::new();
    for row in &app.recordings.rows {
        if row.game.is_some() && !games.contains(&row.title) {
            games.push(row.title.clone());
        }
    }
    let mut options = vec![(Filter::All, "All".to_string())];
    options.extend(games.into_iter().map(|g| (Filter::Game(g.clone()), g)));
    options.push((Filter::SlowedDown, "Slowed down".to_string()));
    options.push((Filter::ThisWeek, "This week".to_string()));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
        for (filter, label) in options {
            if filter_chip(ui, &label, app.list_filter == filter).clicked() {
                app.list_filter = filter;
            }
        }
    });
}

fn filter_chip(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let p = pal(ui);
    let (fill, text, stroke) = match selected {
        true => (p.text, p.bg, p.text),
        false => (Color32::TRANSPARENT, p.text, p.border),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font::medium(14.0), text);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 36.0, 36.0), Sense::click());
    let (fill, grow) = match selected {
        true => (fill, 0.0),
        false => theme::painted_look(p, fill, &response),
    };
    ui.painter()
        .rect(rect.expand(grow), 18.0, fill, Stroke::new(1.0_f32, stroke));
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, text);
    response
}

fn header_row(ui: &mut Ui, session_w: f32, shown: &[bool; 6]) {
    let p = pal(ui);
    let fixed = fixed_width(shown);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(session_w + fixed, 36.0), Sense::hover());
    let mut x = rect.left();
    let mut label = |text: &str, w: f32| {
        ui.painter().text(
            egui::pos2(x, rect.top() + 6.0),
            Align2::LEFT_TOP,
            text.to_uppercase(),
            font::medium(12.0),
            p.muted,
        );
        x += w;
    };
    label("Session", session_w);
    for ((name, w), _) in COLUMNS.iter().zip(shown).filter(|(_, on)| **on) {
        label(name, *w);
    }
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0_f32, p.border),
    );
}

enum RowAction {
    None,
    Open,
    AskDelete,
    Delete,
    Cancel,
}

fn table_row(
    ui: &mut Ui,
    row: &Row,
    session_w: f32,
    shown: &[bool; 6],
    pending: bool,
    // Some(ticked) while picking two to compare.
    picked: Option<bool>,
    last: bool,
) -> RowAction {
    let p = pal(ui);
    let width = session_w + fixed_width(shown);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_H), Sense::click());
    if response.hovered() && !pending {
        ui.painter().rect_filled(
            rect.shrink2(egui::vec2(0.0, 1.0)),
            6.0,
            p.raised.gamma_multiply(0.7),
        );
    }
    if !last {
        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0_f32, p.border),
        );
    }
    let cy = rect.center().y;
    let text_in =
        |ui: &Ui, text: String, font: egui::FontId, color: Color32, at: egui::Pos2, w: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(10.0));
            let galley = ui.painter().layout_job(job);
            let y = at.y - galley.size().y / 2.0;
            ui.painter().galley(egui::pos2(at.x, y), galley, color);
        };

    // Session: badge, name, date.
    let badge = Rect::from_center_size(egui::pos2(rect.left() + 20.0, cy), egui::vec2(38.0, 38.0));
    ui.painter()
        .rect(badge, 8.0, p.raised, Stroke::new(1.0_f32, p.border));
    if picked == Some(true) {
        ui.painter().rect_filled(badge, 8.0, p.accent);
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            icons::CHECK,
            egui::FontId::proportional(20.0),
            Color32::WHITE,
        );
    } else {
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            names::initials(&row.title),
            font::heading(14.0),
            p.text,
        );
    }
    let name_x = badge.right() + 14.0;
    let name_w = session_w - (name_x - rect.left()) - 12.0;
    text_in(
        ui,
        row.title.clone(),
        font::semibold(15.0),
        p.text,
        egui::pos2(name_x, cy - 10.0),
        name_w,
    );
    text_in(
        ui,
        names::short_date(&row.started),
        font::body(13.0),
        p.muted,
        egui::pos2(name_x, cy + 11.0),
        name_w,
    );

    let mut x = rect.left() + session_w;
    let mut action = RowAction::None;
    if pending {
        // Over every column but the session's, so it fits however many
        // columns are shown.
        let rest = Rect::from_min_max(egui::pos2(x, rect.top()), rect.right_bottom());
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rest.shrink2(egui::vec2(0.0, 16.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        child.label(RichText::new("Delete this recording?").color(p.text));
        if kit::primary_button(&mut child, "Delete", egui::Vec2::ZERO).clicked() {
            action = RowAction::Delete;
        }
        if kit::outline_button(&mut child, "Cancel").clicked() {
            action = RowAction::Cancel;
        }
        return action;
    }
    let peak = |t: Option<f64>| t.map_or("—".to_string(), |t| format!("{t:.0} °C"));
    let extra = row.extra.as_ref();
    for (i, text) in [
        fmt_time(row.duration_secs),
        peak(extra.and_then(|e| e.cpu_peak_c)),
        peak(extra.and_then(|e| e.gpu_peak_c)),
        extra
            .and_then(|e| e.avg_fps)
            .map_or("—".to_string(), |f| format!("{f:.0}")),
    ]
    .into_iter()
    .enumerate()
    {
        if !shown[i] {
            continue;
        }
        text_in(
            ui,
            text,
            font::mono(14.0),
            p.text,
            egui::pos2(x, cy),
            COLUMNS[i].1 - 10.0,
        );
        x += COLUMNS[i].1;
    }

    // Verdict pill.
    let (color, verdict) = verdict_label(extra, false, p);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(
                egui::pos2(x, cy - 15.0),
                egui::vec2(COLUMNS[VERDICT].1 - 10.0, 30.0),
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    kit::pill(&mut child, color, &verdict, false);
    x += COLUMNS[VERDICT].1;

    // Activity.
    if let Some(e) = extra.filter(|e| shown[ACTIVITY] && e.spark.len() >= 2) {
        let spark = Rect::from_min_size(
            egui::pos2(x, cy - 16.0),
            egui::vec2(COLUMNS[ACTIVITY].1 - 16.0, 32.0),
        );
        let lo = e.spark.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = e.spark.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let points: Vec<egui::Pos2> = e
            .spark
            .iter()
            .enumerate()
            .map(|(i, v)| {
                kit::to_screen(
                    spark,
                    (0.0, (e.spark.len() - 1) as f64),
                    (lo - (hi - lo).max(1.0) * 0.3, hi + 0.5),
                    [i as f64, *v],
                )
            })
            .collect();
        let line = if color == p.muted { p.accent } else { color };
        kit::line_area(ui.painter(), &points, spark.bottom(), line, 0.25);
    }
    if shown[ACTIVITY] {
        x += COLUMNS[ACTIVITY].1;
    }

    if picked.is_some() {
        return match response.clicked() {
            true => RowAction::Open,
            false => RowAction::None,
        };
    }
    let trash = Rect::from_center_size(egui::pos2(x + DELETE_W / 2.0, cy), egui::vec2(32.0, 32.0));
    // A child rather than `ui.put`: put moves the layout cursor to the
    // button, which would start the next row inside this one.
    let trash_response = kit::quiet_button(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(trash)),
        RichText::new(icons::TRASH).size(16.0).color(p.muted),
    )
    .on_hover_text("Delete this recording");
    if trash_response.clicked() {
        action = RowAction::AskDelete;
    } else if response.clicked() {
        action = RowAction::Open;
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_given_up_least_important_first() {
        let all = [true; 6];
        assert_eq!(shown_columns(1000.0), all);
        // Not quite room for everything: the activity line goes.
        let no_activity = [true, true, true, true, true, false];
        assert_eq!(
            shown_columns(SESSION_MIN + fixed_width(&all) - 1.0),
            no_activity
        );
        // Then both peaks, never one without the other.
        let core = [true, false, false, true, true, false];
        assert_eq!(
            shown_columns(SESSION_MIN + fixed_width(&no_activity) - 1.0),
            core
        );
        // Session, length, FPS, verdict and delete stay at any width.
        assert_eq!(shown_columns(100.0), core);
        // The narrowest window still fits them: 880 wide less the sidebar,
        // page margins and card padding leaves about 500.
        assert!(SESSION_MIN + fixed_width(&core) <= 500.0);
    }

    fn extra(class: &'static str, slowdowns: usize, known: bool) -> RowExtra {
        RowExtra {
            class,
            gpu_peak_c: None,
            cpu_peak_c: None,
            spark: Vec::new(),
            slowdowns: vec![(0.1, 0.2); slowdowns],
            gpu_throttle_known: known,
            avg_fps: None,
            visit: None,
            game: None,
        }
    }

    #[test]
    fn verdict_pills_say_what_the_recording_shows() {
        let p = &theme::LIGHT;
        let label = |e: RowExtra| verdict_label(Some(&e), false, p).1;
        assert_eq!(label(extra("bad", 3, true)), "Slowed down 3×");
        // A power-limit slowdown is "warn", and still a slowdown.
        assert_eq!(label(extra("warn", 1, true)), "Slowed down 1×");
        assert_eq!(label(extra("warn", 0, true)), "Ran warm");
        assert_eq!(label(extra("good", 0, true)), "No slowdowns");
        assert_eq!(label(extra("na", 0, true)), "Low load");
        // A GPU that never reports slowing down is not a quiet session.
        assert_eq!(label(extra("na", 0, false)), "Can't tell");
        assert_eq!(verdict_label(None, false, p).1, "Analysing...");
    }
}
