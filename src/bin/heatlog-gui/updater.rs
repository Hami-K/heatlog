//! Updating heatlog from inside heatlog: no installer, no setup screen.
//! The new program files are downloaded, checked against the release's
//! published checksums and swapped in place, and the user is offered a
//! restart. Also the "what's new" dialog shown once afterwards.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use eframe::egui::{self, Color32, RichText};
use heatlog::update::{self, Available, Progress};

use crate::theme::{font, pal};

const RELEASES_PAGE: &str = "https://github.com/Hami-K/heatlog/releases";

pub enum Phase {
    Downloading {
        got: u64,
        total: u64,
    },
    Installing,
    /// With the installer to run, for a release that renames heatlog's
    /// files (v0.6.0 on).
    Installed(Option<update::Setup>),
    Failed(String),
}

/// What the user can ask of the dialog.
pub enum Action {
    Nothing,
    Close,
    Restart,
}

pub struct Install {
    version: String,
    phase: Phase,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Phase>,
}

/// Starts the download on a thread of its own; the UI only watches.
pub fn start(available: &Available, ctx: &egui::Context) -> Install {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let version = available.version.clone();
    let flag = Arc::clone(&cancel);
    // Cloned because the thread outlives this call; an Available is three
    // short strings and a handful of asset names.
    let available = available.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let send = |phase| {
            let _ = tx.send(phase);
            ctx.request_repaint();
        };
        let result =
            update::install_in_place(
                &available,
                update::Role::App,
                &flag,
                |progress| match progress {
                    Progress::Downloading { got, total } => send(Phase::Downloading { got, total }),
                    Progress::Installing => send(Phase::Installing),
                },
            );
        send(match result {
            Ok(update::Done::Replaced) => Phase::Installed(None),
            Ok(update::Done::Setup(setup)) => Phase::Installed(Some(setup)),
            Err(e) => Phase::Failed(format!("{e:#}")),
        });
    });
    Install {
        version,
        phase: Phase::Downloading { got: 0, total: 0 },
        cancel,
        rx,
    }
}

impl Install {
    pub fn drain(&mut self) {
        while let Ok(phase) = self.rx.try_recv() {
            self.phase = phase;
        }
    }

    /// True while heatlog's own files are being fetched or replaced, which
    /// is no time to start a recording.
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Downloading { .. } | Phase::Installing)
    }

    pub fn installed(&self) -> bool {
        matches!(self.phase, Phase::Installed(_))
    }

    /// The installer to run instead of restarting, if this update has one.
    pub fn take_setup(&mut self) -> Option<update::Setup> {
        match &mut self.phase {
            Phase::Installed(setup) => setup.take(),
            _ => None,
        }
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// The update dialog, in heatlog's own theme.
pub fn dialog(ctx: &egui::Context, install: &mut Install) -> Action {
    dim(ctx, "update-dim");
    let mut action = Action::Nothing;
    egui::Window::new("update")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_width(420.0)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            match &install.phase {
                Phase::Downloading { got, total } => {
                    ui.label(
                        RichText::new(format!("Downloading heatlog {}", install.version))
                            .font(font::heading(18.0)),
                    );
                    ui.add_space(8.0);
                    let frac = if *total > 0 {
                        *got as f32 / *total as f32
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .fill(pal(ui).accent)
                            .desired_height(10.0),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(if *total > 0 {
                            format!("{} of {} from GitHub", mb(*got), mb(*total))
                        } else {
                            "Starting...".to_string()
                        })
                        .weak(),
                    );
                    ui.add_space(10.0);
                    if ui.button("Cancel").clicked() {
                        install.cancel.store(true, Ordering::SeqCst);
                    }
                }
                Phase::Installing => {
                    ui.label(
                        RichText::new(format!("Installing heatlog {}", install.version))
                            .font(font::heading(18.0)),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::ProgressBar::new(1.0)
                            .fill(pal(ui).accent)
                            .desired_height(10.0),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new("Replacing heatlog's files.").weak());
                }
                Phase::Installed(setup) => {
                    let setup = setup.is_some();
                    ui.label(
                        RichText::new(if setup {
                            "Update downloaded"
                        } else {
                            "Update installed"
                        })
                        .color(pal(ui).green)
                        .font(font::heading(18.0)),
                    );
                    ui.add_space(6.0);
                    ui.label(match setup {
                        true => format!(
                            "heatlog {} renames heatlog's files, so its installer does the rest. \
                             heatlog closes while it runs.",
                            install.version
                        ),
                        false => {
                            format!("heatlog {} is ready. Restart to finish.", install.version)
                        }
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let label = if setup {
                            "Install now"
                        } else {
                            "Restart heatlog"
                        };
                        if ui.button(label).clicked() {
                            action = Action::Restart;
                        }
                        if ui.button("Later").clicked() {
                            action = Action::Close;
                        }
                    });
                }
                Phase::Failed(reason) => {
                    let cancelled = reason.contains("cancelled");
                    ui.label(
                        RichText::new(if cancelled {
                            "Update cancelled"
                        } else {
                            "Update failed"
                        })
                        .color(pal(ui).accent)
                        .strong()
                        .size(16.0),
                    );
                    ui.add_space(6.0);
                    ui.label(format!(
                        "heatlog is still version {}, and still works.",
                        update::current_version()
                    ));
                    if !cancelled {
                        ui.add_space(4.0);
                        ui.label(RichText::new(reason).weak().small());
                    }
                    ui.add_space(10.0);
                    if ui.button("Close").clicked() {
                        action = Action::Close;
                    }
                }
            }
            ui.add_space(4.0);
        });
    action
}

