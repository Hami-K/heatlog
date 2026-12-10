//! Screenshots for the README and the website, taken from the app's own
//! frame so the edges are exact: no title bar, border or desktop. Built
//! only with `--features shots`, never shipped.
//!
//! `heatlog-gui --shots <out dir> --appdata <dir>` runs heatlog against a
//! scratch settings folder (recordings in `<dir>\heatlog\sessions`), walks
//! through the pages below, saves one PNG each, then quits.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use eframe::egui;

use crate::{compare, theme, App, Nav, Page};

enum Go {
    Page(Page),
    Open(&'static str),
    Compare(&'static str, &'static str),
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

struct Run {
    out: PathBuf,
    step: usize,
    entered: Option<Instant>,
    asked: bool,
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
            step: 0,
            entered: None,
            asked: false,
        });
    }
}

pub fn tick(app: &mut App, ctx: &egui::Context) {
    let mut guard = RUN.lock().unwrap();
    let Some(run) = guard.as_mut() else { return };
    ctx.request_repaint();
    let Some(step) = STEPS.get(run.step) else {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        return;
    };
    let entered = *run.entered.get_or_insert_with(|| {
        let choice = if step.dark {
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
