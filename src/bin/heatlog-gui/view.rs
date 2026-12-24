//! A recording's report: the verdict in plain words, the numbers that
//! matter, a timeline with each slowdown marked, and each slowdown opened
//! up into what may have caused it and what the hardware said.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText, Sense, Stroke, Ui};
use egui_phosphor::regular as icons;

use heatlog::report::charts::{self};
use heatlog::report::{self, causes, fmt_time, slowdowns, Cooling, Series, Summary};
use heatlog::session::{self, Session};

use crate::chart::{self, Band, Chart};
use crate::kit;
use crate::names;
use crate::theme::{self, font, pal, GAP};

pub enum Action {
    None,
    Back,
    Delete(PathBuf),
    /// Add this program to Your games: the user said yes.
    AddGame(String),
    /// Open the Optimise page at this card ("What you can do").
    Optimise(&'static str),
    /// Compare this recording with an earlier one ("Did it help?").
    Compare(PathBuf, PathBuf),
}

/// The timeline's switcher: which kind of reading is charted.
#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Fps,
    FrameTime,
    Temperature,
    Speed,
    Power,
    Usage,
    Fans,
}

impl Tab {
    pub const ALL: [(Tab, &'static str); 7] = [
        (Tab::Fps, "FPS"),
        (Tab::FrameTime, "Frame time"),
        (Tab::Temperature, "Temperature"),
        (Tab::Speed, "Speed"),
        (Tab::Power, "Power"),
        (Tab::Usage, "Usage"),
        (Tab::Fans, "Fans"),
    ];

    fn of(title: &str) -> Tab {
        let title = title.to_lowercase();
        if title == "fps" {
            Tab::Fps
        } else if title == "frame time" {
            Tab::FrameTime
        } else if title.contains("fan") {
            Tab::Fans
        } else if title.contains("temperature") {
            Tab::Temperature
        } else if title.contains("speed") {
            Tab::Speed
        } else if title.contains("power") {
            Tab::Power
        } else {
            Tab::Usage
        }
    }
}

pub struct ChartView {
    pub title: &'static str,
    pub unit: &'static str,
    explain: String,
    pub points: Vec<[f64; 2]>,
    pub y_lo: f64,
    pub y_hi: f64,
    pub hot_from: Option<f64>,
    pub phrase: fn(f64) -> String,
    pub tab: Tab,
}

/// Plain-language hover text per chart, e.g. "CPU usage 10%".
fn phrase_for(title: &str) -> fn(f64) -> String {
    match title {
        "GPU temperature" => |v| format!("GPU {v:.0} °C"),
        "GPU speed" => |v| format!("GPU at {v:.2} GHz"),
        "GPU power" => |v| format!("GPU drawing {v:.0} W"),
        "GPU usage" => |v| format!("GPU usage {v:.0}%"),
        "CPU usage" => |v| format!("CPU usage {v:.0}%"),
        "CPU speed" => |v| format!("CPU at {v:.2} GHz"),
        "CPU temperature" => |v| format!("CPU {v:.0} °C"),
        "Fan speed" => |v| format!("Fans at {v:.0} rpm"),
        "Frame time" => |v| format!("Slowest frame {v:.1} ms"),
        _ => |v| format!("{v:.1}"),
    }
}

pub struct Loaded {
    path: PathBuf,
    session: Session,
    pub summary: Summary,
    pub verdict_class: &'static str,
    /// The verdict's first sentence, and the rest.
    pub headline: String,
    explanation: String,
    causes: Vec<causes::Cause>,
    pub charts: Vec<ChartView>,
    /// Stretches the game was not in front, greyed on every chart.
    away: Vec<(f64, f64)>,
    pub tab: Tab,
    /// The last export: a success fades, a failure stays until dismissed.
    export_status: Option<Result<crate::Status, String>>,
    /// Every stretch where the machine held performance back.
    pub slowdowns: Vec<slowdowns::Slowdown>,
    /// Which one is open, and the snapshot for it. Worked out on the
    /// click rather than up front: most sessions are never opened this
    /// far.
    open: Option<usize>,
    moment: Option<slowdowns::Moment>,
    /// The second picked on the FPS or frame time chart, and what the
    /// recording holds for it.
    detective: Option<slowdowns::FrameDrop>,
    /// The share card, while it is open.
    share: Option<crate::share::Share>,
    confirm_delete: bool,
    /// What keeps happening in this game across recordings, if anything.
    pub pattern: Option<String>,
    /// Ask whether the fullscreen program was the game: it is not in
    /// Your games yet. Never added without a yes.
    pub offer_game: bool,
    /// "Did it help?": what changed since the last recording of this game,
    /// and that recording, when this is the first one after a change.
    pub did_it_help: Option<(String, PathBuf)>,
}

pub fn load_session(path: &Path) -> anyhow::Result<Loaded> {
    let session = session::read(path)?;
    let summary = report::analyze(&session)?;
    let (verdict_class, mut lines) = report::verdict_lines(&summary);
    let headline = if lines.is_empty() {
        String::new()
    } else {
        lines.remove(0)
    };
    let built = charts::build(&session, &summary);
    let away = built.first().map(|c| c.away.clone()).unwrap_or_default();
    let charts: Vec<ChartView> = built
        .into_iter()
        .map(|c| {
            let (y_lo, y_hi, hot_from) = c.y_domain();
            ChartView {
                title: c.title,
                unit: c.unit,
                tab: Tab::of(c.title),
                points: charts::downsample(&c.points, charts::MAX_POINTS)
                    .into_iter()
                    .map(|(x, y)| [x, y])
                    .collect(),
                explain: c.explain,
                y_lo,
                y_hi,
                hot_from,
                phrase: phrase_for(c.title),
            }
        })
        .collect();
    let tab = charts.first().map_or(Tab::Temperature, |c| c.tab);
    let causes = causes::causes(&session, &summary);
    let slowdowns = slowdowns::find(&session, &summary);
    Ok(Loaded {
        path: path.to_path_buf(),
        session,
        summary,
        verdict_class,
        // A one-sentence headline reads as a title, without its full stop.
        headline: match headline.trim_end_matches('.').contains(". ") {
            true => headline,
            false => headline.trim_end_matches('.').to_string(),
        },
        explanation: lines.join(" "),
        causes,
        charts,
        away,
        tab,
        export_status: None,
        slowdowns,
        open: None,
        moment: None,
        detective: None,
        share: None,
        confirm_delete: false,
        pattern: None,
        offer_game: false,
        did_it_help: None,
    })
}

/// "Was this your game?" for a program that was fullscreen most of a
/// recording but is not in Your games: Some(true) to add it, Some(false)
/// for no.
pub fn game_offer(ui: &mut Ui, game: &str) -> Option<bool> {
    let mut answer = None;
    kit::card(ui, |ui| {
        ui.label(RichText::new("Was this your game?").font(font::semibold(16.0)));
        ui.label(
            RichText::new(format!(
                "{game} filled the screen for most of this recording. In Your games, \
                 heatlog records it by name and leaves out the time you alt-tab away."
            ))
            .weak(),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(format!("Add {game} to Your games")).clicked() {
                answer = Some(true);
            }
            if ui.button("No").clicked() {
                answer = Some(false);
            }
        });
    });
    ui.add_space(theme::GAP);
    answer
}

