//! The CPU, GPU and Memory pages, Settings, and the CPU-temperature
//! setup flow.

use std::collections::VecDeque;

use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as icons;

use crate::chart::{self, Chart, Series};
use crate::kit::{self, card};
use crate::theme::{self, font, pal, GAP};
use crate::{worker, App, Nav, Page};

// ---------------------------------------------------------------- live pages

/// A card with the last 60 seconds of one reading, and a readout that
/// snaps to the nearest second under the pointer.
fn live_chart(
    ui: &mut egui::Ui,
    title: &str,
    data: &VecDeque<f64>,
    y_max: f64,
    color: Color32,
    phrase: &dyn Fn(f64) -> String,
    axis: &dyn Fn(f64) -> String,
) {
    kit::card(ui, |ui| {
        ui.label(RichText::new(title).font(font::semibold(17.0)));
        ui.add_space(8.0);
        let points: Vec<[f64; 2]> = data
            .iter()
            .enumerate()
            .map(|(i, &v)| [i as f64 - (data.len() as f64 - 1.0), v])
            .collect();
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
                height: 260.0,
                x: (-60.0, 0.0),
                y: (0.0, y_max),
                series: vec![Series {
                    points: &points,
                    color,
                    fill: 0.25,
                    phrase,
                }],
                x_ticks: vec![-60.0, -45.0, -30.0, -15.0, 0.0],
                x_label: &x_label,
                y_ticks: kit::nice_ticks(0.0, y_max, 4),
                y_label: Some(axis),
                hot_from: None,
                bands: Vec::new(),
                when: &when,
            },
        );
    });
}

/// Small cards of label and value, as many per row as fit.
fn stats(ui: &mut egui::Ui, stats: &[(&str, String)]) {
    kit::flow(ui, stats.len(), 190.0, 98.0, |ui, i, rect| {
        let (label, value) = &stats[i];
        kit::card_in(ui, rect, |ui| {
            kit::eyebrow(ui, label);
            ui.add_space(2.0);
            // Numbers in the digit font; a sentence ("not reported by
            // this GPU") in body text that wraps instead of being cut off.
            if value.starts_with(|c: char| c.is_ascii_digit()) {
                kit::clipped(ui, RichText::new(value).font(font::mono(17.0)));
            } else {
                ui.add(egui::Label::new(RichText::new(value).font(font::medium(14.0))).wrap());
            }
        });
    });
}

/// What to put in the Fan speed row. A laptop whose temperature comes
/// from LibreHardwareMonitor usually has no fan sensors there at all - LHM
/// reads fans off a Super I/O chip that laptops do not have - so the row
/// says where to look instead of showing nothing.
fn fan_speed_text(rpm: Option<u32>, source: Option<&str>) -> String {
    match (rpm, source) {
        (Some(rpm), _) => format!("{rpm} rpm"),
        (None, Some("LibreHardwareMonitor")) => {
            "not reported by LibreHardwareMonitor on this laptop - try HWiNFO".to_string()
        }
        // PawnIO reads temperature registers; its official modules have
        // nothing for laptop fans, so naming it here only suggests it
        // failed at a job it was never doing.
        (None, Some("PawnIO")) => {
            "not available through PawnIO - HWiNFO or LibreHardwareMonitor reads fans".to_string()
        }
        (None, Some(source)) => format!("not reported by {source}"),
        (None, None) => "unavailable - see Settings".to_string(),
    }
}

/// The temperature source that is there but not answering yet, if any.
pub fn starting(app: &App) -> Option<&'static str> {
    app.info.as_ref().and_then(|i| i.avail.starting)
}

/// How a source that is still starting is described everywhere.
pub fn waiting_for(source: &str) -> String {
    format!("Starting… waiting for {source}")
}

/// The "Starting" line in a source's card.
fn starting_line(ui: &mut egui::Ui, source: &str) {
    ui.label(RichText::new(format!("{}  {}", icons::HOURGLASS, waiting_for(source))).weak());
}

pub fn cpu(ui: &mut egui::Ui, app: &App) {
    let p = pal(ui);
    let source = app.info.as_ref().and_then(|i| i.cpu_temp_source);

    // A driver heatlog has stopped trusting is worth saying out loud,
    // even though temperatures still work through another source.
    if let Some(reason) = app.info.as_ref().and_then(|i| match &i.avail.pawnio {
        heatlog::sensors::cpu_temp::PawnIo::Blocked(_) if i.avail.starting == Some("PawnIO") => {
            None
        }
        heatlog::sensors::cpu_temp::PawnIo::Blocked(reason) => Some(reason.clone()),
        _ => None,
    }) {
        kit::card(ui, |ui| {
            ui.label(
                RichText::new(format!("{}  heatlog is not using PawnIO.", icons::WARNING))
                    .color(p.amber),
            );
            ui.label(RichText::new(reason).small());
            ui.label(
                RichText::new("Settings > CPU temperature has the details and the way out.")
                    .weak()
                    .small(),
            );
        });
        ui.add_space(GAP);
    }

    live_chart(
        ui,
        "Usage, last 60 seconds",
        &app.hist.cpu_pct,
        100.0,
        p.accent,
        &|v| format!("CPU {v:.0}%"),
        &|v| format!("{v:.0}%"),
    );
    ui.add_space(GAP);
    if !app.hist.cpu_temp_c.is_empty() {
        live_chart(
            ui,
            "Temperature, last 60 seconds",
            &app.hist.cpu_temp_c,
            100.0,
            p.amber,
            &|v| format!("CPU {v:.0} °C"),
            &|v| format!("{v:.0}°"),
        );
        ui.add_space(GAP);
    }

    let mut rows: Vec<(&str, String)> = Vec::new();
    if let Some(s) = &app.latest {
        rows.push(("Utilization", format!("{:.0}%", s.cpu.usage_pct)));
        rows.push((
            "Speed (fastest core)",
            format!(
                "{:.2} GHz",
                s.cpu.per_core_mhz.iter().copied().max().unwrap_or(0) as f64 / 1000.0
            ),
        ));
        rows.push(("Logical processors", s.cpu.per_core_mhz.len().to_string()));
        match s.cpu_temp_c {
            Some(t) => rows.push(("Temperature", format!("{t:.0} °C"))),
            None => rows.push(("Temperature", "unavailable - see Settings".to_string())),
        }
        if let Some(t) = app.info.as_ref().and_then(|i| i.cpu_throttle) {
            let at = match t.set_on_this_pc() {
                true => format!(
                    "{} °C (limit set on this PC, maximum {} °C)",
                    t.celsius, t.tjmax
                ),
                false => format!(
                    "about {} °C (the CPU's maximum; the laptop may act sooner)",
                    t.tjmax
                ),
            };
            rows.push(("Slows down at", at));
        }
        rows.push(("Fan speed", fan_speed_text(s.fastest_fan(), source)));
    } else {
        rows.push(("Status", "starting sensors...".to_string()));
    }
    stats(ui, &rows);
}

