//! The pieces every screen is built from: cards, the wrapping card grid,
//! pills, chips, switches and the small painted charts. Colours come from
//! the theme; nothing here knows which screen it is on.

use eframe::egui::{
    self, Align, Align2, Color32, Layout, Pos2, Rect, Response, RichText, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};

use crate::theme::{self, font, pal, CARD_ROUNDING, CONTROL_ROUNDING, GAP, PAD};

// ------------------------------------------------------------------ cards

fn card_frame(ui: &Ui) -> egui::Frame {
    let p = pal(ui);
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(CARD_ROUNDING)
        .inner_margin(PAD)
}

/// A card as wide as the column it is in, as tall as its content.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame(ui)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// What is left of the current row, from where the next widget would go.
/// `available_width` gives the whole row in a layout that wraps.
pub fn room_left(ui: &Ui) -> f32 {
    ui.max_rect().right() - ui.cursor().min.x
}

/// A card filling exactly `rect`. Content is clipped to the card, so a
/// window too small for it never paints over the card beside it.
pub fn card_in<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal(ui);
    ui.painter()
        .rect(rect, CARD_ROUNDING, p.card, Stroke::new(1.0_f32, p.border));
    let inner = rect.shrink(PAD);
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(inner.expand(2.0).intersect(ui.clip_rect()));
    add(&mut child)
}

/// How cards share a width: (rows, columns, card width). Each card wants
/// `min_width`, but may squeeze to [`SQUEEZE`] of it when that keeps every
/// card on one row: one row reads better than a row and a stray card.
/// Otherwise cards wrap, and rows stay balanced (5 make 3 + 2, not 4 + 1).
pub fn flow_layout(width: f32, count: usize, min_width: f32) -> (usize, usize, f32) {
    let fits = |w: f32| (((width + GAP) / (w + GAP)).floor() as usize).clamp(1, count.max(1));
    let rows = match fits(min_width * SQUEEZE) >= count {
        true => 1,
        false => count.div_ceil(fits(min_width)),
    };
    let cols = count.div_ceil(rows.max(1)).max(1);
    (rows, cols, (width - GAP * (cols - 1) as f32) / cols as f32)
}

/// How far below its preferred width a card may go to stay on one row.
pub const SQUEEZE: f32 = 0.84;

/// Cards in rows, laid out by [`flow_layout`]. When the window narrows, a
/// card moves to the next row rather than shrinking past the squeeze.
pub fn flow(
    ui: &mut Ui,
    count: usize,
    min_width: f32,
    height: f32,
    mut cell: impl FnMut(&mut Ui, usize, Rect),
) {
    if count == 0 {
        return;
    }
    let width = ui.available_width();
    let (rows, cols, cell_w) = flow_layout(width, count, min_width);
    for row in 0..rows {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        for col in 0..cols {
            let i = row * cols + col;
            if i >= count {
                break;
            }
            let x = rect.left() + col as f32 * (cell_w + GAP);
            let cell_rect =
                Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cell_w, height));
            cell(ui, i, cell_rect);
        }
        if row + 1 < rows {
            ui.add_space(GAP);
        }
    }
}

/// Two columns side by side, or stacked when the space is narrower than
/// `breakpoint`. `left_share` is the left column's share of the width;
/// `divider` draws a rule between the two.
pub fn split(
    ui: &mut Ui,
    breakpoint: f32,
    left_share: f32,
    divider: bool,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    let width = ui.available_width();
    if width < breakpoint {
        ui.vertical(|ui| {
            left(ui);
            ui.add_space(GAP);
            if divider {
                ui.separator();
                ui.add_space(GAP);
            }
            right(ui);
        });
        return;
    }
    let gap = if divider { GAP * 3.0 } else { GAP };
    let left_w = ((width - gap) * left_share).floor();
    let right_w = width - gap - left_w;
    let row = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(left_w);
                left(ui);
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(right_w);
                right(ui);
            },
        );
    });
    if divider {
        let rect = row.response.rect;
        let x = rect.left() + left_w + gap / 2.0;
        ui.painter().line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            Stroke::new(1.0_f32, pal(ui).border),
        );
    }
}

// ------------------------------------------------------------------- text

