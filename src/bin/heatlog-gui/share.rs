//! The share card: one recording's headline figures on a card styled like
//! the Overview, saved as a PNG or copied as an image. It is drawn with
//! the app's own widgets and theme, then cut out of a screenshot of the
//! window, so it always looks like the app. It names the hardware but
//! never the user, the PC or a folder.

use eframe::egui::{self, Color32, ColorImage, Rect, RichText, Sense, Stroke, Ui};
use egui_phosphor::regular as icons;
use heatlog::report::Summary;

use crate::kit;
use crate::names;
use crate::theme::{self, font, pal};

const CARD: egui::Vec2 = egui::vec2(720.0, 430.0);

/// What the card shows, worked out once when it opens.
pub struct Facts {
    title: String,
    when: String,
    /// Average FPS, 1% low, stutters.
    fps: Option<(f64, f64, u64)>,
    /// Peak and average, °C.
    cpu: Option<(f64, f64)>,
    gpu: Option<(f64, f64)>,
    verdict: (&'static str, String),
    /// Time slowed down, peak GPU power (W), peak memory (GB).
    more: [(&'static str, String, &'static str); 3],
    hardware: String,
}

pub fn facts(s: &Summary, verdict_class: &'static str, headline: &str, slowed_secs: u64) -> Facts {
    let temps = |t: Option<&heatlog::report::Series>| t.map(|t| (t.peak, t.avg));
    let mut hardware = vec![s.cpu_name.clone()];
    hardware.extend(s.gpu_name.clone());
    hardware.extend(
        s.ram_total_mib
            .map(|mib| format!("{:.0} GB RAM", mib as f64 / 1024.0)),
    );
    Facts {
        title: names::session_title(s.game.as_deref()),
        when: format!(
            "{} · {}",
            names::short_date(&s.started),
            crate::view::length_words(s.duration_secs)
        ),
        fps: s.fps.as_ref().map(|f| (f.avg_fps, f.low1_fps, f.stutters)),
        cpu: temps(s.cpu_temp.as_ref()),
        gpu: temps(s.gpu.as_ref().and_then(|g| g.temp_c.as_ref())),
        verdict: (verdict_class, headline.to_string()),
        more: [
            (
                "Slowed down",
                match slowed_secs {
                    0 => "none".to_string(),
                    secs => heatlog::report::fmt_time(secs),
                },
                "",
            ),
            (
                "Peak GPU power",
                s.gpu
                    .as_ref()
                    .and_then(|g| g.power_w.as_ref())
                    .map_or("–".to_string(), |w| format!("{:.0}", w.peak)),
                "W",
            ),
            (
                "Peak memory",
                format!("{:.1}", s.ram_peak_mib as f64 / 1024.0),
                "GB",
            ),
        ],
        hardware: hardware.join("  ·  "),
    }
}

#[derive(Clone, Copy)]
enum Want {
    Save,
    Copy,
}

pub struct Share {
    facts: Facts,
    /// The card's place on screen, in points, as last drawn.
    card: Rect,
    want: Option<Want>,
}

impl Share {
    pub fn new(facts: Facts) -> Self {
        Self {
            facts,
            card: Rect::NOTHING,
            want: None,
        }
    }
}

pub enum Shown {
    Open,
    Closed,
    /// Saved or copied, or why not.
    Done(Result<String, String>),
}

/// Draws the card over the page, with Save and Copy under it.
pub fn show(ctx: &egui::Context, share: &mut Share) -> Shown {
    if let Some(want) = share.want {
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot {
            share.want = None;
            let card = crop(&image, share.card, ctx.pixels_per_point());
            let done = match want {
                Want::Save => save(&card, &share.facts.title),
                Want::Copy => Some(
                    copy(&card)
                        .map(|()| "Copied the share card".to_string())
                        .map_err(|e| format!("Could not copy the share card: {e:#}")),
                ),
            };
            // Cancelling Save As leaves the card open.
            if let Some(done) = done {
                return Shown::Done(done);
            }
        }
    }
    let mut shown = Shown::Open;
    egui::Area::new(egui::Id::new("share card"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::Pos2::ZERO)
        .show(ctx, |ui| {
            let screen = ctx.screen_rect();
            // Covers the page: a click outside the card closes it.
            if ui.allocate_rect(screen, Sense::click()).clicked() {
                shown = Shown::Closed;
            }
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(200));
            // Centred by last frame's height, and never off the top or bottom.
            let height = share.card.height().max(CARD.y) + 70.0;
            let size = egui::vec2(CARD.x, height.min(screen.height() - 16.0));
            let at = Rect::from_center_size(screen.center(), size);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(at), |ui| {
                share.card = card_ui(ui, &share.facts);
                ui.add_space(12.0);
                let p = pal(ui);
                egui::Frame::none()
                    .fill(p.card)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(theme::CARD_ROUNDING)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let busy = share.want.is_some();
                            let mut ask = |want| {
                                share.want = Some(want);
                                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
                            };
                            if kit::primary_button(ui, "Save as PNG…", egui::vec2(0.0, 36.0))
                                .clicked()
                                && !busy
                            {
                                ask(Want::Save);
                            }
                            if kit::outline_button(ui, "Copy image").clicked() && !busy {
                                ask(Want::Copy);
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if kit::quiet_button(ui, "Close").clicked() {
                                        shown = Shown::Closed;
                                    }
                                },
                            );
                        })
                    });
            });
        });
    shown
}

