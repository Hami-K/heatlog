//! Two recordings side by side, e.g. before and after a cooling pad: both
//! verdicts, the numbers that matter with the difference between them, and
//! both timelines on one chart.

use std::path::Path;

use eframe::egui::{self, Color32, RichText, Ui};
use egui_phosphor::regular as icons;

use heatlog::report::fmt_time;

use crate::chart::{self, Chart};
use crate::kit;
use crate::names;
use crate::theme::{font, pal, GAP};
use crate::view::{self, Loaded, Tab};

pub struct Compared {
    /// The older recording first.
    pub before: Loaded,
    pub after: Loaded,
    tab: Tab,
}

pub fn load(a: &Path, b: &Path) -> anyhow::Result<Compared> {
    let mut before = view::load_session(a)?;
    let mut after = view::load_session(b)?;
    if after.summary.started < before.summary.started {
        std::mem::swap(&mut before, &mut after);
    }
    let tab = view::Tab::ALL
        .iter()
        .map(|(t, _)| *t)
        .find(|t| has(&before, *t) && has(&after, *t))
        .unwrap_or(Tab::Temperature);
    Ok(Compared { before, after, tab })
}

fn has(l: &Loaded, tab: Tab) -> bool {
    l.charts.iter().any(|c| c.tab == tab)
}

/// Which way a figure is better, if either.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Better {
    Lower,
    Higher,
    Neither,
}

struct Figure {
    label: &'static str,
    unit: &'static str,
    better: Better,
    /// Seconds, shown as a time rather than a number.
    time: bool,
    before: Option<f64>,
    after: Option<f64>,
}

fn figures(a: &Loaded, b: &Loaded) -> Vec<Figure> {
    let pick = |f: &dyn Fn(&Loaded) -> Option<f64>| (f(a), f(b));
    let mut rows = Vec::new();
    let mut add = |label, unit, better, time, (before, after): (Option<f64>, Option<f64>)| {
        if before.is_some() || after.is_some() {
            rows.push(Figure {
                label,
                unit,
                better,
                time,
                before,
                after,
            });
        }
    };
    add(
        "Length",
        "",
        Better::Neither,
        true,
        pick(&|l| Some(l.summary.duration_secs as f64)),
    );
    add(
        "Average FPS",
        "fps",
        Better::Higher,
        false,
        pick(&|l| l.summary.fps.as_ref().map(|f| f.avg_fps)),
    );
    add(
        "1% low FPS",
        "fps",
        Better::Higher,
        false,
        pick(&|l| l.summary.fps.as_ref().map(|f| f.low1_fps)),
    );
    add(
        "Peak GPU temp",
        "°C",
        Better::Lower,
        false,
        pick(&|l| gpu(l, |g| g.temp_c.as_ref().map(|t| t.peak))),
    );
    add(
        "Average GPU temp",
        "°C",
        Better::Lower,
        false,
        pick(&|l| gpu(l, |g| g.temp_c.as_ref().map(|t| t.avg))),
    );
    add(
        "Peak CPU temp",
        "°C",
        Better::Lower,
        false,
        pick(&|l| l.summary.cpu_temp.as_ref().map(|t| t.peak)),
    );
    add(
        "Slowed down",
        "",
        Better::Lower,
        true,
        pick(&|l| Some(l.slowdowns.iter().map(|d| d.seconds).sum::<u64>() as f64)),
    );
    add(
        "Peak GPU power",
        "W",
        Better::Neither,
        false,
        pick(&|l| gpu(l, |g| g.power_w.as_ref().map(|t| t.peak))),
    );
    add(
        "Fastest fans",
        "rpm",
        Better::Neither,
        false,
        pick(&|l| l.summary.fan_rpm.as_ref().map(|t| t.peak)),
    );
    rows
}

fn gpu(l: &Loaded, f: impl Fn(&heatlog::report::GpuSummary) -> Option<f64>) -> Option<f64> {
    l.summary.gpu.as_ref().and_then(f)
}

fn shown(v: f64, unit: &str, time: bool) -> String {
    match (time, unit) {
        (true, _) => fmt_time(v.max(0.0).round() as u64),
        (false, "") => format!("{v:.0}"),
        (false, unit) => format!("{v:.0} {unit}"),
    }
}