pub fn verdict_color(class: &str, p: &theme::Palette) -> Color32 {
    match class {
        "good" => p.green,
        "warn" => p.amber,
        "bad" => p.accent,
        _ => p.muted,
    }
}

/// "48 min" or "23 s".
pub fn length_words(secs: u64) -> String {
    match secs {
        s if s >= 60 => format!("{} min", (s + 30) / 60),
        s => format!("{s} s"),
    }
}

pub fn session_view(ui: &mut Ui, loaded: &mut Loaded) -> Action {
    let mut action = Action::None;
    if kit::link(ui, &format!("{}  Recordings", icons::ARROW_LEFT)).clicked() {
        action = Action::Back;
    }
    let s = &loaded.summary;
    let ended = s.started + chrono::Duration::seconds(s.duration_secs as i64);
    let mut subtitle = format!(
        "{} – {} · {}",
        names::short_date(&s.started),
        ended.format("%H:%M"),
        length_words(s.duration_secs)
    );
    if let Some(gpu) = &s.gpu_name {
        subtitle.push_str(" · ");
        subtitle.push_str(gpu);
    }
    let title = names::session_title(s.game.as_deref());
    kit::page_header(ui, &title, &subtitle, 460.0, |ui| {
        if loaded.confirm_delete {
            if kit::primary_button(ui, "Delete", egui::vec2(0.0, 36.0)).clicked() {
                action = Action::Delete(loaded.path.clone());
            }
            if kit::outline_button(ui, "Cancel").clicked() {
                loaded.confirm_delete = false;
            }
            ui.label("Delete this recording?");
        } else {
            if kit::outline_button(ui, icons::TRASH)
                .on_hover_text("Delete this recording")
                .clicked()
            {
                loaded.confirm_delete = true;
            }
            if kit::outline_button(ui, "Share card")
                .on_hover_text("A picture of this recording's figures to save or copy")
                .clicked()
            {
                open_share(loaded);
            }
            if kit::outline_button(ui, "Export report")
                .on_hover_text("Saves the report as a web page and opens it")
                .clicked()
            {
                loaded.export_status = Some(export_html(loaded).map(crate::Status::new));
            }
        }
    });
    if let Some(game) = loaded.summary.game.clone().filter(|_| loaded.offer_game) {
        match game_offer(ui, &game) {
            Some(true) => action = Action::AddGame(game),
            Some(false) => loaded.offer_game = false,
            None => {}
        }
    }
    if let Some((what, before)) = &loaded.did_it_help {
        kit::card(ui, |ui| {
            ui.label(RichText::new("Did it help?").font(font::semibold(15.0)));
            ui.label(kit::muted(
                ui,
                format!("{what} after your last recording of this game. Compare the two to see."),
            ));
            ui.add_space(6.0);
            if kit::outline_button(ui, "Compare with the recording before").clicked() {
                action = Action::Compare(before.clone(), loaded.path.clone());
            }
        });
        ui.add_space(GAP);
    }
    let now = std::time::Instant::now();
    match &loaded.export_status {
        Some(Ok(status)) => {
            if let Some(text) = status.get(now) {
                let color = pal(ui).muted.gamma_multiply(status.alpha(now));
                ui.label(RichText::new(text).color(color));
                ui.add_space(8.0);
            }
        }
        Some(Err(error)) => {
            let mut dismiss = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new(error).color(pal(ui).accent));
                dismiss = ui.small_button("Dismiss").clicked();
            });
            if dismiss {
                loaded.export_status = None;
            }
            ui.add_space(8.0);
        }
        None => {}
    }

    verdict_banner(ui, loaded);
    ui.add_space(GAP);
    summary_cards(ui, loaded);
    ui.add_space(GAP);
    timeline(ui, loaded);
    ui.add_space(GAP + 8.0);
    slowdown_list(ui, loaded);
    if let Some(id) = session_causes(ui, loaded) {
        action = Action::Optimise(id);
    }
    ui.add_space(GAP);
    technical_ui(ui, &loaded.summary);
    if let Some(share) = &mut loaded.share {
        match crate::share::show(ui.ctx(), share) {
            crate::share::Shown::Open => {}
            crate::share::Shown::Closed => loaded.share = None,
            crate::share::Shown::Done(result) => {
                loaded.share = None;
                loaded.export_status = Some(result.map(crate::Status::new));
            }
        }
    }
    action
}