/// The card itself; returns where it was drawn.
fn card_ui(ui: &mut Ui, f: &Facts) -> Rect {
    let p = pal(ui);
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(theme::CARD_ROUNDING)
        .inner_margin(egui::Margin::same(24.0))
        .show(ui, |ui| {
            ui.set_min_size(egui::vec2(CARD.x - 48.0, 0.0));
            ui.set_max_width(CARD.x - 48.0);
            ui.horizontal(|ui| {
                kit::monogram(ui, &f.title, 44.0);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    kit::clipped(
                        ui,
                        RichText::new(&f.title)
                            .font(font::heading(26.0))
                            .color(p.text),
                    );
                    ui.label(kit::muted(ui, &f.when));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    ui.label(
                        RichText::new("heatlog")
                            .font(font::heading(17.0))
                            .color(p.text),
                    );
                    ui.label(RichText::new(icons::FIRE).size(19.0).color(p.accent));
                });
            });
            ui.add_space(8.0);
            let (class, headline) = &f.verdict;
            if !headline.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(headline)
                            .font(font::semibold(16.0))
                            .color(crate::view::verdict_color(class, p)),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
            }
            let fps = |i: usize| match f.fps {
                Some((avg, low, stutters)) => [
                    format!("{avg:.0}"),
                    format!("{low:.0}"),
                    stutters.to_string(),
                ][i]
                    .clone(),
                None => "–".to_string(),
            };
            let columns: [(&str, String, &str); 3] = [
                ("Average FPS", fps(0), "fps"),
                ("1% low", fps(1), "fps"),
                ("Stutters", fps(2), ""),
            ];
            ui.columns(3, |cols| {
                for (col, (label, value, unit)) in cols.iter_mut().zip(columns) {
                    kit::eyebrow(col, label);
                    kit::value(col, &value, unit, 30.0);
                }
            });
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 40.0;
            ui.columns(2, |cols| {
                for (col, (label, temps)) in cols.iter_mut().zip([("CPU", f.cpu), ("GPU", f.gpu)]) {
                    col.spacing_mut().item_spacing.x = 10.0;
                    kit::eyebrow(col, &format!("{label} peak"));
                    match temps {
                        Some((peak, avg)) => {
                            col.horizontal(|ui| {
                                kit::value(ui, &format!("{peak:.0}"), "°C", 30.0);
                                ui.label(kit::muted(ui, format!("average {avg:.0} °C")));
                            });
                            kit::heat_bar(col, Some(peak));
                        }
                        None => {
                            kit::value(col, "–", "", 30.0);
                            kit::heat_bar(col, None);
                        }
                    }
                }
            });
            ui.add_space(8.0);
            ui.columns(3, |cols| {
                for (col, (label, value, unit)) in cols.iter_mut().zip(&f.more) {
                    kit::eyebrow(col, label);
                    let unit = if value == "–" { "" } else { unit };
                    kit::value(col, value, unit, 22.0);
                }
            });
            ui.add_space(8.0);
            kit::clipped(ui, kit::muted(ui, &f.hardware));
        })
        .response
        .rect
}

/// The card's pixels out of a screenshot of the window.
fn crop(image: &ColorImage, rect: Rect, pixels_per_point: f32) -> ColorImage {
    let [w, h] = image.size;
    let px = |v: f32, max: usize| ((v * pixels_per_point).round().max(0.0) as usize).min(max);
    let (x0, x1) = (px(rect.left(), w), px(rect.right(), w));
    let (y0, y1) = (px(rect.top(), h), px(rect.bottom(), h));
    let mut pixels = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        pixels.extend_from_slice(&image.pixels[y * w + x0..y * w + x1]);
    }
    ColorImage {
        size: [x1 - x0, y1 - y0],
        pixels,
    }
}