pub fn gpu(ui: &mut egui::Ui, app: &App) {
    let p = pal(ui);
    let info = app.info.as_ref();
    let main = info.and_then(|i| i.gpu.as_ref());
    match (main, app.latest.as_ref().and_then(|s| s.gpu.as_ref())) {
        (Some(gpu_info), Some(g)) => {
            source_note(ui, gpu_info);
            // A GPU with no temperature to show gets its usage charted
            // instead of an empty chart.
            match g.temp_c {
                Some(_) => live_chart(
                    ui,
                    "Temperature, last 60 seconds",
                    &app.hist.gpu_temp_c,
                    100.0,
                    p.amber,
                    &|v| format!("GPU {v:.0} °C"),
                    &|v| format!("{v:.0}°"),
                ),
                None => live_chart(
                    ui,
                    "Usage, last 60 seconds",
                    &app.hist.gpu_util_pct,
                    100.0,
                    p.amber,
                    &|v| format!("GPU {v:.0}%"),
                    &|v| format!("{v:.0}%"),
                ),
            }
            ui.add_space(GAP);
            stats(ui, &gpu_stats(g, gpu_info));

            if let Some(second) = info.and_then(|i| i.gpu2.as_ref()) {
                ui.add_space(GAP + 8.0);
                ui.label(
                    RichText::new(&second.name)
                        .font(font::heading(22.0))
                        .color(p.text),
                );
                ui.add_space(4.0);
                source_note(ui, second);
                match app.latest.as_ref().and_then(|s| s.gpu2.as_ref()) {
                    Some(g) => stats(ui, &gpu_stats(g, second)),
                    None => {
                        ui.label(RichText::new("No reading yet.").weak());
                    }
                }
            }
        }
        _ => {
            kit::card(ui, |ui| {
                ui.label(
                    RichText::new(format!("{}  No GPU detected", icons::PLUGS))
                        .font(font::semibold(16.0)),
                );
                ui.label(
                    RichText::new(
                        "CPU and memory are still monitored and recorded. heatlog reads \
                         NVIDIA GPUs through NVIDIA's own library, and Intel and AMD GPUs \
                         through Windows' graphics counters.",
                    )
                    .weak(),
                );
            });
        }
    }
}

/// Where a GPU's numbers come from, and what that costs in detail. Said
/// once per GPU rather than repeated on every row.
fn source_note(ui: &mut egui::Ui, info: &heatlog::sensors::gpu::GpuInfo) {
    let mut parts: Vec<String> = Vec::new();
    if info.integrated {
        parts.push("Integrated".to_string());
    }
    if info.source == "Windows" {
        parts
            .push("read through Windows, which reports no clocks, power or throttling".to_string());
    }
    if info.experimental {
        parts.push(
            "experimental: this combination has never been tested on real hardware".to_string(),
        );
    }
    if parts.is_empty() {
        return;
    }
    let text = parts.join(" · ");
    ui.add(egui::Label::new(RichText::new(text).weak()).wrap());
    ui.add_space(10.0);
}

/// Only the figures this GPU actually reports. A missing one is named as
/// not reported rather than shown as zero.
fn gpu_stats(
    g: &heatlog::session::GpuSample,
    info: &heatlog::sensors::gpu::GpuInfo,
) -> Vec<(&'static str, String)> {
    let mut stats = vec![("Utilization", format!("{}%", g.util_pct))];
    if let Some(temp) = g.temp_c {
        stats.push(("Temperature", format!("{temp} °C")));
    } else {
        stats.push(("Temperature", "not reported".to_string()));
    }
    if let Some(mhz) = g.core_mhz {
        stats.push(("Speed", format!("{:.2} GHz", f64::from(mhz) / 1000.0)));
    }
    if let Some(mhz) = g.mem_mhz {
        stats.push((
            "Memory speed",
            format!("{:.2} GHz", f64::from(mhz) / 1000.0),
        ));
    }
    if let Some(power) = g.power_w {
        stats.push(("Power draw", format!("{power:.0} W")));
    }
    match (info.vram_total_mib, g.shared_mem_used_mib) {
        // A card with memory of its own.
        (Some(total), _) => stats.push((
            "VRAM used",
            format!(
                "{:.1} of {:.0} GB",
                g.vram_used_mib as f64 / 1024.0,
                total as f64 / 1024.0
            ),
        )),
        // An integrated GPU borrows system memory; there is no total of
        // its own to show it against.
        (None, Some(shared)) => stats.push((
            "Memory used",
            format!(
                "{:.1} GB shared",
                (g.vram_used_mib + shared) as f64 / 1024.0
            ),
        )),
        (None, None) => stats.push((
            "Memory used",
            format!("{:.1} GB", g.vram_used_mib as f64 / 1024.0),
        )),
    }
    stats.push((
        "Throttling now",
        match &g.throttle {
            None => "not reported by this GPU".to_string(),
            Some(reasons) if reasons.is_empty() => "no".to_string(),
            Some(reasons) => reasons.join(", "),
        },
    ));
    stats
}

pub fn memory(ui: &mut egui::Ui, app: &App) {
    let p = pal(ui);
    let total_gb = app.info.as_ref().map(|i| i.ram_total_mib as f64 / 1024.0);
    live_chart(
        ui,
        "In use, last 60 seconds",
        &app.hist.ram_gb,
        total_gb.unwrap_or(16.0).max(1.0),
        p.accent,
        &|v| format!("{v:.1} GB in use"),
        &|v| format!("{v:.0} GB"),
    );
    ui.add_space(GAP);
    if let Some(s) = &app.latest {
        let used = s.ram_used_mib as f64 / 1024.0;
        let mut rows = vec![("In use", format!("{used:.1} GB"))];
        if let Some(total) = total_gb {
            rows.push(("Total", format!("{total:.1} GB")));
            rows.push(("Used", format!("{:.0}%", 100.0 * used / total)));
        }
        stats(ui, &rows);
    }
}

// ------------------------------------------------- CPU temperature setup

