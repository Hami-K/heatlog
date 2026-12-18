//! The Overview: how close the machine is to slowing down, the live
//! readings that exist on this machine, the last minute, the latest
//! recording, and where every reading comes from.

use std::collections::VecDeque;

use eframe::egui::{self, Color32, RichText, Sense, Ui};
use egui_phosphor::regular as icons;

use heatlog::report::fmt_time;
use heatlog::sensors::gpu::GpuInfo;
use heatlog::session::GpuSample;

use crate::chart::{self, Chart, Series};
use crate::kit;
use crate::recordings::{self, verdict_label};
use crate::theme::{self, font, pal, GAP};
use crate::{names, worker, App, Nav, Page, HISTORY};

/// Where a CPU usually starts slowing itself down, when the CPU itself
/// has not said: most laptop CPUs throttle between 90 and 100 °C.
const TYPICAL_THROTTLE_C: f64 = 90.0;

pub fn overview(ui: &mut Ui, app: &mut App) -> Option<Nav> {
    let mut nav = None;

    kit::card(ui, |ui| {
        // Even halves: the CPU and GPU columns are the same width, so their
        // bars and tick labels match.
        kit::split(
            ui,
            720.0,
            0.5,
            true,
            |ui| {
                if let Some(to) = cpu_headroom(ui, app) {
                    nav = Some(to);
                }
            },
            |ui| gpu_sections(ui, app),
        );
    });
    ui.add_space(GAP);

    metric_cards(ui, app);
    ui.add_space(GAP);

    kit::split(
        ui,
        820.0,
        0.62,
        false,
        |ui| activity(ui, app),
        |ui| {
            if let Some(to) = latest_recording(ui, app) {
                nav = Some(to);
            }
        },
    );
    ui.add_space(GAP + 4.0);
    if let Some(to) = sources(ui, app) {
        nav = Some(to);
    }
    nav
}

/// The header of the live pages (Overview, CPU, GPU, Memory), pinned
/// above the scroll so recording is always one click away on them.
pub fn live_header(ui: &mut Ui, app: &mut App) {
    let info = app.info.as_ref();
    let (title, subtitle) = match app.page {
        Page::Cpu => ("CPU", info.map(|i| i.cpu_name.clone()).unwrap_or_default()),
        Page::Gpu => (
            "GPU",
            info.and_then(|i| i.gpu.as_ref())
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        ),
        Page::Memory => ("Memory", String::new()),
        _ => ("Overview", subtitle(app)),
    };
    kit::page_header(ui, title, &subtitle, 540.0, |ui| record_controls(ui, app));
}

fn subtitle(app: &App) -> String {
    let Some(info) = &app.info else {
        return "starting sensors...".to_string();
    };
    let mut parts = vec![info.cpu_name.clone()];
    for gpu in [&info.gpu, &info.gpu2].into_iter().flatten() {
        parts.push(gpu.name.clone());
    }
    parts.push("live, updated every second".to_string());
    parts.join(" · ")
}

// --------------------------------------------------------- record controls

fn record_controls(ui: &mut Ui, app: &mut App) {
    if record_button(ui, app) {
        app.toggle_recording();
    }
    ui.add_space(4.0);
    auto_record(ui, app);
}

