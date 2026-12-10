//! The start-up screen: the flame scales in, sweeps left as the wordmark
//! fades in, then the real start-up steps tick off under an activity bar
//! with no made-up percentage. It stays at least 1.9 s, longer only while
//! a step heatlog cannot start without is still running, and never waits
//! on the update check: that one carries on in the background.
//!
//! It draws only while something moves. Once the intro and the bar have
//! stopped, the next repaint is the one that closes it.

use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, TextureHandle};

use crate::theme::{font, hex};

pub const SIZE: egui::Vec2 = vec2(560.0, 340.0);
const MIN_ON_SCREEN: f32 = 1.9;
/// When the intro has finished drawing: the steps' fade-up ends here.
const INTRO_END: f32 = 2.4;
/// The update check is waited for this long at most.
const UPDATE_PATIENCE: f32 = 3.0;
const FADE_OUT: f32 = 0.2;

#[derive(Clone, PartialEq)]
pub enum Step {
    Running,
    Done,
    /// Not done on purpose, e.g. update checks switched off.
    Skipped,
    /// Went wrong; start-up carries on. A short reason.
    Failed(String),
}

pub struct Splash {
    start: Instant,
    still: bool,
    flame: TextureHandle,
    word: TextureHandle,
    pub settings: Step,
    pub sensors: Step,
    /// What was found, e.g. "PawnIO, NVIDIA, Windows".
    pub sensors_found: String,
    pub updates: Step,
    closing: Option<Instant>,
}

/// Colours from the storyboard; the light theme keeps the app's own.
struct Colours {
    bg: Color32,
    border: Color32,
    flame: Color32,
    word: Color32,
    text: Color32,
    muted: Color32,
    done: Color32,
    amber: Color32,
    track: Color32,
}

fn colours(dark: bool) -> Colours {
    if dark {
        Colours {
            bg: hex(0x140F0D),
            border: hex(0x2E2622),
            flame: hex(0xF07040),
            word: hex(0xF1E9E1),
            text: hex(0xF3EDE8),
            muted: hex(0xAFA39B),
            done: hex(0x5BBF84),
            amber: hex(0xF2A33A),
            track: hex(0x2A2320),
        }
    } else {
        let p = &crate::theme::LIGHT;
        Colours {
            bg: hex(0xF5F1EB),
            border: p.border,
            flame: p.accent,
            word: hex(0x1E1916),
            text: hex(0x1E1916),
            muted: p.muted,
            done: p.green,
            amber: p.amber,
            track: p.track,
        }
    }
}

fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> TextureHandle {
    let icon = eframe::icon_data::from_png_bytes(png).unwrap_or_default();
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    // Mipmaps: drawn several times smaller than the artwork, plain
    // linear filtering skips pixels and leaves jagged edges.
    let options = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    ctx.load_texture(name, image, options)
}

impl Splash {
    pub fn new(ctx: &egui::Context, check_updates: bool) -> Self {
        Self {
            start: Instant::now(),
            still: reduced_motion(),
            // The logo's two layers, white, tinted when drawn.
            flame: texture(
                ctx,
                "splash-flame",
                include_bytes!("../../../assets/logo-flame.png"),
            ),
            word: texture(
                ctx,
                "splash-word",
                include_bytes!("../../../assets/logo-word.png"),
            ),
            // Read before the window opened.
            settings: Step::Done,
            sensors: Step::Running,
            sensors_found: String::new(),
            updates: if check_updates {
                Step::Running
            } else {
                Step::Skipped
            },
            closing: None,
        }
    }

    fn t(&self) -> f32 {
        self.start.elapsed().as_secs_f32()
    }

    /// Whether start-up is far enough along to show the main window.
    fn ready(&self) -> bool {
        let t = self.t();
        let floor = if self.still { MIN_ON_SCREEN } else { INTRO_END };
        self.settings != Step::Running
            && self.sensors != Step::Running
            && (self.updates != Step::Running || t >= UPDATE_PATIENCE)
            && t >= floor
    }