/// The small uppercase label above a value: "CPU USAGE".
pub fn eyebrow(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text.to_uppercase())
                .font(font::medium(12.0))
                .extra_letter_spacing(1.0)
                .color(pal(ui).muted),
        )
        .truncate(),
    );
}

/// A label that ends in "..." when it does not fit, with the whole text
/// on hover.
pub fn clipped(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    ui.add(egui::Label::new(text).truncate())
}

/// A big value with its unit set smaller beside it: "56 °C".
pub fn value(ui: &mut Ui, number: &str, unit: &str, size: f32) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(number)
                .font(font::mono_bold(size))
                .color(p.text),
        );
        if !unit.is_empty() {
            ui.label(
                RichText::new(unit)
                    .font(font::body(size * 0.5))
                    .color(p.muted),
            );
        }
    });
}

pub fn muted(ui: &Ui, text: impl Into<String>) -> RichText {
    RichText::new(text).color(pal(ui).muted)
}

/// Page title, one-line subtitle, and room on the right for the page's
/// own controls. The controls drop below the title when the window is too
/// narrow for both.
pub fn page_header(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    controls_width: f32,
    controls: impl FnOnce(&mut Ui),
) {
    let p = pal(ui);
    let titles = |ui: &mut Ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            clipped(
                ui,
                RichText::new(title).font(font::heading(30.0)).color(p.text),
            );
            if !subtitle.is_empty() {
                clipped(
                    ui,
                    RichText::new(subtitle)
                        .font(font::body(15.0))
                        .color(p.muted),
                );
            }
        });
    };
    let width = ui.available_width();
    if controls_width <= 0.0 {
        titles(ui);
    } else if width >= controls_width + 280.0 {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(width - controls_width - GAP, 0.0),
                Layout::top_down(Align::Min),
                titles,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), controls);
        });
    } else {
        titles(ui);
        ui.add_space(8.0);
        ui.horizontal_wrapped(controls);
    }
    ui.add_space(GAP + 4.0);
}

// ------------------------------------------------------------ small parts

/// A rounded outline with a coloured dot. `tinted` colours the text too,
/// which is only legible on a card.
pub fn pill(ui: &mut Ui, color: Color32, text: &str, tinted: bool) -> Response {
    let p = pal(ui);
    let text_color = if tinted { color } else { p.text };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font::medium(13.0), text_color);
    let size = egui::vec2(galley.size().x + 40.0, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        rect.height() / 2.0,
        Color32::TRANSPARENT,
        Stroke::new(1.0_f32, if tinted { color } else { p.border }),
    );
    painter.circle_filled(egui::pos2(rect.left() + 16.0, rect.center().y), 4.0, color);
    painter.galley(
        egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0),
        galley,
        text_color,
    );
    response
}

/// A source chip: dot, name, and where the reading comes from.
pub fn chip(ui: &mut Ui, dot: Color32, name: &str, detail: &str) -> Response {
    let p = pal(ui);
    let name_g = ui
        .painter()
        .layout_no_wrap(name.to_string(), font::medium(13.0), p.text);
    let detail_g = ui
        .painter()
        .layout_no_wrap(detail.to_string(), font::body(13.0), p.muted);
    let size = egui::vec2(name_g.size().x + detail_g.size().x + 48.0, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    painter.rect(rect, 15.0, p.card, Stroke::new(1.0_f32, p.border));
    painter.circle_filled(egui::pos2(rect.left() + 16.0, rect.center().y), 4.0, dot);
    let y = rect.center().y - name_g.size().y / 2.0;
    let name_w = name_g.size().x;
    painter.galley(egui::pos2(rect.left() + 28.0, y), name_g, p.text);
    painter.galley(
        egui::pos2(rect.left() + 36.0 + name_w, y),
        detail_g,
        p.muted,
    );
    response
}

/// One-of-several buttons in a track. Returns the newly picked value.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(T, &str)],
    current: T,
    width: f32,
) -> Option<T> {
    segmented_marked(ui, options, current, width, &[])
}