// ------------------------------------------------------------- verdict

fn verdict_banner(ui: &mut Ui, loaded: &Loaded) {
    let p = pal(ui);
    let color = verdict_color(loaded.verdict_class, p);
    let icon = match loaded.verdict_class {
        "bad" => icons::FIRE,
        "warn" => icons::THERMOMETER_HOT,
        "good" => icons::CHECK,
        _ => icons::INFO,
    };
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.5_f32, color))
        .rounding(theme::CARD_ROUNDING)
        .inner_margin(24.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (tile, _) = ui.allocate_exact_size(egui::vec2(48.0, 48.0), Sense::hover());
                ui.painter().rect_filled(tile, 10.0, color);
                ui.painter().text(
                    tile.center(),
                    egui::Align2::CENTER_CENTER,
                    icon,
                    egui::FontId::proportional(24.0),
                    if loaded.verdict_class == "na" {
                        p.card
                    } else {
                        Color32::WHITE
                    },
                );
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    // A long verdict is a paragraph, not a title.
                    let headline_font = match loaded.headline.len() > 90 {
                        true => font::semibold(17.0),
                        false => font::heading(24.0),
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(&loaded.headline)
                                .font(headline_font)
                                .color(p.text),
                        )
                        .wrap(),
                    );
                    if !loaded.explanation.is_empty() {
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&loaded.explanation)
                                    .font(font::body(15.0))
                                    .color(p.muted),
                            )
                            .wrap(),
                        );
                    }
                    if let Some(pattern) = &loaded.pattern {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(icons::REPEAT).color(p.muted));
                            ui.label(
                                RichText::new(pattern)
                                    .font(font::medium(15.0))
                                    .color(p.text),
                            );
                        });
                    }
                    let chips = banner_chips(loaded, p);
                    if !chips.is_empty() {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            for (color, text) in chips {
                                kit::pill(ui, color, &text, false);
                            }
                        });
                    }
                });
            });
        });
}

/// The short facts under the verdict: cooling, power-limit slowdowns,
/// and what the machine was plugged into, where the recording knows.
fn banner_chips(loaded: &Loaded, p: &theme::Palette) -> Vec<(Color32, String)> {
    let mut chips = Vec::new();
    match loaded.summary.cooling {
        Cooling::AtLimit => chips.push((p.accent, "Cooling limit reached".to_string())),
        Cooling::FansHeldBack => chips.push((p.amber, "Fans had room to spare".to_string())),
        Cooling::Unknown => {}
    }
    let power_limited = loaded.slowdowns.iter().filter(|s| s.power_limited).count();
    match power_limited {
        0 => {}
        1 => chips.push((p.amber, "1 power-limit slowdown".to_string())),
        n => chips.push((p.amber, format!("{n} power-limit slowdowns"))),
    }
    if let Some(power) = &loaded.summary.power {
        let mut line = match (power.always_on_battery(), power.on_battery_secs) {
            (true, _) => "On battery".to_string(),
            (false, 0) => "Plugged in".to_string(),
            (false, _) => "Partly on battery".to_string(),
        };
        if let Some(mode) = power.mode() {
            line.push_str(" · ");
            line.push_str(mode);
        }
        chips.push((p.muted, line));
    }
    chips
}

// ------------------------------------------------------- summary cards

/// One card per figure this recording actually has.
fn summary_cards(ui: &mut Ui, loaded: &Loaded) {
    let s = &loaded.summary;
    let mut cards: Vec<(&str, String, &str, String)> = Vec::new();
    let peak = |series: &Series| {
        (
            format!("{:.0}", series.peak),
            format!("at {}", fmt_time(series.peak_at_secs)),
        )
    };
    if let Some(fps) = &s.fps {
        cards.push((
            "Average FPS",
            format!("{:.0}", fps.avg_fps),
            "fps",
            format!("1% low {:.0}", fps.low1_fps),
        ));
        cards.push((
            "Stutters",
            fps.stutters.to_string(),
            "",
            "frames far slower than usual".to_string(),
        ));
    } else {
        for label in ["Average FPS", "Stutters"] {
            cards.push((label, "–".to_string(), "", "not recorded".to_string()));
        }
    }
    if let Some(t) = s.gpu.as_ref().and_then(|g| g.temp_c.as_ref()) {
        let (v, at) = peak(t);
        cards.push(("Peak GPU temp", v, "°C", at));
    }
    if let Some(t) = &s.cpu_temp {
        let (v, at) = peak(t);
        cards.push(("Peak CPU temp", v, "°C", at));
    }
    let slowed: u64 = loaded.slowdowns.iter().map(|d| d.seconds).sum();
    let share = 100.0 * slowed as f64 / s.duration_secs.max(1) as f64;
    cards.push((
        "Slowed down",
        fmt_time(slowed),
        "",
        match (slowed, loaded.verdict_class) {
            (0, "na") => "too little load".to_string(),
            (0, _) => "none found".to_string(),
            _ => format!("{share:.1}% of session"),
        },
    ));
    if let Some(fan) = &s.fan_rpm {
        cards.push((
            "Fastest fans",
            format!("{:.0}", fan.peak),
            "rpm",
            format!("at {}", fmt_time(fan.peak_at_secs)),
        ));
    }
    if let Some(power) = s.gpu.as_ref().and_then(|g| g.power_w.as_ref()) {
        let (v, at) = peak(power);
        cards.push(("Peak GPU power", v, "W", at));
    }
    cards.push((
        "Peak memory",
        format!("{:.1}", s.ram_peak_mib as f64 / 1024.0),
        "GB",
        match s.ram_total_mib {
            Some(total) => format!("of {:.1} GB", total as f64 / 1024.0),
            None => "in use".to_string(),
        },
    ));
    kit::flow(ui, cards.len(), 200.0, 138.0, |ui, i, rect| {
        let (label, value, unit, detail) = &cards[i];
        kit::card_in(ui, rect, |ui| {
            kit::eyebrow(ui, label);
            ui.add_space(2.0);
            kit::value(ui, value, unit, 28.0);
            kit::clipped(ui, kit::muted(ui, detail));
        });
        if *label == "Stutters" {
            ui.interact(rect, ui.id().with("stutter rule"), egui::Sense::hover())
                .on_hover_text(STUTTER_RULE);
        }
    });
}