fn rgba(image: &ColorImage) -> Vec<u8> {
    image.pixels.iter().flat_map(|c| c.to_array()).collect()
}

/// None when Save As was cancelled.
fn save(image: &ColorImage, title: &str) -> Option<Result<String, String>> {
    let name: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let path = save_dialog(&format!("heatlog-{name}.png"))?;
    let [w, h] = image.size;
    let saved = image::save_buffer(
        &path,
        &rgba(image),
        w as u32,
        h as u32,
        image::ColorType::Rgba8,
    );
    // The file name only: the folder can hold the user's name.
    let file = path
        .file_name()
        .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
    Some(match saved {
        Ok(()) => Ok(format!("Saved {file}")),
        Err(e) => Err(format!("Could not save {file}: {e}")),
    })
}

/// Windows' own Save As dialog. None when cancelled.
fn save_dialog(name: &str) -> Option<std::path::PathBuf> {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
    // SAFETY: plain COM calls on the UI thread; the returned path is freed
    // with CoTaskMemFree once copied.
    unsafe {
        // Already initialised on this thread is fine too.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let types = [COMDLG_FILTERSPEC {
            pszName: w!("PNG image"),
            pszSpec: w!("*.png"),
        }];
        dialog.SetFileTypes(&types).ok()?;
        dialog.SetDefaultExtension(w!("png")).ok()?;
        dialog.SetFileName(&HSTRING::from(name)).ok()?;
        dialog.Show(None).ok()?;
        let path = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as _));
        text.map(Into::into)
    }
}

/// The image as a Windows device-independent bitmap: a 40-byte header,
/// then rows bottom-up in BGRA, as the clipboard's CF_DIB wants.
fn dib(image: &ColorImage) -> Vec<u8> {
    let [w, h] = image.size;
    let mut out = Vec::with_capacity(40 + w * h * 4);
    for v in [40u32, w as u32, h as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((w * h * 4) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]); // resolution and palette: unused
    for row in image.pixels.chunks(w.max(1)).rev() {
        for c in row {
            let [r, g, b, a] = c.to_array();
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    out
}

fn copy(image: &ColorImage) -> anyhow::Result<()> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_DIB;
    let bytes = dib(image);
    // SAFETY: the memory is sized to the bitmap before it is copied in,
    // and once SetClipboardData succeeds Windows owns it.
    unsafe {
        OpenClipboard(None)?;
        let put = (|| -> anyhow::Result<()> {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let target = GlobalLock(memory).cast::<u8>();
            anyhow::ensure!(!target.is_null(), "no memory for the image");
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(u32::from(CF_DIB.0), Some(HANDLE(memory.0)))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        put
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> ColorImage {
        // 4 × 3 pixels, each red channel its own index.
        ColorImage {
            size: [4, 3],
            pixels: (0..12u8).map(|i| Color32::from_rgb(i, 0, 0)).collect(),
        }
    }

    #[test]
    fn the_card_is_cut_out_in_pixels_not_points() {
        // At 2 pixels a point, points (0.5..1.5, 0.5..1) are pixels 1..3, 1..2.
        let rect = Rect::from_min_max(egui::pos2(0.5, 0.5), egui::pos2(1.5, 1.0));
        let card = crop(&image(), rect, 2.0);
        assert_eq!(card.size, [2, 1]);
        assert_eq!(
            card.pixels,
            vec![Color32::from_rgb(5, 0, 0), Color32::from_rgb(6, 0, 0)]
        );
        // A rect past the edge stops at it.
        let wide = Rect::from_min_max(egui::pos2(1.0, 0.0), egui::pos2(99.0, 99.0));
        assert_eq!(crop(&image(), wide, 1.0).size, [3, 3]);
    }

    #[test]
    fn the_clipboard_bitmap_is_bottom_up_bgra_behind_its_header() {
        let bytes = dib(&image());
        assert_eq!(bytes.len(), 40 + 12 * 4);
        assert_eq!(&bytes[0..12], &[40, 0, 0, 0, 4, 0, 0, 0, 3, 0, 0, 0]);
        assert_eq!(&bytes[14..16], &[32, 0]);
        // First pixel stored is the bottom row's first: index 8, as B G R A.
        assert_eq!(&bytes[40..44], &[0, 0, 8, 255]);
    }
}