/// `segmented` with a red dot on each option `marked` true, as on a
/// Settings tab holding unsaved changes.
pub fn segmented_marked<T: Copy + PartialEq>(
    ui: &mut Ui,
    options: &[(T, &str)],
    current: T,
    width: f32,
    marked: &[bool],
) -> Option<T> {
    let p = pal(ui);
    let height = 34.0;
    const SEG_GAP: f32 = 3.0;
    // Each segment as wide as its label needs, the rest shared out, so a
    // long label never runs into its neighbour.
    let needed: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            let galley = ui
                .painter()
                .layout_no_wrap(label.to_string(), font::medium(13.0), p.text);
            galley.size().x + 28.0
        })
        .collect();
    let gaps = SEG_GAP * (options.len() + 1) as f32;
    let width = width.max(needed.iter().sum::<f32>() + gaps);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CONTROL_ROUNDING + 2.0, p.raised);
    let extra = (width - gaps - needed.iter().sum::<f32>()) / options.len() as f32;
    let mut x = rect.left() + SEG_GAP;
    let mut picked = None;
    for (i, (value, label)) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            egui::pos2(x, rect.top() + 3.0),
            egui::vec2(needed[i] + extra, height - 6.0),
        );
        x += needed[i] + extra + SEG_GAP;
        let response = ui.interact(seg, ui.id().with(("seg", label)), Sense::click());
        let selected = *value == current;
        if selected {
            ui.painter().rect(
                seg,
                CONTROL_ROUNDING,
                p.card,
                Stroke::new(1.0_f32, p.border),
            );
        } else if response.hovered() {
            ui.painter()
                .rect_filled(seg, CONTROL_ROUNDING, p.border.gamma_multiply(0.5));
        }
        ui.painter().text(
            seg.center(),
            Align2::CENTER_CENTER,
            *label,
            if selected {
                font::medium(13.0)
            } else {
                font::body(13.0)
            },
            if selected { p.text } else { p.muted },
        );
        if marked.get(i).copied().unwrap_or(false) {
            let at = egui::pos2(seg.right() - 10.0, seg.top() + 8.0);
            ui.painter().circle_filled(at, 3.5, p.record);
        }
        if response.clicked() && !selected {
            picked = Some(*value);
        }
    }
    picked
}

/// An on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool, enabled: bool) -> Response {
    let p = pal(ui);
    let size = egui::vec2(40.0, 22.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(size, sense);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let track = match (*on, enabled) {
        (true, true) => p.green,
        (true, false) => p.green.gamma_multiply(0.5),
        (false, _) => p.border,
    };
    let (track, grow) = theme::painted_look(p, track, &response);
    ui.painter()
        .rect_filled(rect.expand(grow), rect.height() / 2.0 + grow, track);
    let x = if *on {
        rect.right() - rect.height() / 2.0
    } else {
        rect.left() + rect.height() / 2.0
    };
    ui.painter().circle_filled(
        egui::pos2(x, rect.center().y),
        rect.height() / 2.0 - 3.0,
        Color32::WHITE,
    );
    response
}

/// Adds `button` with the shared hover, press and disabled looks
/// (theme::button_states) on its own fill and outline.
fn styled(ui: &mut Ui, button: egui::Button, fill: Color32, stroke: Color32) -> Response {
    let p = pal(ui);
    ui.scope(|ui| {
        theme::button_states(&mut ui.visuals_mut().widgets, p, fill, stroke);
        ui.add(button)
    })
    .inner
}

/// A plain bordered button on the card colour.
pub fn outline_button(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    let p = pal(ui);
    let button = egui::Button::new(text).min_size(egui::vec2(0.0, 36.0));
    styled(ui, button, p.card, p.border)
}

/// The one red button of a place: Save, Delete, Stop, Update now.
pub fn primary_button(ui: &mut Ui, text: &str, min_size: egui::Vec2) -> Response {
    let p = pal(ui);
    let button = egui::Button::new(RichText::new(text).color(Color32::WHITE)).min_size(min_size);
    styled(ui, button, p.record, p.record)
}

/// A button with no outline until the pointer is on it, for small actions
/// inside a row such as a trash can.
pub fn quiet_button(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    styled(
        ui,
        egui::Button::new(text),
        Color32::TRANSPARENT,
        Color32::TRANSPARENT,
    )
}

/// A one-line text box with room round its text, as tall as a button.
pub fn text_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width)
            .min_size(egui::vec2(0.0, 36.0))
            .vertical_align(egui::Align::Center)
            .margin(egui::vec2(12.0, 6.0)),
    )
}