/// The red button: "Start recording  Ctrl R", or the elapsed time and
/// Stop while recording.
fn record_button(ui: &mut Ui, app: &App) -> bool {
    let p = pal(ui);
    let (label, hint) = match &app.recording {
        None => ("Start recording".to_string(), "Ctrl R"),
        Some(rec) => (
            format!("Stop  {}", fmt_time(rec.started.elapsed().as_secs())),
            "Ctrl R",
        ),
    };
    let updating = app.recording.is_none() && app.install_busy();
    let text = ui
        .painter()
        .layout_no_wrap(label, font::semibold(16.0), Color32::WHITE);
    let kbd = ui
        .painter()
        .layout_no_wrap(hint.to_string(), font::mono(12.0), Color32::WHITE);
    let size = egui::vec2(
        20.0 + 12.0 + 10.0 + text.size().x + 14.0 + kbd.size().x + 14.0 + 16.0,
        46.0,
    );
    let sense = if updating {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let base = if updating {
        p.record.gamma_multiply(0.5)
    } else {
        p.record
    };
    let (fill, grow) = theme::painted_look(p, base, &response);
    let painter = ui.painter();
    painter.rect_filled(rect.expand(grow), 10.0, fill);
    let dot = egui::pos2(rect.left() + 26.0, rect.center().y);
    match app.recording {
        None => {
            painter.circle_filled(dot, 6.0, Color32::WHITE);
        }
        Some(_) => {
            let pulse = ((ui.input(|i| i.time) * 3.5).sin() * 0.5 + 0.5) as f32;
            painter.rect_filled(
                egui::Rect::from_center_size(dot, egui::vec2(11.0, 11.0)),
                2.0,
                Color32::WHITE.gamma_multiply(0.55 + 0.45 * pulse),
            );
        }
    }
    let text_w = text.size().x;
    painter.galley(
        egui::pos2(dot.x + 16.0, rect.center().y - text.size().y / 2.0),
        text,
        Color32::WHITE,
    );
    let kbd_rect = egui::Rect::from_min_size(
        egui::pos2(dot.x + 16.0 + text_w + 14.0, rect.center().y - 12.0),
        egui::vec2(kbd.size().x + 14.0, 24.0),
    );
    painter.rect(
        kbd_rect,
        5.0,
        Color32::TRANSPARENT,
        egui::Stroke::new(1.0_f32, Color32::WHITE.gamma_multiply(0.55)),
    );
    painter.galley(kbd_rect.center() - kbd.size() / 2.0, kbd, Color32::WHITE);
    let response = if updating {
        response.on_hover_text("Finishing the update first")
    } else {
        response
    };
    response.clicked()
}

const AUTO_RECORD_WIDTH: f32 = 230.0;

/// Auto-record switch and what it is watching for.
fn auto_record(ui: &mut Ui, app: &mut App) {
    let p = pal(ui);
    let games = app
        .info
        .as_ref()
        .map(|i| i.games.clone())
        .unwrap_or_default();
    egui::Frame::none()
        .fill(p.card)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(14.0, 6.0))
        .show(ui, |ui| {
            // A fixed size, so the header does not shift with the names of
            // the games being watched; long names end in "...".
            let size = egui::vec2(AUTO_RECORD_WIDTH, 32.0);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_size(size);
                    let enabled = !games.is_empty();
                    if kit::toggle(ui, &mut app.auto, enabled)
                        .on_disabled_hover_text("Add a game's process name in Settings first")
                        .changed()
                    {
                        app.send(worker::Cmd::SetAuto(app.auto));
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("Auto-record").font(font::medium(14.0)));
                        let sub = match (games.is_empty(), app.auto) {
                            (true, _) => "Add games in Settings".to_string(),
                            (false, true) => format!("Watching {}", games.join(", ")),
                            (false, false) => format!("Off · {}", games.join(", ")),
                        };
                        kit::clipped(ui, RichText::new(sub).font(font::body(12.5)).color(p.muted));
                    });
                },
            );
        });
}

// -------------------------------------------------------------- headroom

/// Running cool / Getting warm / Too hot, against the throttle point.
fn heat_state(celsius: f64, throttle: f64, p: &theme::Palette) -> (&'static str, Color32) {
    if celsius >= throttle {
        ("Too hot, slowing down", p.accent)
    } else if celsius >= throttle - 10.0 {
        ("Getting warm", p.amber)
    } else {
        ("Running cool", p.green)
    }
}

/// How sure a throttle point is, which decides how sure its sentence sounds.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Limit {
    /// Read off the chip: where it will act.
    Read,
    /// The chip's own maximum. Firmware can set a lower limit no register
    /// shows, so this is "about".
    Max,
    /// Not read at all: what most laptop chips do.
    Typical,
}

/// The sentence under a heat bar, against the throttle point and how sure
/// it is.
fn headroom_sentence(chip: &str, celsius: f64, throttle: f64, limit: Limit) -> (String, String) {
    let headroom = (throttle - celsius).round();
    if headroom <= 0.0 {
        let about = if limit == Limit::Read { "" } else { "about " };
        return (
            format!("At {about}{throttle:.0} °C or above,"),
            format!(" the point where your {chip} slows itself down to cool off."),
        );
    }
    match limit {
        Limit::Read => (
            format!("{headroom:.0} °C of headroom"),
            format!(" before your {chip} starts slowing itself down at {throttle:.0} °C."),
        ),
        Limit::Max => (
            format!("About {headroom:.0} °C of headroom"),
            format!(
                " before {throttle:.0} °C, the most this {chip} allows. Laptops can set a \
                 lower limit that heatlog can't read, so it may slow down sooner."
            ),
        ),
        Limit::Typical => (
            format!("About {headroom:.0} °C of headroom"),
            format!(
                " before {throttle:.0} °C, where most laptop {chip}s start slowing \
                 themselves down."
            ),
        ),
    }
}

