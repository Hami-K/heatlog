//! The Optimise page: one card per Windows setting that can help games,
//! all off until turned on, with presets, "Check my PC", the change log
//! and Undo all. Every read and write starts `reg` or a Windows call, so
//! it happens off the UI thread and the page shows the last reading.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use chrono::{DateTime, Local};

use eframe::egui::{self, RichText, Ui};
use egui_phosphor::regular as icons;

use heatlog::optimise::{self, Badge, Kind, Tweak, ALL, DO_NOT_DISTURB};
use heatlog::tweaks::{self, Change};

use crate::kit;
use crate::theme::{font, pal, GAP};
use crate::App;

/// One card as last read.
struct State {
    on: bool,
    by_heatlog: bool,
    exact: String,
    blocked: Option<&'static str>,
}

/// A reading of every card, and what the last action had to say.
struct Reading {
    states: Vec<State>,
    log: Vec<Change>,
    elevated: bool,
    error: Option<String>,
    note: Option<String>,
}

#[derive(Default)]
pub struct Optimise {
    reading: Option<Reading>,
    rx: Option<Receiver<Reading>>,
    /// Showing only the cards that would change something now.
    pub check_mine: bool,
    /// Make a restore point before heatlog's first change.
    restore_point: bool,
    /// A card to scroll to, from a recording's "What you can do".
    pub focus: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq)]
enum Preset {
    Default,
    Recommended,
    Custom,
}

/// What to do on the worker thread before reading every card again.
enum Job {
    Read,
    Set(Vec<(&'static Tweak, bool)>, bool),
    UndoAll,
}

impl Optimise {
    fn start(&mut self, ctx: &egui::Context, job: Job) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut error = None;
            let mut note = None;
            match job {
                Job::Read => {}
                Job::Set(changes, restore_point) => {
                    // Before heatlog's very first change, if asked.
                    if restore_point && tweaks::changes().is_empty() && changes.iter().any(|c| c.1)
                    {
                        note = Some(match optimise::restore_point() {
                            Ok(true) => "Restore point made.".to_string(),
                            Ok(false) => {
                                "Windows didn't make a new restore point: it makes at most \
                                          one a day, and there is already one from today."
                                    .to_string()
                            }
                            Err(e) => format!("{e:#}"),
                        });
                    }
                    let failed: Vec<String> = changes
                        .into_iter()
                        .filter_map(|(t, on)| t.set(on).err().map(|e| format!("{}: {e:#}", t.name)))
                        .collect();
                    if !failed.is_empty() {
                        error = Some(failed.join("\n"));
                    }
                }
                Job::UndoAll => error = tweaks::undo_all().err().map(|e| format!("{e:#}")),
            }
            let elevated = heatlog::elevate::is_elevated();
            let states = ALL
                .iter()
                .map(|t| State {
                    on: t.is_on(),
                    by_heatlog: t.by_heatlog(),
                    exact: t.exact(),
                    blocked: t.blocked(elevated),
                })
                .collect();
            let _ = tx.send(Reading {
                states,
                log: tweaks::changes(),
                elevated,
                error,
                note,
            });
            ctx.request_repaint();
        });
        self.rx = Some(rx);
    }

    fn busy(&self) -> bool {
        self.rx.is_some()
    }

    fn preset(&self) -> Preset {
        let Some(r) = &self.reading else {
            return Preset::Custom;
        };
        let cards = || ALL.iter().zip(&r.states);
        if !cards().any(|(_, s)| s.by_heatlog) {
            Preset::Default
        } else if cards().all(|(t, s)| match t.badge == Badge::Recommended {
            // Already set by Windows, or not possible here, still counts.
            true => s.on || s.blocked.is_some(),
            false => !s.by_heatlog,
        }) {
            Preset::Recommended
        } else {
            Preset::Custom
        }
    }
}