/// The stutter rule in plain words, from `presentmon::stutters_each_second`.
pub const STUTTER_RULE: &str = "A stutter is one frame that stayed on screen much longer than the \
    frames around it: at least 2.5 times as long as usual for the half minute around it, and at \
    least 8 ms longer. That is a jolt you can feel, not a lower frame rate.";

// ------------------------------------------------------------ timeline

/// Colour and short name for a slowdown, from what the hardware said.
fn kind(slow: &slowdowns::Slowdown, p: &theme::Palette) -> (Color32, &'static str, &'static str) {
    let reason = slow.first_reason.to_lowercase();
    match slow.source {
        slowdowns::Source::CpuEstimated => (p.amber, "CPU slowed down under load", "Estimated"),
        _ if reason.contains("thermal") || reason.contains("slowdown") => {
            (p.accent, "GPU hit its heat limit", "Heat limit")
        }
        _ if reason.contains("power") || slow.power_limited => {
            (p.amber, "GPU hit its power limit", "Power limit")
        }
        _ => (p.amber, "GPU slowed down", "Driver"),
    }
}

fn timeline(ui: &mut Ui, loaded: &mut Loaded) {
    let p = pal(ui);
    if loaded.charts.is_empty() {
        return;
    }
    let tabs: Vec<(Tab, &str)> = Tab::ALL
        .into_iter()
        .filter(|(tab, _)| loaded.charts.iter().any(|c| c.tab == *tab))
        .collect();
    let duration = loaded.summary.duration_secs.max(1) as f64;
    let bands: Vec<(f64, f64, Color32)> = loaded
        .slowdowns
        .iter()
        .map(|d| (d.start_secs as f64, d.end_secs as f64, kind(d, p).0))
        .collect();
    let mut clicked = None;
    let mut picked_at = None;
    let mut close_detective = false;
    kit::card(ui, |ui| {
        let title = tabs
            .iter()
            .find(|(t, _)| *t == loaded.tab)
            .map_or("", |(_, name)| name);
        let wide = ui.available_width() >= 560.0;
        let picker_w = 92.0 * tabs.len() as f32;
        let mut picked = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .font(font::semibold(18.0))
                    .color(p.text),
            );
            if wide && tabs.len() > 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    picked = kit::segmented(ui, &tabs, loaded.tab, picker_w);
                });
            }
        });
        if !wide && tabs.len() > 1 {
            ui.add_space(6.0);
            picked = kit::segmented(ui, &tabs, loaded.tab, ui.available_width());
        }
        if let Some(tab) = picked {
            loaded.tab = tab;
        }
        let shown: Vec<&ChartView> = loaded
            .charts
            .iter()
            .filter(|c| c.tab == loaded.tab)
            .collect();
        for chart_view in &shown {
            ui.add_space(10.0);
            if shown.len() > 1 {
                ui.label(
                    RichText::new(format!("{} ({})", chart_view.title, chart_view.unit))
                        .font(font::medium(14.0)),
                );
            }
            let phrase = chart_view.phrase;
            let phrase = move |v: f64| phrase(v);
            let unit = chart_view.unit;
            let y_label = move |v: f64| match unit {
                "°C" => format!("{v:.0}°"),
                "GHz" => format!("{v:.1}"),
                _ => format!("{v:.0}"),
            };
            let x_label = |x: f64| chart::time_label(x, duration);
            let when = |x: f64| fmt_time(x.max(0.0) as u64);
            if !loaded.away.is_empty() {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 10.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, 2.0, p.muted.gamma_multiply(0.28));
                    ui.label(kit::muted(
                        ui,
                        "Grey: alt-tabbed out of the game, not counted in FPS or slowdowns",
                    ));
                });
            }
            let series = vec![chart::Series {
                points: &chart_view.points,
                color: p.accent,
                fill: 0.22,
                phrase: &phrase,
            }];
            match chart::show(
                ui,
                &Chart {
                    height: 280.0,
                    x: (0.0, duration),
                    y: (chart_view.y_lo, chart_view.y_hi),
                    series,
                    x_ticks: chart::time_ticks(duration),
                    x_label: &x_label,
                    y_ticks: kit::nice_ticks(chart_view.y_lo, chart_view.y_hi, 5),
                    y_label: Some(&y_label),
                    hot_from: chart_view.hot_from,
                    bands: (loaded.away.iter())
                        .map(|&(from, to)| Band {
                            from,
                            to,
                            color: p.muted,
                            number: None,
                        })
                        .chain(bands.iter().enumerate().map(|(i, (from, to, color))| Band {
                            from: *from,
                            to: *to,
                            color: *color,
                            number: Some(i + 1),
                        }))
                        .collect(),
                    when: &when,
                },
            ) {
                Some(chart::Click::Marker(n)) => clicked = Some(n - 1),
                Some(chart::Click::At(x)) if frames_tab(chart_view.tab) => picked_at = Some(x),
                _ => {}
            }
            ui.add(egui::Label::new(kit::muted(ui, &chart_view.explain)).wrap());
        }
        if frames_tab(loaded.tab) {
            match &loaded.detective {
                Some(drop) => close_detective = detective_ui(ui, drop),
                None => {
                    ui.add(
                        egui::Label::new(kit::muted(
                            ui,
                            "Click a dip or a spike to see what the recording holds for that second.",
                        ))
                        .wrap(),
                    );
                }
            }
        }
    });
    if let Some(i) = clicked {
        open_slowdown(loaded, i);
    }
    if close_detective {
        loaded.detective = None;
    }
    if let Some(x) = picked_at {
        detect(loaded, x.max(0.0).round() as u64);
    }
}