    /// Draws the splash. True once it has faded out and the main window
    /// should take over.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        if self.closing.is_none() && self.ready() {
            self.closing = Some(Instant::now());
        }
        let fade = match self.closing {
            Some(_) if self.still => return true,
            Some(at) => {
                let f = at.elapsed().as_secs_f32() / FADE_OUT;
                if f >= 1.0 {
                    return true;
                }
                1.0 - f
            }
            None => 1.0,
        };
        let c = colours(ctx.style().visuals.dark_mode);
        let t = if self.still { 10.0 } else { self.t() };
        let bar = self.running();

        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let painter = ui.painter();
                let full = ui.max_rect();
                painter.rect(
                    full.shrink(0.5),
                    16.0,
                    c.bg.gamma_multiply(fade),
                    egui::Stroke::new(1.0_f32, c.border.gamma_multiply(fade)),
                );
                self.logo(painter, full, &c, t, fade);
                self.steps(painter, full, &c, t, fade, bar);
                painter.text(
                    pos2(full.left() + 24.0, full.bottom() - 20.0),
                    Align2::LEFT_CENTER,
                    format!("v{}", heatlog::update::current_version()),
                    font::mono(11.0),
                    c.muted.gamma_multiply(fade),
                );
            });

        // Repaint only while something moves; otherwise wake for the
        // moment the splash may close.
        if self.closing.is_some() || (!self.still && (t < INTRO_END || bar)) {
            ctx.request_repaint();
        } else {
            let wait =
                (MIN_ON_SCREEN.max(if self.still { 0.0 } else { INTRO_END }) - self.t()).max(0.05);
            ctx.request_repaint_after(Duration::from_secs_f32(wait));
        }
        false
    }

    fn running(&self) -> bool {
        [&self.settings, &self.sensors, &self.updates]
            .iter()
            .any(|s| **s == Step::Running)
    }

    fn logo(&self, painter: &egui::Painter, full: Rect, c: &Colours, t: f32, fade: f32) {
        // Logo units (the SVG's viewBox) to points: the wordmark's glyphs,
        // 87 units tall, come out at 48.
        let s = 48.0 / 87.0;
        let flame_size = vec2(76.0, 94.0) * s;
        let word_size = vec2(347.0, 87.0) * s;
        let group = 458.0 * s;
        let centre_y = full.top() + 118.0;
        let left = full.center().x - group / 2.0;

        let flame_in = ease_out((t / 0.48).clamp(0.0, 1.0));
        let scale = if t < 0.48 {
            0.7 + (1.08 - 0.7) * flame_in
        } else {
            1.08 - 0.08 * ease_out(((t - 0.48) / 0.30).clamp(0.0, 1.0))
        };
        let sweep = bezier(0.22, 1.0, 0.36, 1.0, ((t - 1.08) / 0.72).clamp(0.0, 1.0));
        let flame_x = full.center().x + (left + flame_size.x / 2.0 - full.center().x) * sweep;
        let flame = Rect::from_center_size(pos2(flame_x, centre_y), flame_size * scale);
        painter.image(
            self.flame.id(),
            flame,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            c.flame.gamma_multiply(flame_in * fade),
        );

        let word_in = ease_out(((t - 1.32) / 0.72).clamp(0.0, 1.0));
        let word = Rect::from_min_size(
            pos2(
                left + 112.0 * s + 14.0 * (1.0 - word_in),
                centre_y - flame_size.y / 2.0 + (31.0 - 18.5) * s,
            ),
            word_size,
        );
        painter.image(
            self.word.id(),
            word,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            c.word.gamma_multiply(word_in * fade),
        );
    }

    fn steps(
        &self,
        painter: &egui::Painter,
        full: Rect,
        c: &Colours,
        t: f32,
        fade: f32,
        bar: bool,
    ) {
        let shown = ease_out(((t - 1.92) / 0.48).clamp(0.0, 1.0));
        if shown <= 0.0 {
            return;
        }
        let a = shown * fade;
        let x = full.center().x - 150.0;
        let mut y = full.top() + 196.0 + 6.0 * (1.0 - shown);
        let sensors = match (&self.sensors, self.sensors_found.is_empty()) {
            (Step::Running, _) | (_, true) => "Finding sensors".to_string(),
            _ => format!("Finding sensors: {}", self.sensors_found),
        };
        let rows: [(&str, &Step); 3] = [
            ("Loading settings", &self.settings),
            (sensors.as_str(), &self.sensors),
            ("Checking for updates", &self.updates),
        ];
        for (label, step) in rows {
            let (dot, text, note) = match step {
                Step::Done => (c.done, c.text, None),
                Step::Running if t >= UPDATE_PATIENCE => (
                    c.muted,
                    c.muted,
                    Some("continues in the background".to_string()),
                ),
                Step::Running => (c.muted, c.text, None),
                Step::Skipped => (c.muted, c.muted, Some("off".to_string())),
                Step::Failed(why) => (c.amber, c.text, Some(why.clone())),
            };
            let centre = pos2(x + 5.0, y);
            if *step == Step::Done {
                // A tick.
                let pts = [
                    centre + vec2(-4.0, 0.0),
                    centre + vec2(-1.0, 3.0),
                    centre + vec2(4.5, -3.5),
                ];
                painter.add(egui::Shape::line(
                    pts.to_vec(),
                    egui::Stroke::new(1.8_f32, dot.gamma_multiply(a)),
                ));
            } else {
                painter.circle_filled(centre, 3.5, dot.gamma_multiply(a));
            }
            let galley = painter.layout_no_wrap(label.to_string(), font::body(13.0), text);
            let width = galley.size().x;
            painter.galley(
                pos2(x + 18.0, y - galley.size().y / 2.0),
                galley,
                text.gamma_multiply(a),
            );
            if let Some(note) = note {
                painter.text(
                    pos2(x + 18.0 + width + 8.0, y),
                    Align2::LEFT_CENTER,
                    note,
                    font::body(13.0),
                    c.muted.gamma_multiply(a),
                );
            }
            y += 24.0;
        }
        if bar && !self.still {
            let track = Rect::from_min_size(pos2(x, y + 6.0), vec2(300.0, 3.0));
            painter.rect_filled(track, 1.5, c.track.gamma_multiply(a));
            let phase = (self.t() % 1.4) / 1.4;
            let seg = 0.4 * track.width();
            let from = track.left() - seg + (track.width() + seg) * phase;
            let segment = Rect::from_x_y_ranges(
                from.max(track.left())..=(from + seg).min(track.right()),
                track.y_range(),
            );
            painter.rect_filled(segment, 1.5, c.flame.gamma_multiply(a));
        }
    }
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// CSS's cubic-bezier(x1, y1, x2, y2) at progress `x`.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let at = |a: f32, b: f32, u: f32| {
        3.0 * a * u * (1.0 - u).powi(2) + 3.0 * b * u * u * (1.0 - u) + u.powi(3)
    };
    // Solve x(u) = x by bisection; 20 steps is far below a pixel.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if at(x1, x2, mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

/// Windows' "Animation effects" switch (Settings > Accessibility > Visual
/// effects). Off means show the finished layout straight away.
fn reduced_motion() -> bool {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut on = BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_curve_starts_fast_and_lands_softly() {
        assert!(bezier(0.22, 1.0, 0.36, 1.0, 0.0).abs() < 1e-3);
        assert!((bezier(0.22, 1.0, 0.36, 1.0, 1.0) - 1.0).abs() < 1e-3);
        // Most of the way there by a third of the time.
        assert!(bezier(0.22, 1.0, 0.36, 1.0, 0.33) > 0.8);
    }
}
