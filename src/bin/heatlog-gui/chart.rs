//! Line charts over time, painted directly: gridlines, axis labels, a
//! shaded hot zone, shaded slowdown bands with numbered markers, and a
//! hover readout that snaps to the nearest reading. Used by the live
//! pages and the session report alike.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Ui};

use crate::kit;
use crate::theme::{font, pal};

pub struct Series<'a> {
    /// (x, value), sorted by x.
    pub points: &'a [[f64; 2]],
    pub color: Color32,
    /// Opacity of the fill under the line; 0 for a bare line.
    pub fill: f32,
    /// "GPU 74 °C" for a value, in the hover readout.
    pub phrase: &'a dyn Fn(f64) -> String,
}

/// A shaded stretch of the x axis, with an optional numbered marker.
pub struct Band {
    pub from: f64,
    pub to: f64,
    pub color: Color32,
    pub number: Option<usize>,
}

pub struct Chart<'a> {
    pub height: f32,
    pub x: (f64, f64),
    pub y: (f64, f64),
    pub series: Vec<Series<'a>>,
    pub x_ticks: Vec<f64>,
    pub x_label: &'a dyn Fn(f64) -> String,
    /// Empty for no y labels (gridlines are still drawn at these).
    pub y_ticks: Vec<f64>,
    pub y_label: Option<&'a dyn Fn(f64) -> String>,
    pub hot_from: Option<f64>,
    pub bands: Vec<Band>,
    /// How the hover readout names an x position: "12 s ago", "21:40".
    pub when: &'a dyn Fn(f64) -> String,
}

/// What a click on the chart picked.
pub enum Click {
    /// A band's numbered marker.
    Marker(usize),
    /// The reading nearest the pointer, by its x.
    At(f64),
}

/// Draws the chart; returns what was clicked, if anything.
pub fn show(ui: &mut Ui, chart: &Chart) -> Option<Click> {
    let p = pal(ui);
    let width = ui.available_width();
    let (outer, response) = ui.allocate_exact_size(egui::vec2(width, chart.height), Sense::click());
    let gutter = if chart.y_label.is_some() { 40.0 } else { 0.0 };
    let marker_room = if chart.bands.iter().any(|b| b.number.is_some()) {
        16.0
    } else {
        6.0
    };
    let plot = Rect::from_min_max(
        egui::pos2(outer.left() + gutter, outer.top() + marker_room),
        egui::pos2(outer.right() - 4.0, outer.bottom() - 24.0),
    );
    let painter = ui.painter_at(outer);
    let at = |pt: [f64; 2]| kit::to_screen(plot, chart.x, chart.y, pt);
    let x_at = |x: f64| at([x, chart.y.0]).x;
    let y_at = |y: f64| at([chart.x.0, y]).y;

    // Hot zone first, so everything else draws over it.
    if let Some(hot) = chart.hot_from.filter(|h| *h < chart.y.1) {
        let y = y_at(hot);
        painter.rect_filled(
            Rect::from_min_max(
                egui::pos2(plot.left(), plot.top()),
                egui::pos2(plot.right(), y),
            ),
            0.0,
            p.accent.gamma_multiply(0.07),
        );
        painter.add(egui::Shape::dashed_line(
            &[egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            Stroke::new(1.0_f32, p.accent.gamma_multiply(0.8)),
            5.0,
            4.0,
        ));
    }
    for tick in &chart.y_ticks {
        let y = y_at(*tick);
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            Stroke::new(1.0_f32, p.border),
        );
        if let Some(label) = chart.y_label {
            painter.text(
                egui::pos2(plot.left() - 8.0, y),
                Align2::RIGHT_CENTER,
                label(*tick),
                font::mono(11.5),
                p.muted,
            );
        }
    }
    painter.line_segment(
        [plot.left_bottom(), plot.right_bottom()],
        Stroke::new(1.0_f32, p.border),
    );

    let mut markers: Vec<(Pos2, usize)> = Vec::new();
    for band in &chart.bands {
        let x0 = x_at(band.from);
        // A one-sample stretch would otherwise be invisible.
        let x1 = x_at(band.to).max(x0 + 4.0);
        painter.rect_filled(
            Rect::from_min_max(egui::pos2(x0, plot.top()), egui::pos2(x1, plot.bottom())),
            0.0,
            band.color.gamma_multiply(0.28),
        );
        if let Some(n) = band.number {
            markers.push((egui::pos2((x0 + x1) / 2.0, plot.top()), n));
        }
    }

    for series in &chart.series {
        let points: Vec<Pos2> = series.points.iter().map(|pt| at(*pt)).collect();
        kit::line_area(&painter, &points, plot.bottom(), series.color, series.fill);
    }

    for (i, tick) in chart.x_ticks.iter().enumerate() {
        let align = match i {
            0 => Align2::LEFT_TOP,
            _ if i + 1 == chart.x_ticks.len() => Align2::RIGHT_TOP,
            _ => Align2::CENTER_TOP,
        };
        painter.text(
            egui::pos2(x_at(*tick), plot.bottom() + 8.0),
            align,
            (chart.x_label)(*tick),
            font::mono(11.5),
            p.muted,
        );
    }

    let pointer = response.hover_pos();
    let mut clicked = None;
    for (pos, n) in &markers {
        let hovered = pointer.is_some_and(|ptr| ptr.distance(*pos) <= 12.0);
        let fill = chart
            .bands
            .iter()
            .find(|b| b.number == Some(*n))
            .map_or(p.accent, |b| b.color);
        painter.circle(
            *pos,
            if hovered { 12.0 } else { 11.0 },
            fill,
            Stroke::new(2.0_f32, p.card),
        );
        painter.text(
            *pos,
            Align2::CENTER_CENTER,
            n.to_string(),
            font::semibold(12.0),
            egui::Color32::WHITE,
        );
        if hovered && response.clicked() {
            clicked = Some(Click::Marker(*n));
        }
    }

    // Snap to the nearest reading of each series under the pointer.
    if let Some(ptr) = pointer.filter(|ptr| plot.contains(*ptr)) {
        let x =
            chart.x.0 + (chart.x.1 - chart.x.0) * f64::from((ptr.x - plot.left()) / plot.width());
        let mut parts = Vec::new();
        let mut guide_x = None;
        for series in &chart.series {
            let Some(nearest) = nearest(series.points, x) else {
                continue;
            };
            let pos = at(nearest);
            guide_x.get_or_insert((pos.x, nearest[0]));
            painter.circle(pos, 4.0, series.color, Stroke::new(2.0_f32, p.card));
            parts.push((series.phrase)(nearest[1]));
        }
        if let Some((gx, data_x)) = guide_x {
            painter.line_segment(
                [egui::pos2(gx, plot.top()), egui::pos2(gx, plot.bottom())],
                Stroke::new(1.0_f32, p.muted.gamma_multiply(0.5)),
            );
            let text = format!("{}  ·  {}", (chart.when)(data_x), parts.join("  ·  "));
            kit::readout(&painter, plot, egui::pos2(gx, ptr.y), &text, p);
            if response.clicked() && clicked.is_none() {
                clicked = Some(Click::At(data_x));
            }
        }
    }
    clicked
}