/// A dropdown: `placeholder` and a down arrow on a field-like button, and
/// the choices `add` puts in a menu under it.
pub fn dropdown<R>(
    ui: &mut Ui,
    placeholder: &str,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let p = pal(ui);
    let button = egui::Button::new(RichText::new(placeholder).color(p.muted))
        .shortcut_text(RichText::new(egui_phosphor::regular::CARET_DOWN).color(p.muted))
        .min_size(egui::vec2(width, 36.0));
    ui.scope(|ui| {
        theme::button_states(&mut ui.visuals_mut().widgets, p, p.raised, p.border);
        egui::menu::menu_custom_button(ui, button, add)
    })
    .inner
}

/// A text-only button in the accent colour, for "All recordings".
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    quiet_button(
        ui,
        RichText::new(text).font(font::medium(14.0)).color(p.accent),
    )
}

// ----------------------------------------------------------------- bars

/// The heat scale from 30 to 100 °C with a marker at `celsius` and tick
/// labels underneath. With no reading it is a grey striped bar instead -
/// visibly a gap, not a zero - in exactly the same space, so a column
/// without a reading lines up with one that has it.
pub fn heat_bar(ui: &mut Ui, celsius: Option<f64>) {
    let p = pal(ui);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::hover());
    let bar = Rect::from_center_size(rect.center(), egui::vec2(width, 10.0));
    ui.add_space(2.0);
    let (labels, _) = ui.allocate_exact_size(egui::vec2(width, 16.0), Sense::hover());
    let Some(c) = celsius else {
        let painter = ui.painter_at(bar);
        painter.rect_filled(bar, 5.0, p.track);
        let stroke = Stroke::new(2.0_f32, p.border);
        let mut x = bar.left() + bar.height();
        while x < bar.right() - bar.height() {
            painter.line_segment(
                [
                    egui::pos2(x, bar.bottom()),
                    egui::pos2(x + bar.height(), bar.top()),
                ],
                stroke,
            );
            x += 8.0;
        }
        return;
    };
    let r = bar.height() / 2.0;
    let painter = ui.painter();
    // Rounded ends in the end colours, a mesh of gradient stops between.
    painter.circle_filled(
        egui::pos2(bar.left() + r, bar.center().y),
        r,
        theme::heat_color(0.0),
    );
    painter.circle_filled(
        egui::pos2(bar.right() - r, bar.center().y),
        r,
        theme::heat_color(1.0),
    );
    let mut mesh = egui::Mesh::default();
    let steps = 24;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = bar.left() + r + (bar.width() - 2.0 * r) * t;
        let color = theme::heat_color(t);
        mesh.colored_vertex(egui::pos2(x, bar.top()), color);
        mesh.colored_vertex(egui::pos2(x, bar.bottom()), color);
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    painter.add(mesh);
    let x = bar.left() + bar.width() * theme::temp_frac(c).clamp(0.0, 1.0);
    let marker = Rect::from_center_size(egui::pos2(x, bar.center().y), egui::vec2(5.0, 22.0));
    painter.rect(marker.expand(2.0), 3.0, p.card, Stroke::NONE);
    painter.rect_filled(marker, 2.5, p.text);

    // The ends pinned to the edges, the rest centred on their degree; a
    // label that would touch its neighbour is left out.
    let ticks: Vec<(String, Align2, f32)> = [30.0, 50.0, 70.0, 90.0, 100.0]
        .into_iter()
        .map(|t| match t {
            30.0 => ("30".to_string(), Align2::LEFT_TOP, labels.left()),
            100.0 => ("100 °C".to_string(), Align2::RIGHT_TOP, labels.right()),
            t => (
                format!("{t:.0}"),
                Align2::CENTER_TOP,
                labels.left() + labels.width() * theme::temp_frac(t),
            ),
        })
        .collect();
    let spans: Vec<(f32, f32)> = ticks
        .iter()
        .map(|(text, align, x)| {
            let w = ui
                .painter()
                .layout_no_wrap(text.clone(), font::mono(12.0), p.muted)
                .size()
                .x;
            let left = x - w * (align.x().to_factor() + 1.0) / 2.0;
            (left, left + w)
        })
        .collect();
    for i in ticks_that_fit(&spans, 16.0) {
        let (text, align, x) = &ticks[i];
        ui.painter().text(
            egui::pos2(*x, labels.top()),
            *align,
            text,
            font::mono(12.0),
            p.muted,
        );
    }
}