/// Guided setup for a CPU temperature source. heatlog never changes another
/// app's settings; it installs through winget and explains the two clicks
/// the user has to make themselves.
pub fn temp_setup(ui: &mut egui::Ui, app: &mut App) -> Option<Nav> {
    let mut nav = None;
    if kit::link(ui, &format!("{}  Overview", icons::ARROW_LEFT)).clicked() {
        nav = Some(Nav::Page(Page::Overview));
    }
    kit::page_header(
        ui,
        "Set up CPU temperature",
        "Pick one source; this page notices when it starts working",
        0.0,
        |_| {},
    );

    // Copied out rather than borrowed: the cards below need &mut app.
    let (hwinfo_sharing, hwinfo_running, lhm_web, lhm_running, lhm_path, hwinfo_path) =
        match &app.info {
            Some(info) => (
                info.avail.hwinfo_sharing,
                info.avail.hwinfo_running,
                info.avail.lhm_web,
                info.avail.lhm_running,
                info.avail.lhm_path.clone(),
                info.avail.hwinfo_path.clone(),
            ),
            None => (false, false, false, false, None, None),
        };
    if let Some(source) = app.info.as_ref().and_then(|i| i.cpu_temp_source) {
        card(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "{}  CPU temperature is working, via {source}.",
                    icons::CHECK_CIRCLE
                ))
                .color(pal(ui).green)
                .strong(),
            );
        });
        ui.add_space(8.0);
    } else if let Some(source) = starting(app) {
        card(ui, |ui| {
            starting_line(ui, source);
            ui.label(
                RichText::new(
                    "It is there but has not answered yet, which is normal for a little while \
                     after Windows starts. heatlog keeps checking and switches to it on its own.",
                )
                .weak()
                .small(),
            );
        });
        ui.add_space(8.0);
    }

    card(ui, |ui| {
        ui.label(
            "Windows has no unprivileged way to read CPU temperature. heatlog can read it \
             straight from the CPU through the PawnIO driver when it is running as \
             administrator, or borrow the reading from a monitoring app that already ships a \
             signed driver.",
        );
    });
    ui.add_space(10.0);

    pawnio_card(ui, app);
    ui.add_space(10.0);

    card(ui, |ui| {
        ui.label(RichText::new("LibreHardwareMonitor (alternative)").font(font::semibold(16.0)));
        if lhm_web {
            ui.label(
                RichText::new(format!("{}  Web server reachable.", icons::CHECK))
                    .color(pal(ui).green),
            );
        } else if starting(app) == Some("LibreHardwareMonitor") {
            starting_line(ui, "its web server");
        } else if lhm_running {
            ui.label(
                RichText::new(format!(
                    "{}  Running, but its web server is off.",
                    icons::WARNING
                ))
                .color(pal(ui).amber),
            );
        } else {
            ui.label(RichText::new("Not running.").weak());
        }
        ui.add_space(4.0);
        match lhm_path.as_ref() {
            Some(path) => {
                ui.label(
                    RichText::new(
                        "Windows will ask for admin permission, because LibreHardwareMonitor \
                         needs it to read sensors.",
                    )
                    .weak()
                    .small(),
                );
                let path = path.clone();
                if ui
                    .button(format!("{}  Start LibreHardwareMonitor", icons::PLAY))
                    .clicked()
                {
                    match start_lhm(&path) {
                        Ok(()) => app
                            .set_status("Starting LibreHardwareMonitor - accept the admin prompt."),
                        Err(e) => app.error = Some(e),
                    }
                }
                ui.add_space(4.0);
                ui.label("Then, once it is open:");
                ui.label("1.  Options > Remote Web Server > Run, and leave it running.");
                ui.label(
                    RichText::new(
                        "Windows Firewall may ask about network access. Blocking it is fine: \
                         heatlog only reads from this PC.",
                    )
                    .weak()
                    .small(),
                );
            }
            _ => {
                ui.label("Not installed, or heatlog could not find it. To install it:");
                ui.label(
                    RichText::new("winget install LibreHardwareMonitor.LibreHardwareMonitor")
                        .monospace(),
                );
                ui.label(
                    RichText::new(
                        "That package is portable: it adds no Start menu entry, and it has to \
                         be run as administrator. Use Check again afterwards and heatlog will \
                         offer to start it for you.",
                    )
                    .weak()
                    .small(),
                );
            }
        }
    });
    ui.add_space(10.0);

    card(ui, |ui| {
        ui.label(RichText::new("HWiNFO (alternative)").font(font::semibold(16.0)));
        if hwinfo_sharing {
            ui.label(
                RichText::new(format!("{}  Running and sharing sensors.", icons::CHECK))
                    .color(pal(ui).green),
            );
        } else if starting(app) == Some("HWiNFO") {
            starting_line(ui, "its shared memory");
        } else if hwinfo_running {
            ui.label(
                RichText::new(format!(
                    "{}  Running, but not sharing sensors yet.",
                    icons::WARNING
                ))
                .color(pal(ui).amber),
            );
        } else if hwinfo_path.is_some() {
            ui.label(
                RichText::new(format!("{}  Installed, but not running.", icons::WARNING))
                    .color(pal(ui).amber),
            );
        } else {
            ui.label(RichText::new("Not installed.").weak());
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Windows will ask for admin permission during the install, because HWiNFO \
                 installs a hardware-monitoring driver.",
            )
            .weak()
            .small(),
        );
        ui.horizontal(|ui| {
            ui.add_enabled_ui(app.installing.is_none() && hwinfo_path.is_none(), |ui| {
                if ui
                    .button(format!("{}  Install HWiNFO", icons::DOWNLOAD_SIMPLE))
                    .on_disabled_hover_text("Already installed")
                    .clicked()
                {
                    app.start_install("HWiNFO", "install", HWINFO_ID);
                }
            });
            if app.installing == Some("HWiNFO") {
                ui.label(RichText::new("installing, this takes a minute...").weak());
            }
        });
        if let Some(error) = app
            .install_error
            .clone()
            .filter(|_| app.installing.is_none())
        {
            ui.label(
                RichText::new("Automatic install didn't work - download HWiNFO from its official site instead.")
                    .color(pal(ui).amber),
            );
            ui.label(RichText::new(&error).weak().small());
            if ui.small_button("Dismiss").clicked() {
                app.install_error = None;
            }
            if ui
                .button(format!(
                    "{}  Open hwinfo.com download page",
                    icons::ARROW_SQUARE_OUT
                ))
                .clicked()
            {
                open_url(HWINFO_DOWNLOAD);
            }
            ui.label(
                RichText::new("Pick the installer version, not the portable one.")
                    .weak()
                    .small(),
            );
        }
        ui.add_space(6.0);
        ui.label("Then, in HWiNFO:");
        ui.label("1.  Start it in Sensors-only mode.");
        ui.label("2.  Settings > check \"Shared Memory Support\".");
        ui.label("3.  Leave HWiNFO running while you game.");
        ui.label(
            RichText::new(
                "The free version switches Shared Memory Support off again after 12 hours; \
                 heatlog will say so when that happens.",
            )
            .weak()
            .small(),
        );
    });
    ui.add_space(10.0);

    ui.label(
        RichText::new("This page checks again by itself every few seconds.")
            .weak()
            .small(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui
            .button(format!("{}  Check again", icons::ARROWS_CLOCKWISE))
            .on_hover_text("Looks for both apps again, running or newly installed")
            .clicked()
        {
            app.send(worker::Cmd::Reprobe);
            app.set_status("Looking for a temperature source...");
        }
        if let Some(status) = app.status_text() {
            let color = pal(ui).muted.gamma_multiply(app.status_alpha());
            ui.label(RichText::new(status).color(color));
        }
    });
    nav
}