/// Opens the share card for this recording.
pub fn open_share(loaded: &mut Loaded) {
    let slowed = loaded.slowdowns.iter().map(|d| d.seconds).sum();
    let facts = crate::share::facts(
        &loaded.summary,
        loaded.verdict_class,
        &loaded.headline,
        slowed,
    );
    loaded.share = Some(crate::share::Share::new(facts));
}

/// Opens the frame-drop detective at one second of the session.
pub fn detect(loaded: &mut Loaded, at_secs: u64) {
    loaded.detective = slowdowns::frame_drop(&loaded.session, &loaded.slowdowns, at_secs);
}

/// The charts drawn from the game's frames, where a click opens the
/// frame-drop detective.
fn frames_tab(tab: Tab) -> bool {
    matches!(tab, Tab::Fps | Tab::FrameTime)
}

/// The frame-drop detective for one second: the plain line first, then
/// the numbers it rests on. Returns true when closed.
fn detective_ui(ui: &mut Ui, drop: &slowdowns::FrameDrop) -> bool {
    let p = pal(ui);
    let mut close = false;
    ui.add_space(GAP);
    ui.separator();
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        kit::eyebrow(ui, &format!("At {}", fmt_time(drop.at_secs)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = kit::quiet_button(ui, "Close").clicked();
        });
    });
    ui.add(
        egui::Label::new(
            RichText::new(&drop.summary)
                .font(font::body(15.0))
                .color(p.text),
        )
        .wrap(),
    );
    ui.add_space(8.0);
    egui::Grid::new("frame drop")
        .num_columns(2)
        .spacing(egui::vec2(28.0, 6.0))
        .show(ui, |ui| {
            let mono = |text: String| RichText::new(text).font(font::mono(13.0));
            if let Some((usual, now)) = drop.fps {
                ui.label("FPS");
                ui.label(mono(format!("{usual:.0} before → {now:.0}")));
                ui.end_row();
            }
            ui.label("Stutters this second");
            ui.label(mono(drop.stutters.to_string()));
            ui.end_row();
            if let Some(ms) = drop.slowest_ms {
                ui.label("Slowest frame");
                ui.label(mono(format!("{ms:.1} ms")));
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    moment_ui(ui, &drop.moment, "frame drop moment");
    close
}

fn open_slowdown(loaded: &mut Loaded, i: usize) {
    if loaded.open == Some(i) {
        loaded.open = None;
        loaded.moment = None;
        return;
    }
    loaded.open = Some(i);
    loaded.moment = slowdowns::moment(
        &loaded.session,
        loaded.slowdowns[i].worst_at_secs,
        slowdowns::LOOKBACK_SECS,
    );
}

// ----------------------------------------------------------- slowdowns

fn slowdown_list(ui: &mut Ui, loaded: &mut Loaded) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Slowdowns")
                .font(font::heading(22.0))
                .color(p.text),
        );
        let note = match loaded.slowdowns.len() {
            0 => String::new(),
            1 => "1 found · open it for the details".to_string(),
            n => format!("{n} found · open one for the details"),
        };
        ui.label(kit::muted(ui, note));
    });
    ui.add_space(8.0);
    if loaded.slowdowns.is_empty() {
        kit::card(ui, |ui| {
            ui.label(kit::muted(
                ui,
                match loaded.verdict_class {
                    "na" => "None found, though this recording could not show every kind: see the verdict above.",
                    _ => "None found: nothing held performance back during this recording.",
                },
            ));
        });
        return;
    }
    let mut toggle = None;
    for i in 0..loaded.slowdowns.len() {
        let open = loaded.open == Some(i);
        let slow = &loaded.slowdowns[i];
        let (color, title, tag) = kind(slow, p);
        egui::Frame::none()
            .fill(p.card)
            .stroke(Stroke::new(
                if open { 1.5_f32 } else { 1.0 },
                if open { color } else { p.border },
            ))
            .rounding(theme::CARD_ROUNDING)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let head = egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(20.0, 16.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(30.0, 30.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 15.0, color);
                            ui.painter().text(
                                dot.center(),
                                egui::Align2::CENTER_CENTER,
                                (i + 1).to_string(),
                                font::semibold(14.0),
                                Color32::WHITE,
                            );
                            ui.add_space(6.0);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(if open {
                                            icons::CARET_UP
                                        } else {
                                            icons::CARET_DOWN
                                        })
                                        .size(16.0)
                                        .color(p.muted),
                                    );
                                    kit::pill(ui, color, tag, false);
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            kit::clipped(
                                                ui,
                                                RichText::new(title)
                                                    .font(font::semibold(17.0))
                                                    .color(p.text),
                                            );
                                            kit::clipped(
                                                ui,
                                                RichText::new(format!(
                                                    "{} – {} · {}",
                                                    fmt_time(slow.start_secs),
                                                    fmt_time(slow.end_secs),
                                                    length_words(slow.seconds.max(1))
                                                ))
                                                .font(font::mono(13.5))
                                                .color(p.muted),
                                            );
                                        },
                                    );
                                },
                            );
                        });
                    })
                    .response
                    .interact(Sense::click());
                if head.clicked() {
                    toggle = Some(i);
                }
                if open {
                    ui.separator();
                    egui::Frame::none()
                        .inner_margin(egui::Margin {
                            left: 20.0,
                            right: 20.0,
                            top: 12.0,
                            bottom: 20.0,
                        })
                        .show(ui, |ui| slowdown_body(ui, loaded, i));
                }
            });
        ui.add_space(10.0);
    }
    if let Some(i) = toggle {
        open_slowdown(loaded, i);
    }
}