fn cpu_headroom(ui: &mut Ui, app: &App) -> Option<Nav> {
    let p = pal(ui);
    let mut nav = None;
    let temp = app.latest.as_ref().and_then(|s| s.cpu_temp_c);
    let (throttle, limit) = match app.info.as_ref().and_then(|i| i.cpu_throttle) {
        Some(t) if t.set_on_this_pc() => (f64::from(t.celsius), Limit::Read),
        Some(t) => (f64::from(t.celsius), Limit::Max),
        None => (TYPICAL_THROTTLE_C, Limit::Typical),
    };
    let shown = temp.map(|_| f64::from(app.smooth(|s| s.cpu_temp_c.unwrap_or(0.0))));
    // Named like the GPU column beside it.
    let label = app.info.as_ref().map_or("CPU".to_string(), |i| {
        format!("CPU · {}", crate::names::plain(&i.cpu_name))
    });
    let column = match shown {
        Some(c) => {
            let (bold, rest) = headroom_sentence("CPU", c, throttle, limit);
            Column {
                stale: app.stale.contains("cpu_temp"),
                label: label.clone(),
                pill: Some(heat_state(c, throttle, p)),
                celsius: Some(c),
                missing: "",
                bold,
                rest,
            }
        }
        None if app.info.is_none() => Column::missing(&label, "Starting sensors...", ""),
        None => Column::missing(
            &label,
            "Temperature not set up",
            "Windows doesn't share CPU temperature with ordinary apps. heatlog can read it \
             through PawnIO, HWiNFO or LibreHardwareMonitor.",
        ),
    };
    heat_column(ui, &column);
    if temp.is_none() && app.info.is_some() {
        ui.add_space(4.0);
        if kit::outline_button(
            ui,
            format!("{}  Set up CPU temperature", icons::THERMOMETER),
        )
        .clicked()
        {
            nav = Some(Nav::Page(Page::TempSetup));
        }
    }
    nav
}

/// How faint a reading held over from an earlier sample is drawn.
const STALE_OPACITY: f32 = 0.4;

/// One column of the headroom card.
struct Column {
    /// Held over from an earlier sample: drawn greyed.
    stale: bool,
    label: String,
    pill: Option<(&'static str, Color32)>,
    celsius: Option<f64>,
    /// What stands in for the number when there is no reading.
    missing: &'static str,
    bold: String,
    rest: String,
}

impl Column {
    fn missing(label: &str, missing: &'static str, why: &str) -> Self {
        Self {
            stale: false,
            label: label.to_string(),
            pill: None,
            celsius: None,
            missing,
            bold: String::new(),
            rest: why.to_string(),
        }
    }
}

/// The CPU and every GPU are drawn by this one function, with fixed
/// heights, so their labels, numbers, bars, ticks and sentences sit on the
/// same lines side by side, whatever each one has to say.
fn heat_column(ui: &mut Ui, c: &Column) {
    let p = pal(ui);
    let width = ui.available_width();
    let row = |ui: &mut Ui, height: f32, add: &mut dyn FnMut(&mut Ui)| {
        ui.allocate_ui_with_layout(
            egui::vec2(width, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(egui::vec2(width, height));
                add(ui);
            },
        );
    };
    row(ui, 30.0, &mut |ui| {
        // Room for the pill, so a long name ends in "..." first.
        let room = if c.pill.is_some() { 150.0 } else { 0.0 };
        ui.allocate_ui(egui::vec2((width - room).max(60.0), 20.0), |ui| {
            kit::eyebrow(ui, &c.label);
        });
        let pill = match c.stale {
            true => c.pill.map(|_| ("Waiting for a reading", p.muted)),
            false => c.pill,
        };
        if let Some((word, color)) = pill {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                kit::pill(ui, color, word, true);
            });
        }
    });
    if c.stale {
        ui.multiply_opacity(STALE_OPACITY);
    }
    row(ui, 78.0, &mut |ui| match c.celsius {
        Some(celsius) => {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(format!("{celsius:.0}"))
                    .font(font::display(64.0))
                    .color(p.text),
            );
            ui.label(RichText::new("°C").font(font::body(26.0)).color(p.muted));
        }
        None => {
            ui.label(
                RichText::new(c.missing)
                    .font(font::heading(30.0))
                    .color(p.muted),
            );
        }
    });
    ui.add_space(6.0);
    kit::heat_bar(ui, c.celsius);
    ui.add_space(10.0);
    sentence(ui, &c.bold, &c.rest);
    // Back to full strength for whatever this column is followed by.
    if c.stale {
        ui.set_opacity(1.0);
    }
}