pub fn page(ui: &mut Ui, app: &mut App) {
    let opt = &mut app.optimise;
    if let Some(reading) = opt.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
        opt.rx = None;
        if reading.error.is_some() {
            app.error = reading.error.clone();
        }
        if let Some(note) = &reading.note {
            app.set_status(note);
        }
        app.optimise.reading = Some(reading);
    }
    let opt = &mut app.optimise;
    if opt.reading.is_none() && !opt.busy() {
        opt.start(ui.ctx(), Job::Read);
    }
    let p = pal(ui);
    let subtitle = match (&opt.reading, opt.check_mine) {
        (None, _) => "Reading Windows' settings...",
        (Some(_), false) => "Windows settings that can help games. All off until you turn one on.",
        (Some(_), true) => "The Recommended settings this PC doesn't have yet.",
    };
    let mut view = opt.check_mine;
    kit::page_header(ui, "Optimise", subtitle, 300.0, |ui| {
        if let Some(v) = kit::segmented(ui, &[(false, "All"), (true, "Check my PC")], view, 260.0) {
            view = v;
        }
    });
    opt.check_mine = view;
    let preset = opt.preset();
    // Taken while the page draws and put back at the end, so the cards
    // can change the page's other fields.
    let Some(reading) = opt.reading.take() else {
        return;
    };
    let busy = opt.busy();
    let mut job = None;
    let mut restart = false;

    // Presets, the restore point and the log.
    kit::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Preset")
                    .font(font::semibold(15.0))
                    .color(p.text),
            );
            ui.add_space(8.0);
            let options = [
                (Preset::Default, "Default"),
                (Preset::Recommended, "Recommended"),
                (Preset::Custom, "Custom"),
            ];
            match kit::segmented(ui, &options, preset, 380.0) {
                Some(Preset::Default) if !busy => {
                    let off = ALL
                        .iter()
                        .zip(&reading.states)
                        .filter(|(_, s)| s.by_heatlog);
                    job = Some(Job::Set(off.map(|(t, _)| (t, false)).collect(), false));
                }
                Some(Preset::Recommended) if !busy => {
                    let changes = ALL
                        .iter()
                        .zip(&reading.states)
                        .filter_map(|(t, s)| match t.badge == Badge::Recommended {
                            true => (!s.on && s.blocked.is_none()).then_some((t, true)),
                            false => s.by_heatlog.then_some((t, false)),
                        })
                        .collect();
                    job = Some(Job::Set(changes, opt.restore_point));
                }
                _ => {}
            }
        });
        ui.label(kit::muted(
            ui,
            "Default changes nothing. Recommended turns on the cards marked Recommended. Turning \
             a card off puts back exactly what was there before.",
        ));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let mut rp = opt.restore_point && reading.elevated;
            kit::toggle(ui, &mut rp, reading.elevated && !busy);
            if reading.elevated {
                opt.restore_point = rp;
            }
            ui.label(RichText::new("Make a restore point before the first change").color(p.text));
        });
        ui.label(kit::muted(
            ui,
            match reading.elevated {
                true => {
                    "Needs System Protection turned on, and Windows makes at most one a day; \
                         heatlog says whether one was really made."
                }
                false => "Restore points need heatlog running as administrator.",
            },
        ));
    });
    ui.add_space(GAP);

    // "Check my PC": only the Recommended cards this PC doesn't have yet,
    // including ones it can't take now, which say why.
    let cards: Vec<(&'static Tweak, Option<&State>)> = ALL
        .iter()
        .zip(&reading.states)
        .filter(|(t, s)| !opt.check_mine || (t.badge == Badge::Recommended && !s.on))
        .map(|(t, s)| (t, Some(s)))
        .chain((!opt.check_mine).then_some((&DO_NOT_DISTURB, None)))
        .collect();
    if opt.check_mine && cards.is_empty() {
        kit::card(ui, |ui| {
            ui.label(kit::muted(
                ui,
                "This PC already has every Recommended setting.",
            ));
        });
        ui.add_space(GAP);
    }
    // Two columns when there's room. The cards in a row share the taller
    // one's closed height, from the last frame, so the rows line up.
    let columns = if ui.available_width() >= 900.0 { 2 } else { 1 };
    let focus = &mut opt.focus;
    let restore_point = opt.restore_point;
    for (r, row) in cards.chunks(columns).enumerate() {
        let id = egui::Id::new(("optimise-row", r));
        let height = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
        let mut tallest = 0.0_f32;
        ui.columns(columns, |cols| {
            for (col, (tweak, state)) in cols.iter_mut().zip(row) {
                // Columns justify by default, which spreads out wrapped words.
                col.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    let (flipped, admin, natural) = card(ui, tweak, *state, busy, focus, height);
                    if let Some(on) = flipped {
                        job = Some(Job::Set(vec![(*tweak, on)], restore_point && on));
                    }
                    restart |= admin;
                    tallest = tallest.max(natural);
                });
            }
        });
        if (tallest - height).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, tallest));
            ui.ctx().request_repaint();
        }
    }

    // What heatlog changed, per game too, and the way back.
    kit::card(ui, |ui| {
        kit::eyebrow(ui, "Changes heatlog made");
        if reading.log.is_empty() {
            ui.label(kit::muted(ui, "None. Windows is as heatlog found it."));
            return;
        }
        for change in &reading.log {
            let when = change
                .at
                .map(|at| at.format("%d %b %Y, %H:%M").to_string())
                .unwrap_or_default();
            let what = optimise::of_change(change)
                .map(|t| t.name.to_string())
                .unwrap_or_else(|| label_of(change));
            ui.horizontal(|ui| {
                ui.label(RichText::new(what).color(p.text));
                ui.label(kit::muted(ui, when));
            });
        }
        ui.add_space(8.0);
        let undo = ui
            .add_enabled_ui(!busy, |ui| kit::outline_button(ui, "Undo all"))
            .inner;
        if undo
            .on_hover_text("Put back every setting heatlog changed, including per-game ones")
            .clicked()
        {
            job = Some(Job::UndoAll);
        }
    });
    ui.add_space(GAP);
    ui.label(kit::muted(
        ui,
        "heatlog isn't code-signed. Some antivirus apps flag an unsigned program that changes \
         Windows settings; heatlog only changes what a card says, and only when you turn it on.",
    ));
    app.optimise.reading = Some(reading);
    if let Some(job) = job {
        app.optimise.start(ui.ctx(), job);
    }
    if restart {
        app.restart_as_admin();
    }
}