fn slowdown_body(ui: &mut Ui, loaded: &Loaded, i: usize) {
    let p = pal(ui);
    let slow = &loaded.slowdowns[i];
    let causes = possible_causes(
        slow,
        loaded.moment.as_ref(),
        loaded.summary.cooling,
        loaded.summary.game.as_deref(),
    );
    kit::split(
        ui,
        680.0,
        0.5,
        false,
        |ui| {
            kit::eyebrow(ui, "Possible causes");
            ui.add_space(4.0);
            for cause in &causes {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("•").color(p.muted));
                    ui.add(egui::Label::new(RichText::new(cause).font(font::body(14.5))).wrap());
                });
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new("Read off the recording: suggestions, not certainties.")
                    .small()
                    .weak(),
            );
        },
        |ui| {
            kit::eyebrow(ui, "Technical breakdown");
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().interact_size.y = 22.0;
            for (label, value) in breakdown(slow) {
                ui.horizontal(|ui| {
                    ui.label(kit::muted(ui, label));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        kit::clipped(
                            ui,
                            RichText::new(value).font(font::mono(13.0)).color(p.text),
                        );
                    });
                });
                ui.separator();
            }
        },
    );
    if let Some(moment) = &loaded.moment {
        ui.add_space(GAP);
        kit::eyebrow(
            ui,
            &format!(
                "At {}, against half a minute before",
                fmt_time(moment.at_secs)
            ),
        );
        ui.add_space(4.0);
        moment_ui(ui, moment, "moment");
    }
}

/// What may have caused one slowdown, in plain words, from what the
/// recording holds at its worst moment. Nothing is said that the
/// readings do not show.
fn possible_causes(
    slow: &slowdowns::Slowdown,
    moment: Option<&slowdowns::Moment>,
    cooling: Cooling,
    game: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    let row = |label: &str| moment.and_then(|m| m.rows.iter().find(|r| r.label == label));
    let number = |text: &str| {
        text.split_whitespace()
            .next()
            .and_then(|n| n.parse::<f64>().ok())
    };
    // What a player noticed, first: the frame rate falling with it.
    if let Some((before, during)) = slow.fps.filter(|(b, d)| *d < *b * 0.9) {
        out.push(format!(
            "FPS dropped from {before:.0} to {during:.0} for {} while the {}.",
            length_words(slow.seconds.max(1)),
            kind(slow, &theme::DARK).1
        ));
    }
    let heat = slow.first_reason.contains("thermal") || slow.first_reason.contains("slowdown");
    if slow.source == slowdowns::Source::Gpu && heat {
        let fans = row("Fan speed")
            .map(|r| format!(" ({})", r.now))
            .unwrap_or_default();
        match cooling {
            Cooling::AtLimit => out.push(format!(
                "Fans were already at their top speed{fans}, so cooling was maxed out."
            )),
            Cooling::FansHeldBack => out.push(format!(
                "The fans still had room to spin faster{fans}; something may be holding them back."
            )),
            Cooling::Unknown => {}
        }
    }
    let temp_label = match slow.source {
        slowdowns::Source::Gpu => "GPU temperature",
        slowdowns::Source::CpuEstimated => "CPU temperature",
    };
    if let Some(r) = row(temp_label) {
        let chip = &temp_label[..3];
        match (number(&r.before), number(&r.now)) {
            (Some(before), Some(now)) if now - before >= 3.0 => out.push(format!(
                "The {chip} heated up from {} to {} in the half minute before.",
                r.before, r.now
            )),
            _ => out.push(format!("The {chip} was at {}.", r.now)),
        }
    }
    if slow.power_limited {
        out.push("The GPU was at its power limit.".to_string());
    }
    if row("Power source").is_some_and(|r| r.now == "battery") {
        out.push("The laptop was on battery, which lowers how much power it allows.".to_string());
    }
    for app in moment.map(|m| m.apps.as_slice()).unwrap_or_default() {
        if app.now_pct < 10.0 || game.is_some_and(|g| g.eq_ignore_ascii_case(&app.name)) {
            continue;
        }
        let who = match causes::known_background(&app.name) {
            Some(known) => format!("{} ({})", known.label, app.name),
            None => app.name.clone(),
        };
        out.push(format!(
            "{who} was using {:.0}% of the CPU, against {:.0}% half a minute earlier.",
            app.now_pct, app.before_pct
        ));
    }
    if out.is_empty() {
        out.push("Nothing in the recording stands out for this one.".to_string());
    }
    out
}

/// The numbers behind one slowdown. Rows heatlog could not work out are
/// left out rather than shown as zero.
fn breakdown(slow: &slowdowns::Slowdown) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        ("First signal", slow.first_reason.clone()),
        (
            "Reported by",
            match slow.source {
                slowdowns::Source::Gpu => "the graphics driver".to_string(),
                slowdowns::Source::CpuEstimated => "heatlog, from CPU clocks".to_string(),
            },
        ),
    ];
    if let Some(drop) = slow.clock_drop_pct {
        rows.push(("Speed drop", format!("{drop:.0}% below the session's best")));
    }
    if let Some(ramp) = slow.temp_ramp_c_per_min {
        rows.push(("Temperature rise", format!("{ramp:+.0} °C/min before")));
    }
    if let Some((before, during)) = slow.fps {
        rows.push(("FPS", format!("{before:.0} → {during:.0}")));
    }
    rows.push((
        "Power limit",
        match slow.power_limited {
            true => "reached".to_string(),
            false => "not reported".to_string(),
        },
    ));
    rows.push((
        "Back to full speed",
        format!("after {}", length_words(slow.seconds.max(1))),
    ));
    rows
}