/// A sentence with its first words set in bold.
fn sentence(ui: &mut Ui, bold: &str, rest: &str) {
    let p = pal(ui);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        bold,
        0.0,
        egui::TextFormat::simple(font::semibold(15.0), p.text),
    );
    job.append(
        rest,
        0.0,
        egui::TextFormat::simple(font::body(15.0), p.muted),
    );
    job.wrap.max_width = ui.available_width();
    ui.label(job);
}

/// One section per GPU this machine has.
fn gpu_sections(ui: &mut Ui, app: &App) {
    let Some(info) = &app.info else {
        return;
    };
    let latest = app.latest.as_ref();
    let gpus = [
        (info.gpu.as_ref(), latest.and_then(|s| s.gpu.as_ref()), true),
        (
            info.gpu2.as_ref(),
            latest.and_then(|s| s.gpu2.as_ref()),
            false,
        ),
    ];
    let mut shown = 0;
    for (gpu_info, sample, first) in gpus {
        let Some(gpu_info) = gpu_info else { continue };
        if shown > 0 {
            ui.add_space(GAP);
            ui.separator();
            ui.add_space(GAP);
        }
        shown += 1;
        gpu_section(ui, app, gpu_info, sample, first);
    }
    if shown == 0 {
        heat_column(
            ui,
            &Column::missing(
                "GPU",
                "Not detected",
                "CPU and memory are still monitored and recorded.",
            ),
        );
    }
}

fn gpu_section(ui: &mut Ui, app: &App, info: &GpuInfo, sample: Option<&GpuSample>, first: bool) {
    let p = pal(ui);
    let label = format!("GPU · {}", info.name);
    let reasons = sample.and_then(|g| g.throttle.as_ref());
    let column = match sample.and_then(|g| g.temp_c) {
        Some(_) => {
            let pick = move |s: &heatlog::session::Sample| {
                let g = if first {
                    s.gpu.as_ref()
                } else {
                    s.gpu2.as_ref()
                };
                g.and_then(|g| g.temp_c).unwrap_or(0) as f32
            };
            let c = f64::from(app.smooth(pick));
            let (bold, rest) = gpu_sentence(c, info.slowdown_c, reasons);
            let pill = match (reasons.is_some_and(|r| !r.is_empty()), info.slowdown_c) {
                (true, _) => ("Slowing down", p.accent),
                (false, Some(at)) => heat_state(c, f64::from(at), p),
                // No threshold to measure against: typical laptop figures.
                (false, None) if c >= 85.0 => ("Running hot", p.accent),
                (false, None) if c >= 75.0 => ("Getting warm", p.amber),
                (false, None) => ("Running cool", p.green),
            };
            Column {
                stale: app.stale.contains(if first { "gpu" } else { "gpu2" })
                    || (first && app.stale.contains("gpu.temp")),
                label,
                pill: Some(pill),
                celsius: Some(c),
                missing: "",
                bold,
                rest,
            }
        }
        None => Column::missing(
            &label,
            "Temperature not shared",
            if info.integrated {
                "Integrated graphics don't report temperature to Windows. Usage is still tracked below."
            } else {
                "This GPU doesn't report its temperature to Windows. Usage is still tracked below."
            },
        ),
    };
    heat_column(ui, &column);
}