/// PawnIO: the one source that needs nothing else running, and the one
/// that needs heatlog itself to be elevated. Every state here says what
/// the user can do about it, including the states where heatlog has
/// decided not to use the driver at all.
fn pawnio_card(ui: &mut egui::Ui, app: &mut App) {
    use heatlog::sensors::cpu_temp::PawnIo;
    let (state, version, update) = match &app.info {
        Some(info) => (
            info.avail.pawnio.clone(),
            info.avail.pawnio_version.clone(),
            info.avail.pawnio_update.clone(),
        ),
        None => (PawnIo::NotInstalled, None, None),
    };
    let in_use = app.info.as_ref().and_then(|i| i.cpu_temp_source) == Some("PawnIO");

    card(ui, |ui| {
        ui.label(RichText::new("PawnIO (recommended)").font(font::semibold(16.0)));
        ui.label(
            RichText::new(
                "A small signed driver that lets heatlog read the temperature the CPU reports \
                 about itself. Nothing else has to be running, and heatlog only ever reads.",
            )
            .weak()
            .small(),
        );
        ui.add_space(4.0);

        match &state {
            PawnIo::Blocked(_) if starting(app) == Some("PawnIO") => {
                starting_line(ui, "its driver");
            }
            PawnIo::Ready if in_use => {
                ui.label(
                    RichText::new(format!("{}  Reading the CPU's own sensor.", icons::CHECK))
                        .color(pal(ui).green),
                );
            }
            PawnIo::Ready => {
                ui.label(
                    RichText::new(format!("{}  Ready - heatlog will use it.", icons::CHECK))
                        .color(pal(ui).green),
                );
            }
            PawnIo::NeedsAdmin => {
                ui.label(
                    RichText::new(format!(
                        "{}  Installed, but heatlog is not running as administrator.",
                        icons::WARNING
                    ))
                    .color(pal(ui).amber),
                );
                ui.label(
                    RichText::new(
                        "PawnIO answers programs with administrator rights only, so heatlog \
                         cannot reach it on an ordinary run and will not ask you to elevate. \
                         Close heatlog, right-click it and choose Run as administrator to use \
                         it. Ordinary runs keep using LibreHardwareMonitor or HWiNFO.",
                    )
                    .weak()
                    .small(),
                );
            }
            PawnIo::NotInstalled => {
                ui.label(RichText::new("Not installed.").weak());
                ui.label(
                    RichText::new(
                        "Windows will ask for admin permission during the install, because this \
                         installs a driver. That prompt is one-off: heatlog itself never asks.",
                    )
                    .weak()
                    .small(),
                );
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(app.installing.is_none(), |ui| {
                        if ui
                            .button(format!("{}  Install PawnIO", icons::DOWNLOAD_SIMPLE))
                            .clicked()
                        {
                            app.start_install("PawnIO", "install", PAWNIO_ID);
                        }
                    });
                    if app.installing == Some("PawnIO") {
                        ui.label(RichText::new("installing, this takes a minute...").weak());
                    }
                });
                if let Some(error) = app
                    .install_error
                    .clone()
                    .filter(|_| app.installing.is_none())
                {
                    ui.label(
                        RichText::new(
                            "That didn't work. LibreHardwareMonitor or HWiNFO below work without \
                             it.",
                        )
                        .color(pal(ui).amber),
                    );
                    ui.label(RichText::new(&error).weak().small());
                    if ui.small_button("Dismiss").clicked() {
                        app.install_error = None;
                    }
                }
            }
            PawnIo::Blocked(reason) => {
                ui.label(
                    RichText::new(format!("{}  heatlog is not using PawnIO.", icons::WARNING))
                        .color(pal(ui).amber),
                );
                ui.label(reason);
                ui.label(
                    RichText::new(
                        "Temperatures still work through LibreHardwareMonitor or HWiNFO below.",
                    )
                    .weak()
                    .small(),
                );
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(app.installing.is_none(), |ui| {
                        if ui
                            .button(format!("{}  Update PawnIO", icons::ARROWS_CLOCKWISE))
                            .on_hover_text("Windows will ask for admin permission")
                            .clicked()
                        {
                            app.start_install("PawnIO", "upgrade", PAWNIO_ID);
                        }
                    });
                    if ui.button("Use LibreHardwareMonitor instead").clicked() {
                        app.settings.temp_source = "librehardwaremonitor".to_string();
                        app.save_settings();
                        app.set_status("heatlog will use LibreHardwareMonitor.");
                    }
                });
            }
        }

        if let Some(newer) = update.as_deref() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "PawnIO {newer} is available{}.",
                    version
                        .as_deref()
                        .map(|have| format!(", this PC has {have}"))
                        .unwrap_or_default()
                ))
                .weak()
                .small(),
            );
            if !matches!(state, PawnIo::Blocked(_)) {
                ui.add_enabled_ui(app.installing.is_none(), |ui| {
                    if ui
                        .button(format!("{}  Update PawnIO", icons::ARROWS_CLOCKWISE))
                        .on_hover_text("Windows will ask for admin permission")
                        .clicked()
                    {
                        app.start_install("PawnIO", "upgrade", PAWNIO_ID);
                    }
                });
            }
        }
    });
}

/// Installs through winget's official package, or falls back to HWiNFO's
/// own download page. Runs in a visible console so the user can see the
/// admin prompt and the progress.
pub const HWINFO_DOWNLOAD: &str = "https://www.hwinfo.com/download/";
/// Official packages. heatlog installs these through winget and never
/// bundles either program.
pub const HWINFO_ID: &str = "REALiX.HWiNFO";
pub const PAWNIO_ID: &str = "namazso.PawnIO";