/// The moment itself, each reading beside what it was half a minute
/// earlier, so a change is visible rather than inferred.
fn moment_ui(ui: &mut Ui, moment: &slowdowns::Moment, id: &str) {
    egui::Grid::new(id)
        .striped(true)
        .num_columns(3)
        .spacing(egui::vec2(28.0, 6.0))
        .show(ui, |ui| {
            ui.label("");
            ui.label(kit::muted(
                ui,
                format!("at {}", fmt_time(moment.before_secs)),
            ));
            ui.label(kit::muted(ui, format!("at {}", fmt_time(moment.at_secs))));
            ui.end_row();
            for row in &moment.rows {
                ui.label(row.label);
                ui.label(RichText::new(&row.before).font(font::mono(13.0)).weak());
                ui.label(RichText::new(&row.now).font(font::mono(13.0)));
                ui.end_row();
            }
            for app in &moment.apps {
                ui.label(&app.name);
                ui.label(
                    RichText::new(format!("{:.0}%", app.before_pct))
                        .font(font::mono(13.0))
                        .weak(),
                );
                ui.label(RichText::new(format!("{:.0}%", app.now_pct)).font(font::mono(13.0)));
                ui.end_row();
            }
        });
}

/// What the whole session points at, beyond any single slowdown, with
/// the Optimise cards that address it. Returns the card clicked.
fn session_causes(ui: &mut Ui, loaded: &Loaded) -> Option<&'static str> {
    if loaded.causes.is_empty() {
        return None;
    }
    let mut clicked = None;
    let p = pal(ui);
    ui.add_space(GAP);
    ui.label(
        RichText::new("Across the whole session")
            .font(font::heading(22.0))
            .color(p.text),
    );
    ui.add_space(8.0);
    for cause in &loaded.causes {
        kit::card(ui, |ui| {
            ui.label(RichText::new(&cause.headline).font(font::semibold(15.0)));
            ui.add(egui::Label::new(kit::muted(ui, &cause.detail)).wrap());
            let fixes: Vec<_> = (cause.fixes().iter())
                .filter_map(|id| heatlog::optimise::find(id))
                .collect();
            if !fixes.is_empty() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("What you can do:").color(p.text));
                    for tweak in fixes {
                        if kit::link(ui, &format!("{} (Optimise)", tweak.name)).clicked() {
                            clicked = Some(tweak.id);
                        }
                    }
                });
            }
        });
        ui.add_space(8.0);
    }
    clicked
}