/// The GPU's sentence: headroom against the driver's own slowdown
/// threshold, or what is happening now, and never a threshold it did not
/// report.
fn gpu_sentence(
    celsius: f64,
    slowdown_c: Option<u32>,
    reasons: Option<&Vec<String>>,
) -> (String, String) {
    match (reasons, slowdown_c) {
        (Some(r), _) if !r.is_empty() => (
            "Slowing itself down now:".to_string(),
            format!(" {}.", r.join(", ")),
        ),
        (_, Some(at)) => headroom_sentence("GPU", celsius, f64::from(at), Limit::Read),
        (None, None) => (
            String::new(),
            "This GPU doesn't report when, or at what temperature, it slows itself down."
                .to_string(),
        ),
        (Some(_), None) => (
            String::new(),
            "Not slowing down. This GPU doesn't report the temperature at which it would."
                .to_string(),
        ),
    }
}

// --------------------------------------------------------- metric cards

enum Graph<'a> {
    Spark(&'a VecDeque<f64>, f64, Color32),
    Bar(f32, Color32),
}

struct Metric<'a> {
    label: String,
    value: String,
    unit: &'static str,
    detail: String,
    graph: Graph<'a>,
    /// Held over from an earlier sample: drawn greyed.
    stale: bool,
}

/// One card per reading this machine actually reports. A sensor that is
/// missing has no card at all, and new readings join the end of the row.
fn metric_cards(ui: &mut Ui, app: &App) {
    let p = pal(ui);
    let Some(s) = &app.latest else {
        return;
    };
    let threads = s.cpu.per_core_mhz.len();
    let mut cards = vec![
        Metric {
            label: "CPU usage".to_string(),
            stale: false,
            value: format!("{:.0}", app.smooth(|s| s.cpu.usage_pct)),
            unit: "%",
            detail: format!("across {threads} threads"),
            graph: Graph::Spark(&app.hist.cpu_pct, 100.0, p.accent),
        },
        Metric {
            label: "CPU speed".to_string(),
            stale: false,
            value: format!(
                "{:.2}",
                app.smooth(
                    |s| s.cpu.per_core_mhz.iter().copied().max().unwrap_or(0) as f32 / 1000.0
                )
            ),
            unit: "GHz",
            detail: "fastest core".to_string(),
            graph: Graph::Spark(&app.hist.cpu_ghz, max_of(&app.hist.cpu_ghz), p.accent),
        },
    ];
    let info = app.info.as_ref();
    let names = [
        info.and_then(|i| i.gpu.as_ref()).map(|g| g.name.clone()),
        info.and_then(|i| i.gpu2.as_ref()).map(|g| g.name.clone()),
    ];
    if s.gpu.is_some() {
        cards.push(Metric {
            label: "GPU usage".to_string(),
            stale: app.stale.contains("gpu"),
            value: format!(
                "{:.0}",
                app.smooth(|s| s.gpu.as_ref().map_or(0.0, |g| g.util_pct as f32))
            ),
            unit: "%",
            detail: names[0].as_deref().map(names::plain).unwrap_or_default(),
            graph: Graph::Spark(&app.hist.gpu_util_pct, 100.0, p.amber),
        });
    }
    if s.gpu2.is_some() {
        cards.push(Metric {
            label: "GPU 2 usage".to_string(),
            stale: app.stale.contains("gpu2"),
            value: format!(
                "{:.0}",
                app.smooth(|s| s.gpu2.as_ref().map_or(0.0, |g| g.util_pct as f32))
            ),
            unit: "%",
            detail: names[1].as_deref().map(names::plain).unwrap_or_default(),
            graph: Graph::Spark(&app.hist.gpu2_util_pct, 100.0, p.amber),
        });
    }
    let total_gb = info.map_or(0, |i| i.ram_total_mib) as f32 / 1024.0;
    let used_gb = app.smooth(|s| s.ram_used_mib as f32 / 1024.0);
    cards.push(Metric {
        label: "Memory".to_string(),
        stale: false,
        value: format!("{used_gb:.1}"),
        unit: "GB",
        detail: if total_gb > 0.0 {
            format!("{:.0}% of {total_gb:.1} GB", 100.0 * used_gb / total_gb)
        } else {
            "in use".to_string()
        },
        graph: Graph::Bar(
            if total_gb > 0.0 {
                used_gb / total_gb
            } else {
                0.0
            },
            p.accent,
        ),
    });
    // Only on hardware that reports them.
    if s.gpu.as_ref().is_some_and(|g| g.core_mhz.is_some()) {
        cards.push(Metric {
            label: "GPU speed".to_string(),
            stale: app.stale.contains("gpu"),
            value: format!(
                "{:.2}",
                app.smooth(
                    |s| s.gpu.as_ref().and_then(|g| g.core_mhz).unwrap_or(0) as f32 / 1000.0
                )
            ),
            unit: "GHz",
            detail: "graphics clock".to_string(),
            graph: Graph::Spark(&app.hist.gpu_ghz, max_of(&app.hist.gpu_ghz), p.amber),
        });
    }
    if s.gpu.as_ref().is_some_and(|g| g.power_w.is_some()) {
        cards.push(Metric {
            label: "GPU power".to_string(),
            stale: app.stale.contains("gpu"),
            value: format!(
                "{:.0}",
                app.smooth(|s| s.gpu.as_ref().and_then(|g| g.power_w).unwrap_or(0.0) as f32)
            ),
            unit: "W",
            detail: "drawn by the graphics chip".to_string(),
            graph: Graph::Spark(
                &app.hist.gpu_power_w,
                max_of(&app.hist.gpu_power_w),
                p.amber,
            ),
        });
    }
    if s.fastest_fan().is_some() {
        cards.push(Metric {
            label: "Fans".to_string(),
            stale: app.stale.contains("fans"),
            value: format!("{:.0}", app.smooth(|s| s.fastest_fan().unwrap_or(0) as f32)),
            unit: "rpm",
            detail: "fastest fan".to_string(),
            graph: Graph::Spark(&app.hist.fan_rpm, max_of(&app.hist.fan_rpm), p.cool),
        });
    }

    kit::flow(ui, cards.len(), 200.0, 160.0, |ui, i, rect| {
        let card = &cards[i];
        kit::card_in(ui, rect, |ui| {
            kit::eyebrow(ui, &card.label);
            ui.add_space(4.0);
            if card.stale {
                ui.multiply_opacity(STALE_OPACITY);
            }
            kit::value(ui, &card.value, card.unit, 30.0);
            let detail = if card.stale {
                "waiting for a reading"
            } else {
                &card.detail
            };
            kit::clipped(ui, kit::muted(ui, detail));
            let area = ui.max_rect();
            let graph = egui::Rect::from_min_max(
                egui::pos2(area.left(), area.bottom() - 30.0),
                area.right_bottom(),
            );
            match card.graph {
                Graph::Spark(data, y_max, color) => kit::spark(
                    ui.painter(),
                    graph,
                    data.iter().copied(),
                    HISTORY,
                    y_max,
                    color,
                    0.3,
                ),
                Graph::Bar(frac, color) => {
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(graph.left(), graph.bottom() - 10.0),
                        graph.right_bottom(),
                    );
                    ui.painter().rect_filled(bar, 5.0, p.track);
                    let filled = egui::Rect::from_min_size(
                        bar.min,
                        egui::vec2(bar.width() * frac.clamp(0.0, 1.0), bar.height()),
                    );
                    ui.painter().rect_filled(filled, 5.0, color);
                }
            }
        });
    });
}