/// Which tick labels to draw, given each one's (left, right) span: the
/// last always (it carries the unit), then every other one that keeps
/// `gap` clear of those already kept.
fn ticks_that_fit(spans: &[(f32, f32)], gap: f32) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::new();
    for i in (0..spans.len()).rev() {
        let (l, r) = spans[i];
        if kept
            .iter()
            .all(|&k| r + gap <= spans[k].0 || spans[k].1 + gap <= l)
        {
            kept.push(i);
        }
    }
    kept
}

// --------------------------------------------------------------- charts

/// A line with a soft fill down to `base_y`, fading towards the bottom.
pub fn line_area(painter: &egui::Painter, points: &[Pos2], base_y: f32, color: Color32, fill: f32) {
    if points.len() < 2 {
        return;
    }
    if fill > 0.0 {
        let top = color.gamma_multiply(fill);
        let bottom = color.gamma_multiply(fill * 0.15);
        let mut mesh = egui::Mesh::default();
        for (i, pt) in points.iter().enumerate() {
            mesh.colored_vertex(*pt, top);
            mesh.colored_vertex(egui::pos2(pt.x, base_y), bottom);
            if i > 0 {
                let k = (i * 2) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k, k + 1);
            }
        }
        painter.add(mesh);
    }
    painter.add(egui::Shape::line(
        points.to_vec(),
        Stroke::new(1.75_f32, color),
    ));
}

/// A live series in `rect`: newest at the right edge, `slots` points
/// across, values from 0 to `y_max`.
pub fn spark(
    painter: &egui::Painter,
    rect: Rect,
    values: impl ExactSizeIterator<Item = f64>,
    slots: usize,
    y_max: f64,
    color: Color32,
    fill: f32,
) {
    let n = values.len();
    let step = rect.width() / (slots.max(2) - 1) as f32;
    let points: Vec<Pos2> = values
        .enumerate()
        .map(|(i, v)| {
            let x = rect.right() - (n - 1 - i) as f32 * step;
            let y = rect.bottom() - ((v / y_max.max(1e-9)).clamp(0.0, 1.0) as f32) * rect.height();
            egui::pos2(x, y)
        })
        .collect();
    line_area(painter, &points, rect.bottom(), color, fill);
}

/// Maps a data point into a chart rectangle.
pub fn to_screen(rect: Rect, x: (f64, f64), y: (f64, f64), point: [f64; 2]) -> Pos2 {
    let fx = ((point[0] - x.0) / (x.1 - x.0).max(1e-9)) as f32;
    let fy = ((point[1] - y.0) / (y.1 - y.0).max(1e-9)).clamp(0.0, 1.0) as f32;
    egui::pos2(
        rect.left() + rect.width() * fx,
        rect.bottom() - rect.height() * fy,
    )
}

/// Round numbers for an axis: about `want` steps from `lo` to `hi`.
pub fn nice_ticks(lo: f64, hi: f64, want: usize) -> Vec<f64> {
    let span = (hi - lo).max(1e-9);
    let raw = span / want.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag);
    let mut ticks = Vec::new();
    let mut t = (lo / step).ceil() * step;
    while t <= hi + 1e-9 {
        ticks.push(t);
        t += step;
    }
    ticks
}

/// A small readout box drawn by the painter, next to `anchor` and kept
/// inside `bounds`. Drawn rather than shown as a tooltip: a tooltip is a
/// layer that keeps animating, and costs more than the chart.
pub fn readout(
    painter: &egui::Painter,
    bounds: Rect,
    anchor: Pos2,
    text: &str,
    p: &theme::Palette,
) {
    let galley = painter.layout_no_wrap(text.to_string(), font::medium(12.5), p.text);
    let size = galley.size() + Vec2::new(16.0, 10.0);
    let mut pos = anchor + Vec2::new(10.0, -size.y - 8.0);
    if pos.x + size.x > bounds.right() {
        pos.x = anchor.x - size.x - 10.0;
    }
    if pos.y < bounds.top() {
        pos.y = anchor.y + 10.0;
    }
    let rect = Rect::from_min_size(pos, size);
    painter.rect(rect, 6.0, p.card, Stroke::new(1.0_f32, p.border));
    painter.galley(rect.min + Vec2::new(8.0, 5.0), galley, p.text);
}