fn technical_ui(ui: &mut Ui, s: &Summary) {
    kit::card(ui, |ui| {
        egui::CollapsingHeader::new(RichText::new("Technical details").font(font::semibold(16.0)))
            .show(ui, |ui| {
                // Friendly units here too: GHz and GB, not MHz and MiB.
                let row = |ui: &mut Ui, label: &str, avg: String, peak: String, at: u64| {
                    ui.label(RichText::new(label).weak());
                    ui.label(RichText::new(format!("avg {avg}")).font(font::mono(13.0)));
                    ui.label(RichText::new(format!("peak {peak}")).font(font::mono(13.0)));
                    ui.label(RichText::new(format!("at {}", fmt_time(at))).weak());
                    ui.end_row();
                };
                let plain = |ui: &mut Ui, label: &str, x: &Series, unit: &str| {
                    row(
                        ui,
                        label,
                        format!("{:.0} {unit}", x.avg),
                        format!("{:.0} {unit}", x.peak),
                        x.peak_at_secs,
                    );
                };
                let ghz = |ui: &mut Ui, label: &str, x: &Series| {
                    row(
                        ui,
                        label,
                        format!("{:.2} GHz", x.avg / 1000.0),
                        format!("{:.2} GHz", x.peak / 1000.0),
                        x.peak_at_secs,
                    );
                };
                let gb = |ui: &mut Ui, label: &str, x: &Series| {
                    row(
                        ui,
                        label,
                        format!("{:.1} GB", x.avg / 1024.0),
                        format!("{:.1} GB", x.peak / 1024.0),
                        x.peak_at_secs,
                    );
                };
                let heading = |ui: &mut Ui, text: &str| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(text).font(font::semibold(14.0)));
                };

                if let Some(gpu) = &s.gpu {
                    heading(ui, s.gpu_name.as_deref().unwrap_or("GPU"));
                    egui::Grid::new("gpu-tech").striped(true).show(ui, |ui| {
                        // Rows for the figures this GPU reported, and no
                        // rows of zeroes for the ones it cannot.
                        if let Some(temp) = &gpu.temp_c {
                            plain(ui, "Temperature", temp, "°C");
                        }
                        if let Some(clock) = &gpu.core_mhz {
                            ghz(ui, "Speed", clock);
                        }
                        plain(ui, "Utilization", &gpu.util_pct, "%");
                        if let Some(power) = &gpu.power_w {
                            plain(ui, "Power draw", power, "W");
                        }
                        gb(ui, "Memory used", &gpu.mem_used_mib);
                    });
                    match &gpu.throttle {
                        None => {
                            ui.label(
                                RichText::new("Throttling was not reported by this GPU.").weak(),
                            );
                        }
                        Some(reasons) => {
                            for t in reasons {
                                ui.label(format!(
                                    "{}: {} episode(s), {} total, longest at {}",
                                    t.reason,
                                    t.episodes,
                                    fmt_time(t.seconds),
                                    fmt_time(t.longest_at_secs)
                                ));
                            }
                        }
                    }
                } else {
                    ui.label("No GPU detected");
                }

                if let Some(second) = &s.gpu2 {
                    heading(ui, second.name.as_deref().unwrap_or("Second GPU"));
                    egui::Grid::new("gpu2-tech").striped(true).show(ui, |ui| {
                        plain(ui, "Utilization", &second.util_pct, "%");
                        gb(ui, "Memory used", &second.mem_used_mib);
                    });
                }

                heading(ui, &s.cpu_name);
                egui::Grid::new("cpu-tech").striped(true).show(ui, |ui| {
                    plain(ui, "Usage", &s.cpu.usage_pct, "%");
                    ghz(ui, "Speed (fastest core)", &s.cpu.max_core_mhz);
                    if let Some(temp) = &s.cpu_temp {
                        plain(ui, "Temperature", temp, "°C");
                    }
                });
                if let Some(fan) = &s.fan_rpm {
                    heading(ui, "Fans");
                    egui::Grid::new("fan-tech").striped(true).show(ui, |ui| {
                        plain(ui, "Speed", fan, "rpm");
                    });
                }
                if let Some(power) = &s.power {
                    heading(ui, "Power");
                    egui::Grid::new("power-tech").striped(true).show(ui, |ui| {
                        ui.label(RichText::new("Source").weak());
                        ui.label(report::power_source_line(power));
                        ui.end_row();
                        if let Some(mode) = power.mode() {
                            ui.label(RichText::new("Windows mode").weak());
                            ui.label(mode);
                            ui.end_row();
                        }
                        for (at, mode) in &power.mode_changes {
                            ui.label(RichText::new("Mode changed").weak());
                            ui.label(format!("{mode} at {}", fmt_time(*at)));
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(8.0);
                if let Some(t) = &s.cpu.throttle {
                    ui.label(format!(
                        "Estimated clock drops under load: {} episode(s), {} total \
                         ({:.1}-GHz loaded baseline)",
                        t.episodes,
                        fmt_time(t.seconds),
                        t.baseline_mhz as f64 / 1000.0
                    ));
                }
                ui.label(format!(
                    "RAM peak: {:.1} GB",
                    s.ram_peak_mib as f64 / 1024.0
                ));
            });
    });
}

impl Loaded {
    /// A fading export confirmation, for the app to schedule its repaint.
    pub fn export_status(&self) -> Option<&crate::Status> {
        self.export_status.as_ref()?.as_ref().ok()
    }
}

fn export_html(loaded: &Loaded) -> Result<String, String> {
    let path = loaded.path.with_extension("html");
    match report::html::render(&loaded.session, &loaded.summary, loaded.pattern.as_deref())
        .and_then(|html| std::fs::write(&path, html).map_err(Into::into))
    {
        Ok(()) => {
            heatlog::shell::open(&path);
            Ok(format!("Wrote {}", crate::names::shown_path(&path)))
        }
        Err(e) => Err(format!("Export failed: {e:#}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatlog::report::slowdowns::{App, Moment, Row, Slowdown, Source};

    fn slowdown(reason: &str, power_limited: bool) -> Slowdown {
        Slowdown {
            start_secs: 100,
            end_secs: 124,
            seconds: 24,
            source: Source::Gpu,
            first_reason: reason.to_string(),
            power_limited,
            clock_drop_pct: None,
            temp_ramp_c_per_min: None,
            worst_at_secs: 110,
            fps: None,
        }
    }

    fn row(label: &'static str, before: &str, now: &str) -> Row {
        Row {
            label,
            before: before.to_string(),
            now: now.to_string(),
        }
    }

    #[test]
    fn causes_come_from_the_readings_at_that_moment() {
        let moment = Moment {
            at_secs: 110,
            before_secs: 80,
            rows: vec![
                row("GPU temperature", "68 °C", "87 °C"),
                row("Fan speed", "4800 rpm", "5100 rpm"),
                row("Power source", "plugged in", "battery"),
            ],
            apps: vec![
                App {
                    name: "chrome.exe".to_string(),
                    before_pct: 2.0,
                    now_pct: 14.0,
                },
                App {
                    name: "RainbowSix.exe".to_string(),
                    before_pct: 60.0,
                    now_pct: 70.0,
                },
                App {
                    name: "quiet.exe".to_string(),
                    before_pct: 1.0,
                    now_pct: 3.0,
                },
            ],
        };
        let found = possible_causes(
            &slowdown("HW thermal slowdown", true),
            Some(&moment),
            Cooling::AtLimit,
            Some("RainbowSix.exe"),
        );
        assert_eq!(
            found,
            vec![
                "Fans were already at their top speed (5100 rpm), so cooling was maxed out.",
                "The GPU heated up from 68 °C to 87 °C in the half minute before.",
                "The GPU was at its power limit.",
                "The laptop was on battery, which lowers how much power it allows.",
                "chrome.exe was using 14% of the CPU, against 2% half a minute earlier.",
            ]
        );
    }

    #[test]
    fn a_frame_rate_drop_is_said_first_and_only_when_it_happened() {
        let mut slow = slowdown("HW thermal slowdown", false);
        slow.seconds = 8;
        slow.fps = Some((144.0, 70.0));
        let found = possible_causes(&slow, None, Cooling::Unknown, None);
        assert_eq!(
            found[0],
            "FPS dropped from 144 to 70 for 8 s while the GPU hit its heat limit."
        );
        // A frame rate that held up is not a cause.
        slow.fps = Some((144.0, 140.0));
        let found = possible_causes(&slow, None, Cooling::Unknown, None);
        assert!(!found[0].starts_with("FPS"));
    }

    #[test]
    fn nothing_is_claimed_without_a_reading() {
        let found = possible_causes(
            &slowdown("SW power cap", false),
            None,
            Cooling::AtLimit,
            None,
        );
        assert_eq!(
            found,
            vec!["Nothing in the recording stands out for this one."]
        );
    }

    #[test]
    fn the_breakdown_leaves_out_what_could_not_be_worked_out() {
        let labels: Vec<&str> = breakdown(&slowdown("HW thermal slowdown", false))
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert!(!labels.contains(&"Speed drop"));
        assert!(!labels.contains(&"Temperature rise"));
        assert!(labels.contains(&"First signal"));
    }
}