/// "Did it help?": the newest change heatlog made between this game's
/// previous recording and this one, and that previous recording. Only
/// the first recording after a change gets one.
pub fn before_change<'a, 'c>(
    started: DateTime<Local>,
    same_game: &'a [(DateTime<Local>, PathBuf)],
    changes: &'c [Change],
) -> Option<(&'a PathBuf, &'c Change)> {
    let (prev_started, prev) = (same_game.iter())
        .filter(|(at, _)| *at < started)
        .max_by_key(|(at, _)| *at)?;
    let change = (changes.iter())
        .filter(|c| c.at.is_some_and(|at| *prev_started < at && at < started))
        .max_by_key(|c| c.at)?;
    Some((prev, change))
}

/// "You turned on X on 12 Dec": the start of the Did it help? line.
pub fn sentence(change: &Change) -> String {
    let what = optimise::of_change(change)
        .map(|t| t.name.to_string())
        .unwrap_or_else(|| label_of(change));
    let when = change
        .at
        .map(|at| at.format(" on %d %b").to_string())
        .unwrap_or_default();
    format!("heatlog changed \"{what}\"{when},")
}

/// A change log entry in words, for changes no card names (per-game).
fn label_of(change: &Change) -> String {
    let game = std::path::Path::new(&change.name)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| change.name.clone());
    match change.key.as_str() {
        tweaks::GPU_KEY => format!("High-performance GPU for {game}"),
        tweaks::LAYERS_KEY => format!("Fullscreen optimisations off for {game}"),
        _ => change.name.clone(),
    }
}

