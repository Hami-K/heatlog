//! Screenshots for the README and the website, taken from the app's own
//! frame so the edges are exact: no title bar, border or desktop. Built
//! only with `--features shots`, never shipped.
//!
//! `heatlog --shots <out dir> --appdata <dir>` runs heatlog against a
//! scratch settings folder (recordings in `<dir>\heatlog\sessions`), walks
//! through the pages below, saves one PNG each, then quits. `--set site`
//! takes the website's shots instead, from a real recording.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use eframe::egui;

use crate::pages::SettingsTab;
use crate::{compare, theme, view, App, Nav, Page};

enum Go {
    Page(Page),
    Open(&'static str),
    Compare(&'static str, &'static str),
    /// A session on its FPS chart with the frame-drop detective open at
    /// a second, scrolled down by the amount.
    Detective(&'static str, u64, f32),
    /// A session with its share card open.
    Share(&'static str),
    /// A recording's temperature chart, scrolled down by this many points.
    Chart(&'static str, f32),
    /// Anything else done to the app, then the page scrolled this far.
    Do(fn(&mut App), f32),
}

struct Step {
    file: &'static str,
    dark: bool,
    go: Go,
    /// Seconds to let the page settle; the first one fills the sparklines.
    settle: f32,
}

const STEPS: &[Step] = &[
    Step {
        file: "overview-dark",
        dark: true,
        go: Go::Page(Page::Overview),
        settle: 40.0,
    },
    Step {
        file: "overview-light",
        dark: false,
        go: Go::Page(Page::Overview),
        settle: 3.0,
    },
    Step {
        file: "recordings-light",
        dark: false,
        go: Go::Page(Page::Recordings),
        settle: 4.0,
    },
    Step {
        file: "report",
        dark: false,
        go: Go::Open("2026-12-05_22-15-19.jsonl"),
        settle: 4.0,
    },
    Step {
        file: "compare",
        dark: false,
        go: Go::Compare("2026-12-05_22-15-19.jsonl", "2026-12-06_20-39-16.jsonl"),
        settle: 4.0,
    },
];

const SITE_SCROLL: f32 = 700.0;

/// The website's report shots: the sample session with slowdowns,
/// scrolled down to its chart, in both themes.
const SITE_STEPS: &[Step] = &[
    Step {
        file: "report-dark",
        dark: true,
        go: Go::Chart("2026-12-05_22-15-19.jsonl", SITE_SCROLL),
        settle: 4.0,
    },
    Step {
        file: "report-light",
        dark: false,
        go: Go::Chart("2026-12-05_22-15-19.jsonl", SITE_SCROLL),
        settle: 4.0,
    },
];

/// The Settings save bar, the unsaved-changes question and "Saved":
/// `--set settings`.
const SETTINGS_STEPS: &[Step] = &[
    Step {
        file: "settings-edited",
        dark: true,
        go: Go::Do(
            |app| {
                app.go(Nav::Page(Page::Settings));
                app.settings_tab = crate::pages::SettingsTab::Recording;
                app.settings.record_fps = !app.settings.record_fps;
                app.settings.on_close = heatlog::config::OnClose::Tray;
            },
            0.0,
        ),
        settle: 2.0,
    },
    Step {
        file: "settings-leave",
        dark: false,
        go: Go::Do(|app| app.go(Nav::Page(Page::Overview)), 900.0),
        settle: 2.0,
    },
    Step {
        file: "settings-saved",
        dark: false,
        go: Go::Do(
            |app| {
                app.unsaved_ask = None;
                app.save_settings();
            },
            900.0,
        ),
        settle: 1.0,
    },
];

/// A recording with time alt-tabbed out of a game not in Your games:
/// `--set away`, over a session made for it.
const AWAY_STEPS: &[Step] = &[Step {
    file: "away",
    dark: true,
    go: Go::Chart("2026-12-07_21-00-00.jsonl", 900.0),
    settle: 4.0,
}];

/// The Library, a game's page and the Your games pickers: `--set library`,
/// over the games this PC really has.
const LIBRARY_STEPS: &[Step] = &[
    Step {
        file: "library-dark",
        dark: true,
        go: Go::Page(Page::Library),
        settle: 6.0,
    },
    Step {
        file: "library-light",
        dark: false,
        go: Go::Page(Page::Library),
        settle: 2.0,
    },
    Step {
        file: "library-game",
        dark: true,
        go: Go::Do(
            |app| app.library.open = Some("Tom Clancy's Rainbow Six Siege".into()),
            0.0,
        ),
        settle: 2.0,
    },
    Step {
        file: "library-settings",
        dark: true,
        go: Go::Do(
            |app| {
                app.go(Nav::Page(Page::Settings));
                app.settings_tab = crate::pages::SettingsTab::Games;
            },
            0.0,
        ),
        settle: 2.0,
    },
    Step {
        file: "library-hidden",
        dark: false,
        // In memory only: the scratch library.json is left as it was.
        go: Go::Do(
            |app| {
                app.go(Nav::Page(Page::Library));
                let game = app.library.games.remove(0);
                app.library.hidden.push(game);
            },
            700.0,
        ),
        settle: 2.0,
    },
];

/// The Optimise page as this PC's settings stand, and Check my PC:
/// `--set optimise`. Reads settings only; changes nothing.
const OPTIMISE_STEPS: &[Step] = &[
    Step {
        file: "optimise-dark",
        dark: true,
        go: Go::Page(Page::Optimise),
        settle: 4.0,
    },
    Step {
        file: "optimise-check",
        dark: false,
        go: Go::Do(|app| app.optimise.check_mine = true, 0.0),
        settle: 2.0,
    },
];

/// Every page and Settings tab, for checking layouts at one window size:
/// `--set pages --size 880x600` (or `max`), with `--light` for the light
/// theme, over the test fixtures.
const PAGE_STEPS: &[Step] = &[
    page("overview", Go::Page(Page::Overview)),
    page("cpu", Go::Page(Page::Cpu)),
    page("gpu", Go::Page(Page::Gpu)),
    page("memory", Go::Page(Page::Memory)),
    page("library", Go::Page(Page::Library)),
    page(
        "game",
        Go::Do(
            |app| {
                app.go(Nav::Page(Page::Library));
                app.library.open = app.library.games.first().map(|g| g.name.clone());
            },
            0.0,
        ),
    ),
    page("optimise", Go::Page(Page::Optimise)),
    page("recordings", Go::Page(Page::Recordings)),
    page("session", Go::Open("siege-hot-1.jsonl")),
    page("share", Go::Share("siege-hot-1.jsonl")),
    page("detective", Go::Detective("siege-hot-1.jsonl", 200, 1100.0)),
    page(
        "compare",
        Go::Compare("siege-hot-1.jsonl", "siege-cool.jsonl"),
    ),
    page("temp-setup", Go::Page(Page::TempSetup)),
    page("set-general", Go::Do(|a| tab(a, SettingsTab::General), 0.0)),
    page("set-games", Go::Do(|a| tab(a, SettingsTab::Games), 0.0)),
    page(
        "set-recording",
        Go::Do(|a| tab(a, SettingsTab::Recording), 0.0),
    ),
    page("set-sensors", Go::Do(|a| tab(a, SettingsTab::Sensors), 0.0)),
    page("set-updates", Go::Do(|a| tab(a, SettingsTab::Updates), 0.0)),
    page("set-privacy", Go::Do(|a| tab(a, SettingsTab::Privacy), 0.0)),
];

const fn page(file: &'static str, go: Go) -> Step {
    Step {
        file,
        dark: true,
        go,
        settle: 2.0,
    }
}

fn tab(app: &mut App, tab: SettingsTab) {
    app.go(Nav::Page(Page::Settings));
    app.settings_tab = tab;
}

struct Run {
    out: PathBuf,
    steps: &'static [Step],
    step: usize,
    entered: Option<Instant>,
    asked: bool,
    /// The window size to take the shots at: "880x600", or "max".
    size: Option<String>,
    /// Every shot in the light theme.
    light: bool,
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// Reads `--shots` and `--appdata`. Called first thing in `main`, before
/// anything reads the settings folder.
pub fn from_args() {
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    if let Some(dir) = value("--appdata") {
        std::env::set_var("APPDATA", dir);
    }
    if let Some(out) = value("--shots") {
        *RUN.lock().unwrap() = Some(Run {
            out: PathBuf::from(out),
            steps: match value("--set").as_deref() {
                Some("site") => SITE_STEPS,
                Some("settings") => SETTINGS_STEPS,
                Some("away") => AWAY_STEPS,
                Some("library") => LIBRARY_STEPS,
                Some("optimise") => OPTIMISE_STEPS,
                Some("pages") => PAGE_STEPS,
                _ => STEPS,
            },
            step: 0,
            entered: None,
            asked: false,
            size: value("--size"),
            light: args.iter().any(|a| a == "--light"),
        });
    }
}

/// Whether this run is taking screenshots.
pub fn active() -> bool {
    RUN.lock().unwrap().is_some()
}

/// Where the page's scroll should sit for the current step, if anywhere.
pub fn scroll() -> Option<f32> {
    let guard = RUN.lock().unwrap();
    let run = guard.as_ref()?;
    match run.steps.get(run.step)?.go {
        Go::Chart(_, y) | Go::Do(_, y) | Go::Detective(_, _, y) => Some(y),
        _ => None,
    }
}

pub fn tick(app: &mut App, ctx: &egui::Context) {
    let mut guard = RUN.lock().unwrap();
    let Some(run) = guard.as_mut() else { return };
    ctx.request_repaint();
    let Some(step) = run.steps.get(run.step) else {
        // Exit for real: a plain close now asks what to do, and waits.
        crate::tray::QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        return;
    };
    if run.step == 0 && run.entered.is_none() {
        use egui::ViewportCommand as V;
        match run.size.as_deref() {
            Some("max") => ctx.send_viewport_cmd(V::Maximized(true)),
            Some(size) => {
                let (w, h) = size.split_once('x').expect("--size WxH");
                let size = egui::vec2(w.parse().expect("width"), h.parse().expect("height"));
                ctx.send_viewport_cmd(V::InnerSize(size));
            }
            None => {}
        }
    }
    let entered = *run.entered.get_or_insert_with(|| {
        let choice = if step.dark && !run.light {
            theme::Choice::Dark
        } else {
            theme::Choice::Light
        };
        app.set_theme(ctx, choice);
        let sessions = heatlog::config::load_or_create()
            .and_then(|cfg| cfg.sessions_dir())
            .expect("a sessions folder");
        match &step.go {
            Go::Page(page) => app.go(Nav::Page(*page)),
            Go::Open(file) => app.go(Nav::Open(sessions.join(file))),
            Go::Chart(file, _) => {
                app.go(Nav::Open(sessions.join(file)));
                if let Some(v) = app.view.as_mut() {
                    v.tab = view::Tab::Temperature;
                }
            }
            Go::Detective(file, at, _) => {
                app.go(Nav::Open(sessions.join(file)));
                if let Some(v) = app.view.as_mut() {
                    v.tab = view::Tab::Fps;
                    view::detect(v, *at);
                }
            }
            Go::Share(file) => {
                app.go(Nav::Open(sessions.join(file)));
                if let Some(v) = app.view.as_mut() {
                    view::open_share(v);
                }
            }
            Go::Do(f, _) => f(app),
            Go::Compare(a, b) => {
                app.go(Nav::Page(Page::Recordings));
                app.comparison = Some(Box::new(
                    compare::load(&sessions.join(a), &sessions.join(b)).expect("two sessions"),
                ));
            }
        }
        Instant::now()
    });
    if entered.elapsed().as_secs_f32() < step.settle {
        return;
    }
    if !run.asked {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        run.asked = true;
        return;
    }
    let shot = ctx.input(|i| {
        i.raw.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });
    let Some(image) = shot else { return };
    let path = run.out.join(format!("{}.png", step.file));
    let [w, h] = image.size;
    let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    image::save_buffer(&path, &rgba, w as u32, h as u32, image::ColorType::Rgba8)
        .expect("saving a screenshot");
    run.step += 1;
    run.entered = None;
    run.asked = false;
}