/// Runs winget and reports what actually happened. A download can fail
/// for reasons heatlog cannot fix (HWiNFO's site has answered 403), so
/// the result is reported rather than assumed, with the official download
/// page as the way out. No retrying.
///
/// `action` is winget's own ("install" or "upgrade") and `id` is the
/// official package. heatlog never ships these programs itself.
pub fn winget(action: &str, id: &str) -> Result<(), String> {
    // Where Windows installs winget's alias, by full path: a bare name is
    // looked up next to heatlog first.
    let winget = std::env::var_os("LOCALAPPDATA")
        .map(|dir| std::path::PathBuf::from(dir).join(r"Microsoft\WindowsApps\winget.exe"))
        .ok_or_else(|| "winget is not available on this PC".to_string())?;
    let output = std::process::Command::new(winget)
        .args([
            action,
            "--id",
            id,
            "-e",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .output()
        .map_err(|_| "winget is not available on this PC".to_string())?;
    if output.status.success() {
        return Ok(());
    }
    // winget prints its diagnosis to stdout, not stderr.
    let text = String::from_utf8_lossy(&output.stdout);
    let reason = text
        .lines()
        .rev()
        .find(|line| {
            let line = line.trim();
            !line.is_empty() && !line.starts_with(['-', '\\', '|', '/', '█'])
        })
        .unwrap_or("winget could not finish")
        .trim()
        .to_string();
    Err(reason)
}

pub fn open_url(url: &str) {
    heatlog::shell::open(url);
}

/// Starts LibreHardwareMonitor with administrator rights, which it needs
/// to read sensors. Returns the path it launched.
pub fn start_lhm(path: &std::path::Path) -> Result<(), String> {
    match heatlog::shell::run_as_admin(path, "") {
        Ok(true) => Ok(()),
        Ok(false) => Err("LibreHardwareMonitor was not given administrator rights".to_string()),
        Err(e) => Err(format!("could not start LibreHardwareMonitor: {e:#}")),
    }
}

// ------------------------------------------------------------------ settings

/// The bar at the top of Settings: unsaved changes with Discard and Save,
/// "Saved" for a moment after saving, otherwise a quiet "all saved". Its
/// space is always kept, so nothing below it moves when it changes.
/// The save bar, floating at the bottom of the Settings page while
/// something is unsaved, and for a moment after saving.
pub fn settings_bar(ui: &mut egui::Ui, panel: egui::Rect, app: &mut App) {
    let now = std::time::Instant::now();
    let flashing = app
        .settings_flash
        .as_ref()
        .is_some_and(|f| f.get(now).is_some());
    if !app.settings_changed() && !flashing {
        return;
    }
    egui::Area::new(egui::Id::new("settings-bar"))
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(panel.left_bottom() + egui::vec2(0.0, -20.0))
        .show(ui.ctx(), |ui| {
            ui.set_width(panel.width() - 12.0);
            settings_banner(ui, app);
        });
}

fn settings_banner(ui: &mut egui::Ui, app: &mut App) {
    let p = pal(ui);
    let now = std::time::Instant::now();
    let base = app.settings_base.clone();
    let count: usize = SettingsTab::ALL
        .iter()
        .map(|(t, _, _)| t.changes(&app.settings, &base))
        .sum();
    let tabs: Vec<&str> = SettingsTab::ALL
        .iter()
        .filter(|(t, _, _)| t.changes(&app.settings, &base) > 0)
        .map(|(_, _, label)| *label)
        .collect();
    let unsaved = count > 0;
    let (fill, stroke) = match unsaved {
        // Solid, as it floats over the page.
        true => (
            kit::lerp_color(p.card, p.record, 0.08),
            p.record.gamma_multiply(0.45),
        ),
        false => (p.card, p.border),
    };
    egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, stroke))
        .rounding(theme::CARD_ROUNDING)
        .inner_margin(egui::Margin::symmetric(20.0, 12.0))
        .shadow(ui.style().visuals.popup_shadow)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(40.0);
                let (dot, text, detail) = if unsaved {
                    (
                        p.record,
                        format!(
                            "{count} unsaved change{}",
                            if count == 1 { "" } else { "s" }
                        ),
                        format!(" · {}", tabs.join(", ")),
                    )
                } else if let Some(text) = app.settings_flash.as_ref().and_then(|f| f.get(now)) {
                    (p.green, text.to_string(), String::new())
                } else {
                    (p.muted, "All changes saved".to_string(), String::new())
                };
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 20.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.5, dot);
                ui.label(
                    RichText::new(text)
                        .font(font::semibold(15.0))
                        .color(if unsaved { p.record } else { p.text }),
                );
                ui.label(kit::muted(ui, detail));
                if unsaved {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if kit::primary_button(ui, "Save changes", egui::Vec2::ZERO).clicked() {
                            app.save_settings();
                        }
                        if kit::outline_button(ui, "Discard").clicked() {
                            app.discard_settings();
                        }
                    });
                }
            });
        });
}

/// The Settings page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Games,
    Recording,
    Sensors,
    Updates,
    Privacy,
}

impl SettingsTab {
    const ALL: [(Self, &'static str, &'static str); 6] = [
        (Self::General, icons::GEAR_SIX, "General"),
        (Self::Games, icons::GAME_CONTROLLER, "Your games"),
        (Self::Recording, icons::LIST_BULLETS, "Recording"),
        (Self::Sensors, icons::THERMOMETER_SIMPLE, "Sensors"),
        (Self::Updates, icons::DOWNLOAD_SIMPLE, "Updates"),
        (Self::Privacy, icons::SHIELD, "Privacy & storage"),
    ];

    /// How many settings on this tab are not saved yet. Every setting
    /// belongs to exactly one tab (see the test).
    fn changes(self, now: &crate::SettingsDraft, saved: &crate::SettingsDraft) -> usize {
        let n = |b: bool| b as usize;
        match self {
            Self::General => {
                n(now.on_close != saved.on_close) + n(now.heat_alerts != saved.heat_alerts)
            }
            Self::Games => n(now.games != saved.games),
            Self::Recording => {
                n(now.interval_secs != saved.interval_secs) + n(now.record_fps != saved.record_fps)
            }
            Self::Sensors => {
                n(!now.temp_source.eq_ignore_ascii_case(&saved.temp_source))
                    + n(now.pawnio_safety_check != saved.pawnio_safety_check)
                    + n(now.pawnio_if_heatlog_unmaintained != saved.pawnio_if_heatlog_unmaintained)
            }
            Self::Updates => {
                n(now.check_updates != saved.check_updates)
                    + n(now.include_prereleases != saved.include_prereleases)
            }
            Self::Privacy => {
                n(now.delete_after_days != saved.delete_after_days)
                    + n(now.record_processes != saved.record_processes)
            }
        }
    }

    fn changed(self, now: &crate::SettingsDraft, saved: &crate::SettingsDraft) -> bool {
        self.changes(now, saved) > 0
    }
}

/// Below this page width the Settings tabs move from the side to a row.
const SETTINGS_SIDE_TABS_MIN: f32 = 760.0;

pub fn settings(ui: &mut egui::Ui, app: &mut App) -> Option<Nav> {
    let base = app.settings_base.clone();
    let mut nav = None;
    kit::page_header(ui, "Settings", "", 0.0, |_| {});
    ui.add_space(8.0);

    let marked = SettingsTab::ALL.map(|(t, _, _)| t.changed(&app.settings, &base));
    let width = ui.available_width();
    // Narrow: the tabs become a row above the content, which then keeps
    // the whole width.
    if width < SETTINGS_SIDE_TABS_MIN {
        ui.horizontal_wrapped(|ui| {
            if let Some(picked) = kit::side_tabs(ui, &SettingsTab::ALL, app.settings_tab, &marked) {
                app.settings_tab = picked;
            }
        });
        ui.add_space(GAP);
        return settings_tab(ui, app, &base);
    }
    let tabs_w = (width * 0.26).clamp(200.0, 300.0);
    let gap = GAP * 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(
            egui::vec2(tabs_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(tabs_w);
                if let Some(picked) =
                    kit::side_tabs(ui, &SettingsTab::ALL, app.settings_tab, &marked)
                {
                    app.settings_tab = picked;
                }
            },
        );
        let content_w = width - tabs_w - gap;
        ui.allocate_ui_with_layout(
            egui::vec2(content_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(content_w);
                nav = settings_tab(ui, app, &base);
            },
        );
    });
    nav
}