/// Everything that changed since the version the user was on.
pub struct WhatsNew {
    pub from: String,
    pub notes: Vec<(String, String)>,
}

/// Fetches the notes off the UI thread. An empty list (offline, say) still
/// gets a dialog, just a shorter one.
pub fn spawn_notes(from: &str, ctx: &egui::Context) -> Receiver<Vec<(String, String)>> {
    let (tx, rx) = mpsc::channel();
    let from = from.to_string();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(update::notes_since(&from).unwrap_or_default());
        ctx.request_repaint();
    });
    rx
}

/// Shown once, on the first start after an update actually installed.
/// Returns true when the user dismisses it.
/// One run of text in a line of release notes.
#[derive(Debug, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Bold(String),
    Code(String),
    Link { text: String, url: String },
}

/// One line of release notes, already classified.
#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    Heading(Vec<Span>),
    Bullet(Vec<Span>),
    Para(Vec<Span>),
    Gap,
}

/// Turns GitHub's Markdown into something that can be drawn.
///
/// Release notes are written by this project, so this handles the few
/// shapes they use - headings, bullets, bold, inline code and links -
/// rather than pretending to be a Markdown implementation. Anything it
/// does not recognise is shown as the plain text it is, which is still
/// readable; the old dialog printed the asterisks and dashes raw.
pub fn parse_notes(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    for line in markdown.lines() {
        let line = line.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            // Never start with a gap, and never two in a row.
            if matches!(blocks.last(), Some(Block::Gap) | None) {
                continue;
            }
            blocks.push(Block::Gap);
        } else if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(Block::Heading(spans(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(Block::Heading(spans(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(Block::Heading(spans(rest)));
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(Block::Bullet(spans(rest)));
        } else {
            blocks.push(Block::Para(spans(trimmed)));
        }
    }
    while matches!(blocks.last(), Some(Block::Gap)) {
        blocks.pop();
    }
    blocks
}

/// Splits one line into bold, code, link and plain runs.
fn spans(line: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        let taken = if let Some(span) = take_wrapped(rest, "**", Span::Bold) {
            Some(span)
        } else if let Some(span) = take_wrapped(rest, "`", Span::Code) {
            Some(span)
        } else {
            take_link(rest)
        };
        match taken {
            Some((span, left)) => {
                if !plain.is_empty() {
                    spans.push(Span::Text(std::mem::take(&mut plain)));
                }
                spans.push(span);
                rest = left;
            }
            None => {
                // Not a marker here: keep the character and move on, so
                // a stray asterisk is shown rather than swallowed.
                let mut chars = rest.chars();
                if let Some(c) = chars.next() {
                    plain.push(c);
                }
                rest = chars.as_str();
            }
        }
    }
    if !plain.is_empty() {
        spans.push(Span::Text(plain));
    }
    spans
}

/// `**bold**` or `` `code` ``: text between two identical markers.
fn take_wrapped<'a>(
    rest: &'a str,
    marker: &str,
    make: fn(String) -> Span,
) -> Option<(Span, &'a str)> {
    let after = rest.strip_prefix(marker)?;
    let end = after.find(marker)?;
    if end == 0 {
        return None;
    }
    Some((make(after[..end].to_string()), &after[end + marker.len()..]))
}

/// `[text](url)`.
fn take_link(rest: &str) -> Option<(Span, &str)> {
    let after = rest.strip_prefix('[')?;
    let close = after.find("](")?;
    let tail = &after[close + 2..];
    let end = tail.find(')')?;
    Some((
        Span::Link {
            text: after[..close].to_string(),
            url: tail[..end].to_string(),
        },
        &tail[end + 1..],
    ))
}

/// The notes as the app should show them: without the paragraph telling
/// the reader to download and run the installer. They are reading this
/// *because* the update already installed itself.
fn notes_for_app(markdown: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = parse_notes(markdown)
        .into_iter()
        .filter(|block| match block {
            Block::Para(spans) | Block::Bullet(spans) => !is_install_advice(spans),
            _ => true,
        })
        .collect();
    // Dropping the first paragraph can leave the notes starting with a
    // blank.
    while matches!(blocks.first(), Some(Block::Gap)) {
        blocks.remove(0);
    }
    blocks
}

fn is_install_advice(spans: &[Span]) -> bool {
    let text = plain_text(spans).to_ascii_lowercase();
    text.contains("heatlog-setup.exe") || text.contains("update prompt inside the app")
}

fn plain_text(spans: &[Span]) -> String {
    spans
        .iter()
        .map(|span| match span {
            Span::Text(t) | Span::Bold(t) | Span::Code(t) => t.as_str(),
            Span::Link { text, .. } => text.as_str(),
        })
        .collect()
}

/// Draws one parsed line.
fn draw_block(ui: &mut egui::Ui, block: &Block) {
    match block {
        Block::Gap => ui.add_space(8.0),
        Block::Heading(spans) => {
            ui.add_space(8.0);
            draw_line(ui, spans, 17.0, true, 0.0);
        }
        Block::Bullet(spans) => draw_line(ui, spans, 15.0, false, 14.0),
        Block::Para(spans) => draw_line(ui, spans, 15.0, false, 0.0),
    }
}

fn draw_line(ui: &mut egui::Ui, spans: &[Span], size: f32, heading: bool, indent: f32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if indent > 0.0 {
            ui.add_space(indent);
            ui.label(RichText::new("•  ").size(size));
        }
        for span in spans {
            match span {
                Span::Text(text) => {
                    let text = RichText::new(text).size(size);
                    ui.label(if heading { text.strong() } else { text });
                }
                Span::Bold(text) => {
                    ui.label(RichText::new(text).size(size).strong());
                }
                Span::Code(text) => {
                    ui.label(RichText::new(text).size(size - 1.0).monospace());
                }
                Span::Link { text, url } => {
                    ui.hyperlink_to(RichText::new(text).size(size), url);
                }
            }
        }
    });
}