/// One card. Returns the new switch position when the user flips it.
fn card(
    ui: &mut Ui,
    tweak: &'static Tweak,
    state: Option<&State>,
    busy: bool,
    focus: &mut Option<&'static str>,
    min_height: f32,
) -> (Option<bool>, bool, f32) {
    let p = pal(ui);
    let mut flipped = None;
    let mut restart = false;
    let top = ui.cursor().top();
    let natural = kit::card(ui, |ui| {
        ui.horizontal(|ui| {
            match (&tweak.kind, state) {
                (Kind::Link(uri), _) => {
                    if kit::outline_button(ui, format!("{} Open Settings", icons::ARROW_SQUARE_OUT))
                        .clicked()
                    {
                        heatlog::shell::open(uri);
                    }
                }
                (_, Some(s)) => {
                    let mut on = s.on;
                    if kit::toggle(ui, &mut on, !busy && s.blocked.is_none()).changed() {
                        flipped = Some(on);
                    }
                }
                (_, None) => {}
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(tweak.name)
                    .font(font::semibold(15.0))
                    .color(p.text),
            );
            if state.is_some_and(|s| s.on && !s.by_heatlog) {
                ui.label(kit::muted(ui, format!("{} Already set", icons::CHECK)))
                    .on_hover_text(
                        "Windows already has this setting. Turning it off changes it, and \
                         turning it on again puts back what Windows had.",
                    );
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let badge = match tweak.badge {
                Badge::Recommended => p.green,
                Badge::Optional => p.cool,
                Badge::Situational => p.amber,
            };
            kit::pill(ui, badge, tweak.badge.label(), true);
            kit::pill(ui, p.muted, tweak.impact, false);
            if tweak.admin {
                kit::pill(ui, p.amber, "Needs admin", false);
            }
            if tweak.restart {
                kit::pill(ui, p.amber, "Needs restart", false);
            }
        });
        ui.add_space(4.0);
        ui.label(kit::muted(ui, tweak.line));
        if let Some(reason) = state.and_then(|s| s.blocked) {
            ui.label(RichText::new(reason).color(p.amber));
        }
        let details = egui::CollapsingHeader::new("What exactly it does")
            .id_salt(tweak.id)
            .show(ui, |ui| {
                ui.label(RichText::new(tweak.what).color(p.text));
                if let Some(s) = state {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&s.exact)
                            .font(font::mono(13.0))
                            .color(p.muted),
                    );
                }
                ui.add_space(4.0);
                ui.label(kit::muted(
                    ui,
                    format!("Not recommended if {}", tweak.not_if),
                ));
            });
        if state.is_some_and(|s| s.blocked.is_some_and(|b| b.starts_with("Needs"))) {
            ui.add_space(4.0);
            restart = kit::outline_button(ui, "Restart heatlog as administrator").clicked();
        }
        let full = ui.min_rect().height();
        // The row lines up on its cards' closed height: an opened "What
        // exactly it does" makes only its own card taller.
        let opened = details
            .body_response
            .map_or(0.0, |r| r.rect.height() + ui.spacing().item_spacing.y);
        // Padding, not set_min_height, which counts from the content's end.
        // The space brings its own item gap, so that comes off it.
        let short = min_height - full - ui.spacing().item_spacing.y;
        if short > 0.0 {
            ui.add_space(short);
        }
        full - opened
    });
    if *focus == Some(tweak.id) {
        let rect = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        *focus = None;
    }
    ui.add_space(GAP);
    (flipped, restart, natural)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(day: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, day, 20, 0, 0).unwrap()
    }

    fn change(day: u32) -> Change {
        Change {
            key: tweaks::POWER.into(),
            name: "Power mode".into(),
            old: None,
            ty: None,
            at: Some(at(day)),
        }
    }

    #[test]
    fn only_the_first_recording_after_a_change_asks_did_it_help() {
        let rows = [(at(1), PathBuf::from("a")), (at(5), PathBuf::from("b"))];
        let changes = [change(3)];
        // b is the first after the change on the 3rd: compare with a.
        let (before, _) = before_change(at(5), &rows[..1], &changes).unwrap();
        assert_eq!(before, &PathBuf::from("a"));
        // A later one has b in between: the change is old news.
        assert!(before_change(at(7), &rows, &changes).is_none());
        // No earlier recording of the game: nothing to compare with.
        assert!(before_change(at(5), &[], &changes).is_none());
        assert!(sentence(&changes[0]).contains("Power mode: Best performance"));
    }
}