/// A switch for a setting held in the draft until saved.
fn switch(ui: &mut egui::Ui, on: &mut bool) {
    kit::toggle(ui, on, true);
}

fn settings_tab(ui: &mut egui::Ui, app: &mut App, base: &crate::SettingsDraft) -> Option<Nav> {
    let mut nav = None;
    let s = &mut app.settings;
    match app.settings_tab {
        SettingsTab::General => {
            kit::section(ui, icons::PALETTE, "Appearance");
            card(ui, |ui| {
                kit::eyebrow(ui, "Theme");
                ui.add_space(6.0);
                if let Some(choice) = kit::segmented(ui, &theme::Choice::ALL, app.theme, 300.0) {
                    app.set_theme(ui.ctx(), choice);
                }
                ui.add_space(6.0);
                ui.label(kit::muted(
                    ui,
                    "System follows Windows' light or dark setting and switches with it.",
                ));
            });
            ui.add_space(GAP + 8.0);

            kit::section(ui, icons::APP_WINDOW, "Window");
            card(ui, |ui| {
                use heatlog::config::OnClose;
                kit::setting_row(
                    ui,
                    "When I close heatlog",
                    "Minimise to tray keeps heatlog running next to the clock, and auto-record \
                     keeps working.",
                    app.settings.on_close != base.on_close,
                    340.0,
                    |ui| {
                        if let Some(picked) = kit::segmented(
                            ui,
                            &[
                                (OnClose::Ask, "Ask"),
                                (OnClose::Tray, "Minimise to tray"),
                                (OnClose::Exit, "Exit"),
                            ],
                            app.settings.on_close,
                            340.0,
                        ) {
                            app.settings.on_close = picked;
                        }
                    },
                );
                kit::row_rule(ui);
                let mut autostart = app.autostart;
                kit::setting_row(
                    ui,
                    "Start with Windows",
                    "Opens quietly in the notification area when you sign in.",
                    false,
                    60.0,
                    |ui| {
                        if kit::toggle(ui, &mut autostart, true).changed() {
                            match heatlog::autostart::set(autostart) {
                                Ok(()) => app.autostart = autostart,
                                Err(e) => {
                                    app.error = Some(format!("could not change the setting: {e:#}"))
                                }
                            }
                        }
                    },
                );
                kit::row_rule(ui);
                let mut always = app.always_admin;
                let mut flipped = false;
                kit::setting_row(
                    ui,
                    "Always start as administrator",
                    "Needed for CPU temperature and FPS. Windows asks for permission each time \
                     heatlog starts.",
                    false,
                    60.0,
                    |ui| flipped = kit::toggle(ui, &mut always, true).changed(),
                );
                if flipped {
                    match heatlog::elevate::set_always_elevated(always) {
                        Ok(()) => {
                            app.always_admin = always;
                            app.set_status(match always {
                                true => "heatlog will ask for administrator rights when it starts.",
                                false => "heatlog will start normally.",
                            });
                        }
                        Err(e) => app.error = Some(format!("could not change the setting: {e:#}")),
                    }
                }
            });
            ui.add_space(GAP + 8.0);

            kit::section(ui, icons::BELL, "Alerts");
            card(ui, |ui| {
                kit::setting_row(
                    ui,
                    "Heat alerts while recording",
                    "A notification when the CPU or GPU stays at its heat limit for 10 seconds. \
                     At most one every 10 minutes.",
                    app.settings.heat_alerts != base.heat_alerts,
                    60.0,
                    |ui| switch(ui, &mut app.settings.heat_alerts),
                );
            });
        }

        SettingsTab::Games => {
            kit::section(ui, icons::GAME_CONTROLLER, "Your games");
            card(ui, |ui| {
                ui.add(
                    egui::Label::new(kit::muted(
                        ui,
                        "Auto-record starts when one of these opens. Every recording, manual \
                         ones too, is named after the game and leaves out the time you alt-tab \
                         away from it. Find a game's process name in Task Manager (Details tab, \
                         Name column) while it is running.",
                    ))
                    .wrap(),
                );
                ui.add_space(8.0);
                your_games_list(ui, app, base);
            });
        }

        SettingsTab::Recording => {
            kit::section(ui, icons::RECORD, "Recording");
            card(ui, |ui| {
                kit::setting_row(
                    ui,
                    "Time between samples",
                    "How often heatlog reads the sensors while recording.",
                    s.interval_secs != base.interval_secs,
                    120.0,
                    |ui| {
                        ui.add(
                            egui::DragValue::new(&mut s.interval_secs)
                                .range(1..=60)
                                .suffix(" s"),
                        );
                    },
                );
                kit::row_rule(ui);
                kit::setting_row(
                    ui,
                    "Record FPS, 1% lows and stutters",
                    "Through Intel's PresentMon, which watches the events Windows already \
                     reports about each frame. It never touches the game's process and draws no \
                     overlay. Needs heatlog running as administrator; the first time, heatlog \
                     downloads PresentMon (MIT licence) from Intel's GitHub release and checks \
                     it against a fixed checksum.",
                    s.record_fps != base.record_fps,
                    60.0,
                    |ui| switch(ui, &mut s.record_fps),
                );
                if let Some(error) = app.info.as_ref().and_then(|i| i.fps_error.as_ref()) {
                    ui.label(
                        RichText::new(format!("Download failed: {error}")).color(pal(ui).amber),
                    );
                }
            });
        }

        SettingsTab::Sensors => {
            kit::section(ui, icons::THERMOMETER_SIMPLE, "CPU temperature");
            card(ui, |ui| {
                let reading = match app.info.as_ref().and_then(|i| i.cpu_temp_source) {
                    Some(source) => format!("Reading from {source}."),
                    // app.info, not starting(app): app.settings is borrowed.
                    None => match app.info.as_ref().and_then(|i| i.avail.starting) {
                        Some(source) => format!("{}.", waiting_for(source)),
                        None => "No source found.".to_string(),
                    },
                };
                kit::setting_row(
                    ui,
                    "Read it from",
                    &format!(
                        "{reading} A named source is the only one heatlog tries, so it stays \
                         silent rather than quietly using another one."
                    ),
                    !s.temp_source.eq_ignore_ascii_case(&base.temp_source),
                    140.0,
                    |ui| {
                        if kit::outline_button(ui, "Open setup").clicked() {
                            nav = Some(Nav::Page(Page::TempSetup));
                        }
                    },
                );
                ui.add_space(4.0);
                for (value, label) in [
                    ("auto", "Whichever works best"),
                    ("pawnio", "PawnIO (needs heatlog as administrator)"),
                    ("librehardwaremonitor", "LibreHardwareMonitor"),
                    ("hwinfo", "HWiNFO"),
                ] {
                    let picked = s.temp_source.eq_ignore_ascii_case(value);
                    if ui.radio(picked, label).clicked() && !picked {
                        s.temp_source = value.to_string();
                    }
                }
            });
            ui.add_space(GAP + 8.0);

            kit::section(ui, icons::SHIELD_CHECK, "Administrator rights");
            card(ui, |ui| {
                let elevated = app
                    .info
                    .as_ref()
                    .map_or_else(heatlog::elevate::is_elevated, |i| i.caps.elevated);
                let mut restart = false;
                kit::setting_row(
                    ui,
                    match elevated {
                        true => "Running as administrator",
                        false => "Running normally",
                    },
                    match elevated {
                        true => "heatlog can read the CPU's own temperature through PawnIO.",
                        false => {
                            "PawnIO's driver only answers programs with administrator \
                                  rights, so CPU temperature comes from LibreHardwareMonitor or \
                                  HWiNFO instead. \"Always start as administrator\" is under \
                                  General."
                        }
                    },
                    false,
                    if elevated { 0.0 } else { 220.0 },
                    |ui| {
                        if !elevated {
                            ui.add_enabled_ui(app.recording.is_none(), |ui| {
                                restart = kit::outline_button(ui, "Restart as administrator")
                                    .on_disabled_hover_text("Not while a recording is running")
                                    .clicked();
                            });
                        }
                    },
                );
                if restart {
                    app.restart_as_admin();
                }
            });
            ui.add_space(GAP + 8.0);

            kit::section(ui, icons::SHIELD_WARNING, "PawnIO driver safety");
            let s = &mut app.settings;
            card(ui, |ui| {
                kit::setting_row(
                    ui,
                    "Check the PawnIO driver before using it",
                    "Before using PawnIO, heatlog asks Windows whether the driver loaded at all, \
                     looks for published advisories naming it, and checks heatlog's own list of \
                     versions to avoid. Anything wrong, unknown or unreachable means heatlog \
                     falls back to LibreHardwareMonitor or HWiNFO. Off means heatlog never uses \
                     PawnIO at all.",
                    s.pawnio_safety_check != base.pawnio_safety_check,
                    60.0,
                    |ui| switch(ui, &mut s.pawnio_safety_check),
                );
                kit::row_rule(ui);
                let enabled = s.pawnio_safety_check;
                kit::setting_row(
                    ui,
                    "Keep using PawnIO if heatlog stops being updated",
                    "Otherwise heatlog stops using the driver if heatlog itself has had no \
                     release for over a year: an app nobody maintains cannot promise a kernel \
                     driver is still safe.",
                    s.pawnio_if_heatlog_unmaintained != base.pawnio_if_heatlog_unmaintained,
                    60.0,
                    |ui| {
                        kit::toggle(ui, &mut s.pawnio_if_heatlog_unmaintained, enabled);
                    },
                );
            });
        }

        SettingsTab::Updates => {
            kit::section(ui, icons::DOWNLOAD_SIMPLE, "Updates");
            card(ui, |ui| {
                kit::setting_row(
                    ui,
                    "Check for updates on start-up",
                    "Asks GitHub for a newer heatlog. The only internet request heatlog makes.",
                    s.check_updates != base.check_updates,
                    60.0,
                    |ui| switch(ui, &mut s.check_updates),
                );
                kit::row_rule(ui);
                kit::setting_row(
                    ui,
                    "Include pre-releases",
                    "Early versions, less tested.",
                    s.include_prereleases != base.include_prereleases,
                    60.0,
                    |ui| switch(ui, &mut s.include_prereleases),
                );
                kit::row_rule(ui);
                // A row like the others, so it gets their padding.
                kit::setting_row(ui, "This version", "", false, 160.0, |ui| {
                    ui.label(
                        RichText::new(heatlog::update::current_version())
                            .font(font::mono(14.0))
                            .color(pal(ui).muted),
                    );
                });
            });
        }

        SettingsTab::Privacy => {
            kit::section(ui, icons::HARD_DRIVES, "Storage");
            let used = app.recordings.bytes;
            let count = app.recordings.rows.len();
            card(ui, |ui| {
                let mut enabled = s.delete_after_days > 0;
                kit::setting_row(
                    ui,
                    "Auto-delete old recordings",
                    &format!(
                        "{count} recordings, {:.1} MB on disk. Deleted recordings go to the \
                         Recycle Bin.",
                        used as f64 / (1024.0 * 1024.0)
                    ),
                    s.delete_after_days != base.delete_after_days,
                    220.0,
                    |ui| {
                        if kit::toggle(ui, &mut enabled, true).changed() {
                            s.delete_after_days = if enabled { 30 } else { 0 };
                        }
                        if enabled {
                            ui.add(
                                egui::DragValue::new(&mut s.delete_after_days)
                                    .range(1..=365)
                                    .prefix("after ")
                                    .suffix(" days"),
                            );
                        }
                    },
                );
            });
            ui.add_space(GAP + 8.0);
            kit::section(ui, icons::MAGNIFYING_GLASS, "Slowdown causes");
            card(ui, |ui| {
                kit::setting_row(
                    ui,
                    "Record which programs were busy",
                    "Lets reports suggest what caused a slowdown, for example a browser using \
                     the processor while a game stuttered. Program names stay in the recording \
                     files on this PC and are sent nowhere. Off records hardware readings only.",
                    s.record_processes != base.record_processes,
                    60.0,
                    |ui| switch(ui, &mut s.record_processes),
                );
            });
        }
    }
    ui.add_space(GAP + 8.0);
    config_footer(ui);
    nav
}