/// A chart ceiling with a little headroom over the highest value seen.
fn max_of(data: &VecDeque<f64>) -> f64 {
    data.iter().copied().fold(0.0, f64::max).max(1e-3) * 1.15
}

// -------------------------------------------------- activity and latest

const BOTTOM_HEIGHT: f32 = 300.0;

fn activity(ui: &mut Ui, app: &App) {
    let p = pal(ui);
    kit::card(ui, |ui| {
        ui.set_min_height(BOTTOM_HEIGHT);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Last 60 seconds")
                    .font(font::semibold(18.0))
                    .color(p.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !app.hist.gpu_util_pct.is_empty() {
                    kit::pill(ui, p.amber, "GPU", false);
                }
                kit::pill(ui, p.accent, "CPU", false);
            });
        });
        ui.add_space(10.0);
        let series = |data: &VecDeque<f64>| -> Vec<[f64; 2]> {
            data.iter()
                .enumerate()
                .map(|(i, &v)| [i as f64 - (data.len() as f64 - 1.0), v])
                .collect()
        };
        let cpu = series(&app.hist.cpu_pct);
        let gpu = series(&app.hist.gpu_util_pct);
        let cpu_phrase = |v: f64| format!("CPU {v:.0}%");
        let gpu_phrase = |v: f64| format!("GPU {v:.0}%");
        let mut lines = vec![Series {
            points: &cpu,
            color: p.accent,
            fill: 0.25,
            phrase: &cpu_phrase,
        }];
        if !gpu.is_empty() {
            lines.push(Series {
                points: &gpu,
                color: p.amber,
                fill: 0.15,
                phrase: &gpu_phrase,
            });
        }
        let x_label = |x: f64| match x {
            x if x >= -0.5 => "now".to_string(),
            x => format!("{:.0} s", -x),
        };
        let when = |x: f64| match x {
            x if x >= -0.5 => "now".to_string(),
            x => format!("{:.0} s ago", -x),
        };
        chart::show(
            ui,
            &Chart {
                height: (ui.available_height()).clamp(180.0, 240.0),
                x: (-60.0, 0.0),
                y: (0.0, 100.0),
                series: lines,
                x_ticks: vec![-60.0, -45.0, -30.0, -15.0, 0.0],
                x_label: &x_label,
                y_ticks: vec![25.0, 50.0, 75.0, 100.0],
                y_label: None,
                hot_from: None,
                bands: Vec::new(),
                when: &when,
            },
        );
    });
}