/// "6 °C lower" and whether that is an improvement: Some(true) better,
/// Some(false) worse, None when no side is better or nothing changed.
fn difference(f: &Figure) -> (String, Option<bool>) {
    let (Some(a), Some(b)) = (f.before, f.after) else {
        return ("—".to_string(), None);
    };
    let d = b - a;
    if d.abs() < 0.5 {
        return ("same".to_string(), None);
    }
    let word = if d > 0.0 { "more" } else { "less" };
    let size = shown(d.abs(), f.unit, f.time);
    let text = match f.unit {
        "°C" if d > 0.0 => format!("{size} hotter"),
        "°C" => format!("{size} cooler"),
        _ if f.time && f.label == "Length" => {
            format!("{size} {}", if d > 0.0 { "longer" } else { "shorter" })
        }
        _ => format!("{size} {word}"),
    };
    let better = match f.better {
        Better::Lower => Some(d < 0.0),
        Better::Higher => Some(d > 0.0),
        Better::Neither => None,
    };
    (text, better)
}

pub fn compare_view(ui: &mut Ui, c: &mut Compared) -> bool {
    let back = kit::link(ui, &format!("{}  Recordings", icons::ARROW_LEFT)).clicked();
    let label = |l: &Loaded| {
        format!(
            "{}, {}",
            names::session_title(l.summary.game.as_deref()),
            names::short_date(&l.summary.started)
        )
    };
    kit::page_header(
        ui,
        "Comparing two recordings",
        &format!("{}  vs  {}", label(&c.before), label(&c.after)),
        0.0,
        |_| {},
    );
    let p = pal(ui);
    let colors = [p.cool, p.accent];

    // Verdicts, side by side. Cards are a fixed height, so they stack
    // rather than squeeze: narrower, a long verdict ran out of the card.
    kit::flow(ui, 2, 420.0, 150.0, |ui, i, rect| {
        let (name, l) = match i {
            0 => ("Before", &c.before),
            _ => ("After", &c.after),
        };
        kit::card_in(ui, rect, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 5.0, colors[i]);
                kit::eyebrow(ui, &format!("{name} · {}", label(l)));
            });
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(&l.headline)
                        .font(font::semibold(17.0))
                        .color(view::verdict_color(l.verdict_class, p)),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.label(kit::muted(
                ui,
                match l.slowdowns.len() {
                    0 => "No slowdowns".to_string(),
                    1 => "1 slowdown".to_string(),
                    n => format!("{n} slowdowns"),
                },
            ));
        });
    });
    ui.add_space(GAP);

    // The numbers.
    kit::card(ui, |ui| {
        let rows = figures(&c.before, &c.after);
        let w = ui.available_width();
        let cols = [w * 0.34, w * 0.2, w * 0.2, w * 0.26];
        let row = |ui: &mut Ui, cells: [RichText; 4]| {
            ui.horizontal(|ui| {
                for (cell, width) in cells.into_iter().zip(cols) {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(width);
                            kit::clipped(ui, cell);
                        },
                    );
                }
            });
        };
        let head = |t: &str| {
            RichText::new(t.to_uppercase())
                .font(font::medium(12.0))
                .color(p.muted)
        };
        ui.spacing_mut().item_spacing.x = 0.0;
        row(
            ui,
            [head(""), head("Before"), head("After"), head("Difference")],
        );
        for f in &rows {
            let value = |v: Option<f64>| {
                RichText::new(v.map_or("—".to_string(), |v| shown(v, f.unit, f.time)))
                    .font(font::mono(14.0))
                    .color(p.text)
            };
            let (text, better) = difference(f);
            let color = match better {
                Some(true) => p.green,
                Some(false) => p.accent,
                None => p.muted,
            };
            row(
                ui,
                [
                    RichText::new(f.label)
                        .font(font::medium(14.0))
                        .color(p.text),
                    value(f.before),
                    value(f.after),
                    RichText::new(text).font(font::medium(14.0)).color(color),
                ],
            );
        }
    });
    ui.add_space(GAP);
    timelines(ui, c, colors);
    back
}