/// Where the settings live, with a button to open the folder.
fn config_footer(ui: &mut egui::Ui) {
    let p = pal(ui);
    let path = heatlog::config::config_path().ok();
    egui::Frame::none()
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .rounding(theme::CARD_ROUNDING)
        .inner_margin(egui::Margin::symmetric(20.0, 14.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(icons::FOLDER).color(p.muted));
                ui.label(kit::muted(ui, "Settings are saved in"));
                ui.label(
                    RichText::new(r"%APPDATA%\heatlog\config.toml")
                        .font(font::mono(13.0))
                        .color(p.text),
                );
                if let Some(dir) = path.as_ref().and_then(|p| p.parent()) {
                    // Right-aligned when it fits on the line, else wrapped below.
                    let open = |ui: &mut egui::Ui| kit::outline_button(ui, "Open folder").clicked();
                    let clicked = match kit::room_left(ui) >= 140.0 {
                        true => {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), open)
                                .inner
                        }
                        false => open(ui),
                    };
                    if clicked {
                        heatlog::shell::open(dir);
                    }
                }
            });
        });
}

/// The width a Your games picker takes for its label alone.
const PICKER_MIN: f32 = 340.0;

/// The Your games list: one editable line per game, a line to type a new
/// one, and the two pickers.
fn your_games_list(ui: &mut egui::Ui, app: &mut App, base: &crate::SettingsDraft) {
    // Narrower than FIELD_W when the window is: two fixed-width pickers
    // side by side pushed the whole tab past the window's edge.
    let width = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    // Room for the Add button and the field's own 12 pt margins.
    let field_w = (width - 100.0 - gap).clamp(160.0, FIELD_W);
    // A picker is never narrower than its label (about 330 pt), so they
    // sit side by side only when two of those fit, else one under the other.
    let pickers_in_a_row = width >= 2.0 * PICKER_MIN + gap;
    let picker_w = match pickers_in_a_row {
        true => ((width - gap) / 2.0).min(FIELD_W),
        false => width.min(FIELD_W),
    };
    let mut remove = None;
    for (i, game) in app.settings.games.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let r = kit::text_field(ui, game, "", field_w);
            kit::changed_dot(ui, r.rect, base.games.get(i) != Some(game));
            if kit::outline_button(ui, icons::TRASH)
                .on_hover_text("Take it off the list")
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        app.settings.games.remove(i);
    }
    ui.horizontal(|ui| {
        let hint = kit::text_field(ui, &mut app.settings.new_game, "RainbowSix.exe", field_w);
        let submitted = hint.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (kit::outline_button(ui, "Add").clicked() || submitted)
            && !app.settings.new_game.trim().is_empty()
        {
            let name = app.settings.new_game.trim().to_string();
            app.settings.games.push(name);
            app.settings.new_game.clear();
        }
    });
    let mut picked = None;
    let layout = match pickers_in_a_row {
        true => egui::Layout::left_to_right(egui::Align::Center),
        false => egui::Layout::top_down(egui::Align::Min),
    };
    ui.with_layout(layout, |ui| {
        let listed = |exe: &str| {
            app.settings
                .games
                .iter()
                .any(|g| g.eq_ignore_ascii_case(exe))
        };
        kit::dropdown(
            ui,
            &format!(
                "{}  Choose a game from your library...",
                icons::GAME_CONTROLLER
            ),
            picker_w,
            |ui| {
                if !app.library.loaded {
                    app.library.load_once(ui.ctx());
                    ui.label(kit::muted(ui, "Looking for games..."));
                    return;
                }
                let choices: Vec<_> = app
                    .library
                    .games
                    .iter()
                    .filter_map(|g| Some((g.name.as_str(), g.exe.as_deref()?)))
                    .filter(|(_, exe)| !listed(exe))
                    .collect();
                if choices.is_empty() {
                    ui.label(kit::muted(
                        ui,
                        "Every game the Library knows is listed already.",
                    ));
                }
                for (name, exe) in choices {
                    let text = format!("{name}  ({exe})");
                    let icon = app.library.icons.get(name);
                    if picker_item(ui, icon, icons::GAME_CONTROLLER, &text).clicked() {
                        picked = Some(exe.to_string());
                        ui.close_menu();
                    }
                }
            },
        );
        let menu = kit::dropdown(
            ui,
            &format!("{}  Choose a running program...", icons::APP_WINDOW),
            picker_w,
            |ui| {
                let ctx = ui.ctx().clone();
                let running = app.running_windows.get_or_insert_with(|| {
                    heatlog::sensors::focus::running_windows()
                        .into_iter()
                        .map(|(exe, window)| {
                            let window = windows::Win32::Foundation::HWND(window as *mut _);
                            let icon = crate::exe_icon::of_window(window)
                                .map(|px| crate::library::texture(&ctx, &exe, px));
                            (exe, icon)
                        })
                        .collect()
                });
                let choices: Vec<_> = running.iter().filter(|(exe, _)| !listed(exe)).collect();
                if choices.is_empty() {
                    ui.label(kit::muted(ui, "Start the game, then look here again."));
                }
                for (exe, icon) in choices {
                    if picker_item(ui, icon.as_ref(), icons::APP_WINDOW, exe).clicked() {
                        picked = Some(exe.clone());
                        ui.close_menu();
                    }
                }
            },
        );
        // Read again each time the menu opens, not every frame.
        if menu.inner.is_none() {
            app.running_windows = None;
        }
    });
    if let Some(exe) = picked {
        app.settings.games.push(exe);
    }
}

