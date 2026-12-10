//! What clicking the window's X does: ask, keep running in the
//! notification area, or exit. Asking offers to remember the answer, and
//! says where in Settings it can be changed back.

use eframe::egui::{self, RichText};
use heatlog::config::OnClose;

use crate::theme::{font, pal};

/// The open dialog.
pub struct Ask {
    remember: bool,
    /// "Exit" is already the remembered choice and a recording is
    /// running: only confirm that it may stop.
    exit_only: bool,
}

impl Ask {
    pub fn new(exit_only: bool) -> Self {
        Self {
            remember: false,
            exit_only,
        }
    }
}

pub enum Choice {
    /// Still open.
    Nothing,
    Cancel,
    /// Exit or the tray, and whether to remember it.
    Pick(OnClose, bool),
}

pub fn dialog(ctx: &egui::Context, ask: &mut Ask, recording: bool) -> Choice {
    crate::updater::dim(ctx, "close-dim");
    let mut choice = Choice::Nothing;
    egui::Window::new("close")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([420.0, 0.0])
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if ask.exit_only {
                    "Stop recording and exit?"
                } else {
                    "Close heatlog?"
                })
                .font(font::heading(18.0)),
            );
            ui.add_space(8.0);
            if recording {
                ui.label(
                    RichText::new("A recording is running. Exit stops it and saves it.")
                        .color(pal(ui).amber),
                );
                ui.add_space(4.0);
            }
            if !ask.exit_only {
                ui.label(
                    RichText::new(
                        "Minimise to tray keeps heatlog running next to the clock, where \
                         auto-record and heat alerts carry on.",
                    )
                    .weak(),
                );
                ui.add_space(10.0);
                ui.checkbox(&mut ask.remember, "Remember my choice");
                ui.label(
                    RichText::new(
                        "You can change it later in Settings, under When I close heatlog.",
                    )
                    .weak()
                    .small(),
                );
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Exit").clicked() {
                    choice = Choice::Pick(OnClose::Exit, ask.remember);
                }
                if !ask.exit_only && ui.button("Minimise to tray").clicked() {
                    choice = Choice::Pick(OnClose::Tray, ask.remember);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    choice = Choice::Cancel;
                }
            });
        });
    choice
}

/// What to do with unsaved settings before leaving the page or closing.
pub enum Unsaved {
    Nothing,
    Save,
    Discard,
    Cancel,
}

pub fn unsaved(ctx: &egui::Context) -> Unsaved {
    crate::updater::dim(ctx, "unsaved-dim");
    let mut choice = Unsaved::Nothing;
    egui::Window::new("unsaved")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([420.0, 0.0])
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.label(RichText::new("Save your settings?").font(font::heading(18.0)));
            ui.add_space(8.0);
            ui.label(RichText::new("Some settings were changed but not saved.").weak());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let save = egui::Button::new(RichText::new("Save").color(egui::Color32::WHITE))
                    .fill(pal(ui).record);
                if ui.add(save).clicked() {
                    choice = Unsaved::Save;
                }
                if ui.button("Discard").clicked() {
                    choice = Unsaved::Discard;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    choice = Unsaved::Cancel;
                }
            });
        });
    choice
}