/// A small red dot just left of a setting whose value is not saved yet.
pub fn changed_dot(ui: &Ui, rect: egui::Rect, changed: bool) {
    if changed {
        let y = rect.top() + rect.height().min(20.0) / 2.0;
        ui.painter()
            .circle_filled(egui::pos2(rect.left() - 10.0, y), 3.5, pal(ui).record);
    }
}

// ------------------------------------------------------- redesign parts

/// A game's initials on a tile coloured from its name, for games whose
/// program has no icon (or isn't known yet).
pub fn monogram(ui: &mut Ui, name: &str, size: f32) -> Response {
    let p = pal(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    let hue = MONOGRAM_HUES[name
        .bytes()
        .fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize))
        % MONOGRAM_HUES.len()];
    let fill = lerp_color(p.card, hue, 0.35);
    let text = lerp_color(hue, p.text, 0.45);
    ui.painter().rect(
        rect,
        size * 0.18,
        fill,
        Stroke::new(1.0_f32, lerp_color(p.border, hue, 0.3)),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(name),
        font::semibold(size * 0.38),
        text,
    );
    response
}

const MONOGRAM_HUES: [Color32; 8] = [
    theme::hex(0xA0703E),
    theme::hex(0x3E8E5E),
    theme::hex(0x3E6E9E),
    theme::hex(0x8E3E4E),
    theme::hex(0x6E4E9E),
    theme::hex(0x8E8A3E),
    theme::hex(0x3E8A8A),
    theme::hex(0x9E5E8E),
];

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// "RS" for "Tom Clancy's Rainbow Six Siege": `names::initials`, after
/// skipping a publisher's "Someone's" in front.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let start = (words.iter())
        .rposition(|w| w.ends_with("'s") || w.ends_with("’s"))
        .map_or(0, |i| i + 1)
        .min(words.len().saturating_sub(1));
    crate::names::initials(&words[start..].join(" ")).to_uppercase()
}

/// A section's heading above its card: an icon and an eyebrow.
pub fn section(ui: &mut Ui, icon: &str, text: &str) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(icon).size(15.0).color(p.muted));
        eyebrow(ui, text);
    });
    ui.add_space(6.0);
}

/// A thin rule between rows inside a card, edge to edge.
pub fn row_rule(ui: &mut Ui) {
    let p = pal(ui);
    let rect = ui.available_rect_before_wrap();
    let y = ui.cursor().top() + 8.0;
    ui.painter().line_segment(
        [
            egui::pos2(rect.left() - PAD, y),
            egui::pos2(rect.right() + PAD, y),
        ],
        Stroke::new(1.0_f32, p.border),
    );
    ui.add_space(16.0);
}

/// One setting: its title (with a dot while unsaved) and description on
/// the left, its control on the right.
pub fn setting_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    changed: bool,
    control_width: f32,
    control: impl FnOnce(&mut Ui),
) {
    let p = pal(ui);
    let width = ui.available_width();
    // Too narrow for both side by side: the control goes under its text.
    let stacked = width < TEXT_MIN + control_width + GAP;
    let text_w = match stacked || control_width <= 0.0 {
        true => width,
        false => width - control_width - GAP,
    };
    let text = |ui: &mut Ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(text_w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(text_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                let r = ui.label(
                    RichText::new(title)
                        .font(font::semibold(15.0))
                        .color(p.text),
                );
                if changed {
                    ui.painter().circle_filled(
                        egui::pos2(r.rect.left() - 12.0, r.rect.center().y),
                        3.5,
                        p.record,
                    );
                }
                if !description.is_empty() {
                    ui.add(egui::Label::new(muted(ui, description)).wrap());
                }
            },
        )
    };
    // No control: the text takes the row. Laying out an empty control
    // beside it pushed the card past its column.
    if stacked || control_width <= 0.0 {
        text(ui);
        if control_width <= 0.0 {
            return;
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(control);
        return;
    }
    ui.horizontal(|ui| {
        let height = text(ui).response.rect.height();
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            Layout::right_to_left(Align::Center),
            control,
        );
    });
}