/// Width of the Your games text boxes and pickers.
const FIELD_W: f32 = 320.0;

/// One choice in a game picker: the program's icon, or `glyph` in the same
/// space when it has none, then its name.
fn picker_item(
    ui: &mut egui::Ui,
    icon: Option<&egui::TextureHandle>,
    glyph: &str,
    text: &str,
) -> egui::Response {
    match icon {
        Some(t) => ui.add(egui::Button::image_and_text(
            egui::Image::new(t).fit_to_exact_size(egui::vec2(16.0, 16.0)),
            text,
        )),
        None => ui.button(format!("{glyph}  {text}")),
    }
}

#[cfg(test)]
mod tests {
    use super::SettingsTab;
    use crate::SettingsDraft;

    #[test]
    fn every_setting_marks_exactly_one_settings_tab() {
        let saved = SettingsDraft::from(&heatlog::config::Config::default());
        let edits: [fn(&mut SettingsDraft); 12] = [
            |d| d.games.push("x.exe".into()),
            |d| d.interval_secs += 1,
            |d| d.check_updates ^= true,
            |d| d.include_prereleases ^= true,
            |d| d.delete_after_days += 1,
            |d| d.record_processes ^= true,
            |d| d.temp_source = "hwinfo".into(),
            |d| d.pawnio_safety_check ^= true,
            |d| d.pawnio_if_heatlog_unmaintained ^= true,
            |d| d.record_fps ^= true,
            |d| d.heat_alerts ^= true,
            |d| {
                d.on_close = match d.on_close {
                    heatlog::config::OnClose::Exit => heatlog::config::OnClose::Tray,
                    _ => heatlog::config::OnClose::Exit,
                }
            },
        ];
        for (i, edit) in edits.iter().enumerate() {
            let mut now = saved.clone();
            edit(&mut now);
            assert!(now != saved, "edit {i} changed nothing");
            let marked = SettingsTab::ALL
                .iter()
                .filter(|(t, _, _)| t.changed(&now, &saved))
                .count();
            assert_eq!(marked, 1, "edit {i} marks {marked} tabs");
        }
    }
}