pub fn whats_new_dialog(ctx: &egui::Context, whats_new: &WhatsNew) -> bool {
    dim(ctx, "whats-new-dim");
    let mut dismissed = false;
    egui::Window::new("whats-new")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_width(720.0)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "What's new in heatlog {}",
                    update::current_version()
                ))
                .strong()
                .size(17.0),
            );
            ui.label(
                RichText::new(format!("You were on {}.", whats_new.from))
                    .weak()
                    .small(),
            );
            ui.add_space(8.0);
            // Half the window, never so tall that the title and the
            // buttons fall off the bottom - which is what a fixed height
            // did on a smaller window or a scaled display.
            let max_notes = (ctx.screen_rect().height() * 0.5).clamp(200.0, 560.0);
            // egui's default scrollbar floats and only appears on hover,
            // which makes a cut-off paragraph look like a bug rather
            // than like something to scroll.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .max_height(max_notes)
                .auto_shrink([false, true])
                // Always show the bar: the notes are usually taller than
                // the dialog, and a cut-off sentence with no scrollbar
                // reads like a bug.
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .show(ui, |ui| {
                    if whats_new.notes.is_empty() {
                        ui.label(
                            "heatlog updated successfully. The release notes could not be \
                             fetched - they are on GitHub.",
                        );
                    }
                    for (tag, body) in &whats_new.notes {
                        ui.label(
                            RichText::new(tag)
                                .font(font::heading(19.0))
                                .color(pal(ui).accent),
                        );
                        ui.add_space(4.0);
                        if body.is_empty() {
                            ui.label("No notes were written for this release.");
                        } else {
                            for block in notes_for_app(body) {
                                draw_block(ui, &block);
                            }
                        }
                        ui.add_space(14.0);
                    }
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Got it").clicked() {
                    dismissed = true;
                }
                if ui.link("View all release notes").clicked() {
                    crate::pages::open_url(RELEASES_PAGE);
                }
            });
            ui.add_space(4.0);
        });
    dismissed
}