fn latest_recording(ui: &mut Ui, app: &App) -> Option<Nav> {
    let p = pal(ui);
    let mut nav = None;
    kit::card(ui, |ui| {
        ui.set_min_height(BOTTOM_HEIGHT);
        kit::eyebrow(ui, "Latest recording");
        ui.add_space(6.0);
        let Some(row) = app.recordings.rows.first() else {
            ui.label(
                RichText::new("No recordings yet")
                    .font(font::heading(22.0))
                    .color(p.text),
            );
            ui.add(
                egui::Label::new(kit::muted(
                    ui,
                    "Press Start recording, or turn on Auto-record and launch a game.",
                ))
                .wrap(),
            );
            return;
        };
        kit::clipped(
            ui,
            RichText::new(&row.title)
                .font(font::heading_medium(24.0))
                .color(p.text),
        );
        ui.label(kit::muted(
            ui,
            format!(
                "{} · {}",
                names::short_date(&row.started),
                fmt_time(row.duration_secs)
            ),
        ));
        ui.add_space(10.0);
        let (color, text) = verdict_label(row.extra.as_ref(), true, p);
        kit::pill(ui, color, &text, false);
        ui.add_space(12.0);
        recordings::slowdown_strip(ui, row.extra.as_ref());
        // Buttons sit at the bottom of the card, however tall it is.
        let room = ui.available_height() - 44.0;
        if room > 0.0 {
            ui.add_space(room);
        } else {
            ui.add_space(14.0);
        }
        ui.horizontal(|ui| {
            if kit::outline_button(ui, "Open report").clicked() {
                nav = Some(Nav::Open(row.path.clone()));
            }
            ui.add_space(8.0);
            if kit::link(ui, "All recordings").clicked() {
                nav = Some(Nav::Page(Page::Recordings));
            }
        });
    });
    nav
}

// --------------------------------------------------------------- sources