/// Both recordings on one chart, from their own starts.
fn timelines(ui: &mut Ui, c: &mut Compared, colors: [Color32; 2]) {
    let tabs: Vec<(Tab, &str)> = Tab::ALL
        .into_iter()
        .filter(|(t, _)| has(&c.before, *t) && has(&c.after, *t))
        .collect();
    if tabs.is_empty() {
        return;
    }
    let p = pal(ui);
    kit::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Timelines")
                    .font(font::semibold(18.0))
                    .color(p.text),
            );
            if tabs.len() > 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let width = (92.0 * tabs.len() as f32).min(ui.available_width());
                    if let Some(t) = kit::segmented(ui, &tabs, c.tab, width) {
                        c.tab = t;
                    }
                });
            }
        });
        // The same chart titles in both, in the report's order.
        let titles: Vec<&'static str> = c
            .before
            .charts
            .iter()
            .filter(|v| v.tab == c.tab)
            .map(|v| v.title)
            .filter(|t| c.after.charts.iter().any(|v| v.title == *t))
            .collect();
        let duration = c
            .before
            .summary
            .duration_secs
            .max(c.after.summary.duration_secs)
            .max(1) as f64;
        for title in titles {
            let a = c.before.charts.iter().find(|v| v.title == title).unwrap();
            let b = c.after.charts.iter().find(|v| v.title == title).unwrap();
            ui.add_space(10.0);
            ui.label(RichText::new(format!("{} ({})", a.title, a.unit)).font(font::medium(14.0)));
            let (pa, pb) = (a.phrase, b.phrase);
            let before_phrase = move |v: f64| format!("Before: {}", pa(v));
            let after_phrase = move |v: f64| format!("After: {}", pb(v));
            let unit = a.unit;
            let y_label = move |v: f64| match unit {
                "°C" => format!("{v:.0}°"),
                "GHz" => format!("{v:.1}"),
                _ => format!("{v:.0}"),
            };
            let x_label = |x: f64| chart::time_label(x, duration);
            let when = |x: f64| fmt_time(x.max(0.0) as u64);
            let (y_lo, y_hi) = (a.y_lo.min(b.y_lo), a.y_hi.max(b.y_hi));
            chart::show(
                ui,
                &Chart {
                    height: 260.0,
                    x: (0.0, duration),
                    y: (y_lo, y_hi),
                    series: vec![
                        chart::Series {
                            points: &a.points,
                            color: colors[0],
                            fill: 0.0,
                            phrase: &before_phrase,
                        },
                        chart::Series {
                            points: &b.points,
                            color: colors[1],
                            fill: 0.12,
                            phrase: &after_phrase,
                        },
                    ],
                    x_ticks: chart::time_ticks(duration),
                    x_label: &x_label,
                    y_ticks: kit::nice_ticks(y_lo, y_hi, 5),
                    y_label: Some(&y_label),
                    hot_from: a.hot_from.or(b.hot_from),
                    bands: Vec::new(),
                    when: &when,
                },
            );
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (name, color) in [("Before", colors[0]), ("After", colors[1])] {
                kit::pill(ui, color, name, false);
            }
            ui.label(kit::muted(ui, "Time from the start of each recording"));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fig(unit: &'static str, better: Better, before: f64, after: f64) -> Figure {
        Figure {
            label: "x",
            unit,
            better,
            time: false,
            before: Some(before),
            after: Some(after),
        }
    }

    #[test]
    fn the_difference_says_which_way_and_whether_that_helped() {
        assert_eq!(
            difference(&fig("°C", Better::Lower, 88.0, 82.0)),
            ("6 °C cooler".to_string(), Some(true))
        );
        assert_eq!(
            difference(&fig("fps", Better::Higher, 140.0, 120.0)),
            ("20 fps less".to_string(), Some(false))
        );
        assert_eq!(
            difference(&fig("W", Better::Neither, 90.0, 100.0)),
            ("10 W more".to_string(), None)
        );
        assert_eq!(
            difference(&fig("°C", Better::Lower, 80.2, 80.0)),
            ("same".to_string(), None)
        );
        let mut slowed = fig("", Better::Lower, 300.0, 60.0);
        slowed.time = true;
        assert_eq!(difference(&slowed).1, Some(true));
        let mut missing = fig("fps", Better::Higher, 1.0, 1.0);
        missing.after = None;
        assert_eq!(difference(&missing), ("—".to_string(), None));
    }
}