/// Darkens the app behind a dialog, so it reads as one thing to deal with.
/// Painted above the panels but below windows, which egui draws last.
pub fn dim(ctx: &egui::Context, id: &str) {
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::PanelResizeLine,
        egui::Id::new(id),
    ))
    .rect_filled(ctx.screen_rect(), 0.0, Color32::from_black_alpha(150));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_are_read_as_text_not_printed_as_markdown() {
        let notes = "## Heading\n\n- A **bold** bullet\n- With `code` and [a link](https://x.y)\n\nPlain line.";
        let blocks = parse_notes(notes);

        assert_eq!(blocks.len(), 6, "{blocks:?}");
        assert!(matches!(blocks[0], Block::Heading(_)));
        assert!(matches!(blocks[1], Block::Gap));

        let Block::Bullet(spans) = &blocks[2] else {
            panic!("{:?}", blocks[2]);
        };
        assert_eq!(
            spans,
            &[
                Span::Text("A ".into()),
                Span::Bold("bold".into()),
                Span::Text(" bullet".into()),
            ]
        );

        let Block::Bullet(spans) = &blocks[3] else {
            panic!("{:?}", blocks[3]);
        };
        assert_eq!(spans[1], Span::Code("code".into()));
        assert_eq!(
            spans[3],
            Span::Link {
                text: "a link".into(),
                url: "https://x.y".into()
            }
        );
        assert!(matches!(blocks[5], Block::Para(_)));
    }

    #[test]
    fn the_download_instructions_are_left_on_the_download_page() {
        let notes = "Download heatlog-setup.exe below and run it. If you already have heatlog, \
                     use the update prompt inside the app.\n\n**A fix**\n\nIt is fixed.";
        let blocks = notes_for_app(notes);
        let text: Vec<String> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Para(spans) | Block::Bullet(spans) | Block::Heading(spans) => {
                    Some(plain_text(spans))
                }
                Block::Gap => None,
            })
            .collect();
        assert_eq!(text, vec!["A fix".to_string(), "It is fixed.".to_string()]);
        // The notes must not start with the blank the removal left.
        assert!(!matches!(blocks.first(), Some(Block::Gap)));
    }

    #[test]
    fn a_stray_marker_is_shown_rather_than_eaten() {
        // 2 * 3 is not the start of bold, and an unclosed backtick is
        // just a backtick.
        let blocks = parse_notes("2 * 3 = 6 and `unclosed");
        let Block::Para(spans) = &blocks[0] else {
            panic!("{blocks:?}");
        };
        assert_eq!(spans, &[Span::Text("2 * 3 = 6 and `unclosed".into())]);
    }
}