/// The narrowest a setting's text gets beside its control.
const TEXT_MIN: f32 = 220.0;

/// One cell of a stat strip.
pub struct Stat {
    pub label: &'static str,
    pub value: String,
    pub sub: String,
    /// A verdict's dot; the value is then set in the body font.
    pub dot: Option<Color32>,
}

/// Numbers side by side in one card, divided by rules.
pub fn stat_strip(ui: &mut Ui, cells: &[Stat]) {
    let p = pal(ui);
    let width = ui.available_width();
    let height = 116.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    ui.painter()
        .rect(rect, CARD_ROUNDING, p.card, Stroke::new(1.0_f32, p.border));
    let cell_w = width / cells.len().max(1) as f32;
    for (i, cell) in cells.iter().enumerate() {
        let x = rect.left() + i as f32 * cell_w;
        if i > 0 {
            ui.painter().line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                Stroke::new(1.0_f32, p.border),
            );
        }
        let inner = Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(cell_w, height))
            .shrink2(egui::vec2(PAD, 18.0));
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        child.set_clip_rect(inner.expand(2.0));
        child.spacing_mut().item_spacing.y = 4.0;
        let label = muted(&child, cell.label);
        child.label(label);
        match cell.dot {
            Some(dot) => {
                child.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 26.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, dot);
                    clipped(
                        ui,
                        RichText::new(&cell.value)
                            .font(font::semibold(20.0))
                            .color(p.text),
                    );
                });
            }
            None => {
                clipped(
                    &mut child,
                    RichText::new(&cell.value)
                        .font(font::mono_bold(24.0))
                        .color(p.text),
                );
            }
        }
        let sub = muted(&child, &cell.sub);
        clipped(&mut child, sub);
    }
}

/// Tabs stacked down the side, each with its icon, and a red dot on any
/// `marked` true. Returns the newly picked one.
pub fn side_tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    tabs: &[(T, &str, &str)],
    current: T,
    marked: &[bool],
) -> Option<T> {
    let p = pal(ui);
    let mut picked = None;
    for (i, (value, icon, label)) in tabs.iter().enumerate() {
        // Laid out in a row (a narrow window), each tab is as wide as its
        // label; in a column, as wide as the column.
        let width = match ui.layout().is_horizontal() {
            true => {
                let font = font::semibold(15.0);
                ui.painter()
                    .layout_no_wrap(label.to_string(), font, p.text)
                    .size()
                    .x
                    + 64.0
            }
            false => ui.available_width(),
        };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 44.0), Sense::click());
        let selected = *value == current;
        if selected {
            ui.painter()
                .rect_filled(rect, CONTROL_ROUNDING + 2.0, p.raised);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, CONTROL_ROUNDING + 2.0, p.raised.gamma_multiply(0.5));
        }
        let color = if selected { p.text } else { p.muted };
        ui.painter().text(
            egui::pos2(rect.left() + 16.0, rect.center().y),
            Align2::LEFT_CENTER,
            *icon,
            egui::FontId::proportional(16.0),
            color,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 44.0, rect.center().y),
            Align2::LEFT_CENTER,
            *label,
            if selected {
                font::semibold(15.0)
            } else {
                font::body(15.0)
            },
            color,
        );
        if marked.get(i).copied().unwrap_or(false) {
            ui.painter().circle_filled(
                egui::pos2(rect.right() - 18.0, rect.center().y),
                3.5,
                p.record,
            );
        }
        if response.clicked() && !selected {
            picked = Some(*value);
        }
        ui.add_space(2.0);
    }
    picked
}