/// Where each reading comes from: green when it is read in full, amber
/// when partly, grey when not at all.
fn sources(ui: &mut Ui, app: &App) -> Option<Nav> {
    let p = pal(ui);
    let info = app.info.as_ref()?;
    let mut nav = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
        ui.allocate_ui(egui::vec2(80.0, 30.0), |ui| {
            ui.add_space(6.0);
            kit::eyebrow(ui, "Sources");
        });
        match (info.cpu_temp_source, info.avail.starting) {
            (Some(source), _) => {
                kit::chip(ui, p.green, "CPU temperature", source);
            }
            (None, Some(starting)) => {
                kit::chip(
                    ui,
                    p.muted,
                    "CPU temperature",
                    &crate::pages::waiting_for(starting),
                );
            }
            (None, None) => {
                if kit::chip(ui, p.muted, "CPU temperature", "not set up")
                    .on_hover_text("Set up a temperature source")
                    .clicked()
                {
                    nav = Some(Nav::Page(Page::TempSetup));
                }
            }
        }
        kit::chip(ui, p.green, "CPU usage & speed", "Windows");
        let two = info.gpu2.is_some();
        for (i, gpu) in [&info.gpu, &info.gpu2].into_iter().flatten().enumerate() {
            let name = match (two, i) {
                (false, _) => "GPU".to_string(),
                (true, n) => format!("GPU {}", n + 1),
            };
            let (dot, detail) = match (gpu.source, gpu.experimental) {
                (_, true) => (p.amber, format!("{} · experimental", gpu.source)),
                ("Windows", _) => (p.amber, "Windows · partial".to_string()),
                (source, _) => (p.green, source.to_string()),
            };
            kit::chip(ui, dot, &name, &detail).on_hover_text(gpu.name.as_str());
        }
        let fans = app.latest.as_ref().and_then(|s| s.fastest_fan());
        match fans {
            Some(_) => {
                let from = info
                    .fan_source
                    .or(info.cpu_temp_source)
                    .unwrap_or("reported");
                kit::chip(ui, p.green, "Fans", from);
            }
            None => {
                kit::chip(ui, p.muted, "Fans", "not reported");
            }
        }
        use heatlog::sensors::presentmon::FpsState;
        let (dot, detail) = match (info.fps, &info.fps_error) {
            (FpsState::Running, _) => (p.green, "PresentMon"),
            (FpsState::NeedsAdmin, _) => (p.muted, "needs administrator"),
            (FpsState::Off, _) => (p.muted, "off in Settings"),
            (FpsState::NotDownloaded, Some(_)) => (p.amber, "PresentMon download failed"),
            (FpsState::NotDownloaded, None) => (p.muted, "getting PresentMon"),
            (FpsState::Stopped, _) => (p.amber, "PresentMon stopped"),
        };
        let chip = kit::chip(ui, dot, "FPS", detail);
        if let Some(error) = &info.fps_error {
            chip.on_hover_text(error);
        }
        if app.latest.as_ref().is_some_and(|s| s.power.is_some()) {
            kit::chip(ui, p.green, "Power source", "Windows");
        }
    });
    nav
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headroom_names_where_the_throttle_point_came_from() {
        let (bold, rest) = headroom_sentence("CPU", 56.0, 85.0, Limit::Read);
        assert_eq!(bold, "29 °C of headroom");
        assert_eq!(
            rest,
            " before your CPU starts slowing itself down at 85 °C."
        );
        // Only TjMax is known: a number, but not a promise.
        let (bold, rest) = headroom_sentence("CPU", 61.0, 100.0, Limit::Max);
        assert_eq!(bold, "About 39 °C of headroom");
        assert!(rest.contains("may slow down sooner"));
        let (_, typical) = headroom_sentence("CPU", 56.0, 90.0, Limit::Typical);
        assert!(typical.contains("most laptop CPUs"));
        let (over, _) = headroom_sentence("CPU", 101.0, 100.0, Limit::Read);
        assert_eq!(over, "At 100 °C or above,");
        let (over, _) = headroom_sentence("CPU", 101.0, 100.0, Limit::Max);
        assert_eq!(over, "At about 100 °C or above,");
    }

    #[test]
    fn the_gpu_measures_against_its_own_threshold_or_says_it_cannot() {
        let none = Vec::new();
        let (bold, rest) = gpu_sentence(40.0, Some(102), Some(&none));
        assert_eq!(bold, "62 °C of headroom");
        assert_eq!(
            rest,
            " before your GPU starts slowing itself down at 102 °C."
        );
        let (_, rest) = gpu_sentence(40.0, None, Some(&none));
        assert!(rest.contains("doesn't report the temperature"));
        let (_, rest) = gpu_sentence(40.0, None, None);
        assert!(rest.contains("doesn't report when"));
        let hot = vec!["thermal limit (hardware)".to_string()];
        assert_eq!(
            gpu_sentence(90.0, Some(102), Some(&hot)),
            (
                "Slowing itself down now:".to_string(),
                " thermal limit (hardware).".to_string()
            )
        );
    }

    #[test]
    fn heat_state_follows_the_throttle_point() {
        let p = &theme::DARK;
        assert_eq!(heat_state(56.0, 90.0, p).0, "Running cool");
        assert_eq!(heat_state(85.0, 90.0, p).0, "Getting warm");
        assert_eq!(heat_state(90.0, 90.0, p).0, "Too hot, slowing down");
        // A CPU that throttles at 100 is still fine at 85.
        assert_eq!(heat_state(85.0, 100.0, p).0, "Running cool");
    }
}