/// The point whose x is closest to `x`, by binary search.
pub fn nearest(points: &[[f64; 2]], x: f64) -> Option<[f64; 2]> {
    if points.is_empty() {
        return None;
    }
    let i = points.partition_point(|pt| pt[0] < x);
    let candidates = [i.checked_sub(1), (i < points.len()).then_some(i)];
    candidates
        .into_iter()
        .flatten()
        .map(|i| points[i])
        .min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs()))
}

/// Ticks for a session's time axis, in round minutes or seconds, ending
/// on the session's own length.
pub fn time_ticks(duration: f64) -> Vec<f64> {
    let step = [10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0]
        .into_iter()
        .find(|s| duration / s <= 5.0)
        .unwrap_or(7200.0);
    let mut ticks: Vec<f64> = (0..)
        .map(|i| i as f64 * step)
        .take_while(|t| *t < duration - step * 0.4)
        .collect();
    ticks.push(duration);
    ticks
}

/// "10 min" on a long session's axis, "0:40" on a short one.
pub fn time_label(secs: f64, duration: f64) -> String {
    if secs <= 0.0 {
        "0".to_string()
    } else if duration >= 300.0 {
        format!("{:.0} min", secs / 60.0)
    } else {
        heatlog::report::fmt_time(secs as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readout_snaps_to_the_closest_reading() {
        let points = [[0.0, 1.0], [1.0, 2.0], [3.0, 4.0]];
        assert_eq!(nearest(&points, 1.9), Some([1.0, 2.0]));
        assert_eq!(nearest(&points, 2.1), Some([3.0, 4.0]));
        assert_eq!(nearest(&points, -5.0), Some([0.0, 1.0]));
        assert_eq!(nearest(&points, 99.0), Some([3.0, 4.0]));
        assert_eq!(nearest(&[], 1.0), None);
    }

    #[test]
    fn a_time_axis_ends_on_the_session_length() {
        assert_eq!(
            time_ticks(2900.0),
            vec![0.0, 600.0, 1200.0, 1800.0, 2400.0, 2900.0]
        );
        // A tick too close to the end would print on top of it.
        assert_eq!(time_ticks(1250.0), vec![0.0, 300.0, 600.0, 900.0, 1250.0]);
        assert_eq!(time_ticks(23.0), vec![0.0, 10.0, 23.0]);
    }
}