/// A rounded filter: its name and count, filled while selected.
pub fn filter_chip(
    ui: &mut Ui,
    icon: Option<&str>,
    dot: Option<Color32>,
    label: &str,
    count: usize,
    selected: bool,
) -> Response {
    let p = pal(ui);
    let text = match icon {
        Some(icon) => format!("{icon}  {label}  {count}"),
        None => format!("{label}  {count}"),
    };
    let color = if selected { p.bg } else { p.text };
    let galley = ui.painter().layout_no_wrap(text, font::medium(14.0), color);
    let lead = if dot.is_some() { 16.0 } else { 0.0 };
    let size = egui::vec2(galley.size().x + 36.0 + lead, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if selected {
        p.text
    } else {
        Color32::TRANSPARENT
    };
    let (fill, grow) = match selected {
        true => (fill, 0.0),
        false => theme::painted_look(p, fill, &response),
    };
    let rect = rect.expand(grow);
    ui.painter().rect(
        rect,
        rect.height() / 2.0,
        fill,
        Stroke::new(1.0_f32, if selected { p.text } else { p.border }),
    );
    let mut x = rect.left() + 18.0;
    if let Some(dot) = dot {
        ui.painter()
            .circle_filled(egui::pos2(x + 3.0, rect.center().y), 4.0, dot);
        x += lead;
    }
    ui.painter().galley(
        egui::pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response
}

/// A surface the whole of which is clickable, with the hover tint the
/// Library rows use. Draw it first: widgets added over it later still get
/// their own clicks.
pub fn click_surface(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash, rounding: f32) -> Response {
    let p = pal(ui);
    let response = ui.interact(rect, ui.id().with(id), Sense::click());
    if ui.rect_contains_pointer(rect) {
        let fill = match response.is_pointer_button_down_on() {
            true => p.raised,
            false => p.raised.gamma_multiply(0.7),
        };
        ui.painter().rect_filled(rect, rounding, fill);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::nice_ticks;

    #[test]
    fn cards_stay_on_one_row_when_a_small_squeeze_allows() {
        use super::flow_layout;
        // The Overview at 1280 px: about 956 px for cards.
        let (rows, cols, w) = flow_layout(956.0, 4, 200.0);
        assert_eq!((rows, cols), (1, 4));
        assert!(w >= 200.0);
        // FPS makes five: squeezed onto one row rather than 3 + 2.
        let (rows, cols, w) = flow_layout(956.0, 5, 200.0);
        assert_eq!((rows, cols), (1, 5));
        assert!(w >= 200.0 * super::SQUEEZE);
        // Six do not fit even squeezed: balanced rows, full width again.
        let (rows, cols, w) = flow_layout(956.0, 6, 200.0);
        assert_eq!((rows, cols), (2, 3));
        assert!(w >= 200.0);
        // More cards than one row holds wrap in full rows of four: 8 make
        // 4 + 4, 12 make three rows of four.
        let rows_cols = |count| {
            let (rows, cols, _) = flow_layout(956.0, count, 200.0);
            (rows, cols)
        };
        assert_eq!(rows_cols(8), (2, 4));
        assert_eq!(rows_cols(12), (3, 4));
        // A narrow window wraps as before.
        assert_eq!(flow_layout(560.0, 5, 200.0).0, 3);
        // Five cards that need more than a squeeze: 3 + 2, not 4 + 1.
        assert_eq!(flow_layout(800.0, 5, 200.0), (2, 3, (800.0 - 32.0) / 3.0));
    }

    #[test]
    fn tick_labels_that_would_collide_are_left_out() {
        use super::ticks_that_fit;
        // "90" centred at 300, "100 °C" right-aligned ending at 330: they
        // overlap, so "90" goes and the unit stays.
        let spans = [
            (0.0, 15.0),
            (100.0, 115.0),
            (200.0, 215.0),
            (292.0, 308.0),
            (284.0, 330.0),
        ];
        assert_eq!(ticks_that_fit(&spans, 8.0), vec![4, 2, 1, 0]);
        // With room, every label is drawn.
        let wide = [
            (0.0, 15.0),
            (200.0, 215.0),
            (400.0, 415.0),
            (600.0, 615.0),
            (650.0, 696.0),
        ];
        assert_eq!(ticks_that_fit(&wide, 8.0).len(), 5);
    }

    #[test]
    fn axis_ticks_land_on_round_numbers() {
        assert_eq!(nice_ticks(0.0, 100.0, 4), vec![0.0, 50.0, 100.0]);
        assert_eq!(nice_ticks(52.0, 95.0, 5), vec![60.0, 70.0, 80.0, 90.0]);
        assert_eq!(nice_ticks(0.0, 2.6, 4), vec![0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_monogram_skips_the_publishers_name() {
        assert_eq!(super::initials("Tom Clancy's Rainbow Six Siege"), "RS");
        assert_eq!(super::initials("Counter-Strike 2"), "C2");
        assert_eq!(super::initials("Grand Theft Auto V"), "GT");
    }
}
