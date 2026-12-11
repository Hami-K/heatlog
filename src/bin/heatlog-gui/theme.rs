//! Every colour, font and spacing the app uses. Screens ask for a token
//! (`pal(ui).accent`, `font::heading(22.0)`) and never name a colour, so
//! the light and dark themes cannot drift apart screen by screen.
//!
//! Contrast: text tokens are at least 4.5:1 against every surface in the
//! dark theme. In the light theme the accent, amber and green tokens only
//! reach that on cards (white), so coloured text is only ever drawn on a
//! card; elsewhere colour is a dot, a line or a fill beside plain text.

use eframe::egui::{self, Color32, FontData, FontFamily, FontId, Rounding, Stroke, Theme};

pub struct Palette {
    pub bg: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    /// Hover, pressed and inset surfaces.
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub record: Color32,
    pub amber: Color32,
    pub cool: Color32,
    pub green: Color32,
    /// The empty part of a bar or a gauge.
    pub track: Color32,
}

pub const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const DARK: Palette = Palette {
    bg: hex(0x110E0D),
    sidebar: hex(0x161210),
    card: hex(0x1C1715),
    raised: hex(0x262019),
    border: hex(0x302824),
    text: hex(0xF3EDE8),
    muted: hex(0xAFA39B),
    accent: hex(0xF0703F),
    record: hex(0xC2410C),
    amber: hex(0xF2A33A),
    cool: hex(0x6FA8DC),
    green: hex(0x5BBF84),
    track: hex(0x2A2320),
};

pub const LIGHT: Palette = Palette {
    bg: hex(0xF5F1EB),
    sidebar: hex(0xEDE6DD),
    card: hex(0xFFFFFF),
    raised: hex(0xF3EDE5),
    border: hex(0xE2D9CE),
    text: hex(0x1E1916),
    muted: hex(0x5E544E),
    accent: hex(0xC2410C),
    record: hex(0xC2410C),
    amber: hex(0xA8640A),
    cool: hex(0x2F6FA8),
    green: hex(0x2E7D4F),
    track: hex(0xEFE8E0),
};

/// The palette of whichever theme is showing.
pub fn pal(ui: &egui::Ui) -> &'static Palette {
    of(ui.visuals().dark_mode)
}

pub fn pal_ctx(ctx: &egui::Context) -> &'static Palette {
    of(ctx.style().visuals.dark_mode)
}

fn of(dark: bool) -> &'static Palette {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// Temperatures, cool to hot. Used for temperatures only: usage and
/// speed are not heat, so they never borrow these colours.
const HEAT: [Color32; 5] = [
    hex(0x4C8FD6),
    hex(0x8FB3C9),
    hex(0xE9A23B),
    hex(0xE0582A),
    hex(0xB3261A),
];

/// The heat scale's colour at `frac` (0 = cool end, 1 = hot end).
pub fn heat_color(frac: f32) -> Color32 {
    let x = frac.clamp(0.0, 1.0) * (HEAT.len() - 1) as f32;
    let i = (x.floor() as usize).min(HEAT.len() - 2);
    lerp(HEAT[i], HEAT[i + 1], x - i as f32)
}

/// The range the heat scale spans, in °C.
pub const HEAT_FROM_C: f64 = 30.0;
pub const HEAT_TO_C: f64 = 100.0;

/// Where a temperature sits on the heat scale.
pub fn temp_frac(celsius: f64) -> f32 {
    ((celsius - HEAT_FROM_C) / (HEAT_TO_C - HEAT_FROM_C)) as f32
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

/// The three theme choices, as written in the config.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    System,
    Light,
    Dark,
}

impl Choice {
    pub const ALL: [(Choice, &'static str); 3] = [
        (Choice::System, "System"),
        (Choice::Light, "Light"),
        (Choice::Dark, "Dark"),
    ];

    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "light" => Choice::Light,
            "dark" => Choice::Dark,
            _ => Choice::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Choice::System => "system",
            Choice::Light => "light",
            Choice::Dark => "dark",
        }
    }

    /// Applies the choice. "System" hands the decision to egui, which
    /// follows Windows' setting and switches when Windows does.
    pub fn apply(self, ctx: &egui::Context) {
        ctx.set_theme(match self {
            Choice::System => egui::ThemePreference::System,
            Choice::Light => egui::ThemePreference::Light,
            Choice::Dark => egui::ThemePreference::Dark,
        });
    }
}

/// Font families beyond egui's two built-in ones. Inter 400 is
/// `Proportional` and JetBrains Mono 500 is `Monospace`.
pub mod font {
    use super::{FontFamily, FontId};

    fn named(size: f32, name: &'static str) -> FontId {
        FontId::new(size, FontFamily::Name(name.into()))
    }

    /// Inter 400: running text.
    pub fn body(size: f32) -> FontId {
        FontId::proportional(size)
    }
    /// Inter 500: labels that need a little weight.
    pub fn medium(size: f32) -> FontId {
        named(size, "inter-500")
    }
    /// Inter 600: emphasis inside running text.
    pub fn semibold(size: f32) -> FontId {
        named(size, "inter-600")
    }
    /// Space Grotesk 600: titles.
    pub fn heading(size: f32) -> FontId {
        named(size, "grotesk-600")
    }
    /// Space Grotesk 500: the logo and small headings.
    pub fn heading_medium(size: f32) -> FontId {
        named(size, "grotesk-500")
    }
    /// Space Grotesk 700: the one big number a panel is about.
    pub fn display(size: f32) -> FontId {
        named(size, "grotesk-700")
    }
    /// JetBrains Mono 500: every number, so a changing value keeps its
    /// width instead of jittering.
    pub fn mono(size: f32) -> FontId {
        FontId::monospace(size)
    }
    /// JetBrains Mono 600: big readouts.
    pub fn mono_bold(size: f32) -> FontId {
        named(size, "mono-600")
    }
}

/// Fonts are bundled in the exe (no download, nothing installed), cut
/// down to Latin. Their licences are in assets/fonts.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let files: [(&str, &'static [u8]); 8] = [
        (
            "inter-400",
            include_bytes!("../../../assets/fonts/Inter-400.ttf"),
        ),
        (
            "inter-500",
            include_bytes!("../../../assets/fonts/Inter-500.ttf"),
        ),
        (
            "inter-600",
            include_bytes!("../../../assets/fonts/Inter-600.ttf"),
        ),
        (
            "grotesk-500",
            include_bytes!("../../../assets/fonts/SpaceGrotesk-500.ttf"),
        ),
        (
            "grotesk-600",
            include_bytes!("../../../assets/fonts/SpaceGrotesk-600.ttf"),
        ),
        (
            "grotesk-700",
            include_bytes!("../../../assets/fonts/SpaceGrotesk-700.ttf"),
        ),
        (
            "mono-500",
            include_bytes!("../../../assets/fonts/JetBrainsMono-500.ttf"),
        ),
        (
            "mono-600",
            include_bytes!("../../../assets/fonts/JetBrainsMono-600.ttf"),
        ),
    ];
    for (name, bytes) in files {
        fonts
            .font_data
            .insert(name.to_string(), FontData::from_static(bytes));
    }
    // egui's own fonts stay behind ours as a fallback, for characters the
    // Latin cut leaves out (a program name in another script).
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |first: &str| -> Vec<String> {
        std::iter::once(first.to_string())
            .chain(fallbacks.iter().cloned())
            .collect()
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family("inter-400"));
    let mono_fallbacks = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    fonts.families.insert(
        FontFamily::Monospace,
        std::iter::once("mono-500".to_string())
            .chain(mono_fallbacks)
            .collect(),
    );
    for name in [
        "inter-500",
        "inter-600",
        "grotesk-500",
        "grotesk-600",
        "grotesk-700",
        "mono-600",
    ] {
        fonts
            .families
            .insert(FontFamily::Name(name.into()), family(name));
    }
    fonts
}

/// Corner radius of cards, and of the controls inside them.
pub const CARD_ROUNDING: f32 = 14.0;
pub const CONTROL_ROUNDING: f32 = 8.0;
/// Space between cards, and inside them.
pub const GAP: f32 = 16.0;
pub const PAD: f32 = 20.0;

/// Installs fonts and both themes' styles, then the user's choice.
pub fn install(ctx: &egui::Context, choice: Choice) {
    ctx.set_fonts(fonts());
    for (theme, p) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| {
            use egui::TextStyle;
            style.text_styles = [
                (TextStyle::Small, font::body(12.0)),
                (TextStyle::Body, font::body(14.0)),
                (TextStyle::Button, font::medium(14.0)),
                (TextStyle::Heading, font::heading(22.0)),
                (TextStyle::Monospace, font::mono(13.0)),
            ]
            .into();
            // Text is read, not selected: the I-beam belongs in text fields only.
            style.interaction.selectable_labels = false;
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.spacing.button_padding = egui::vec2(14.0, 7.0);
            style.spacing.interact_size.y = 30.0;
            // Dialogs: room around their text and buttons.
            style.spacing.window_margin = egui::Margin::same(PAD);

            let v = &mut style.visuals;
            v.panel_fill = p.bg;
            v.window_fill = p.card;
            v.window_stroke = Stroke::new(1.0_f32, p.border);
            v.window_rounding = Rounding::same(CARD_ROUNDING);
            v.menu_rounding = Rounding::same(CONTROL_ROUNDING);
            v.extreme_bg_color = p.raised;
            v.faint_bg_color = p.raised;
            v.code_bg_color = p.raised;
            v.hyperlink_color = p.accent;
            v.warn_fg_color = p.amber;
            v.error_fg_color = p.accent;
            v.selection.bg_fill = p.accent.gamma_multiply(0.35);
            v.selection.stroke = Stroke::new(1.0_f32, p.accent);

            let w = &mut v.widgets;
            w.noninteractive.bg_fill = p.card;
            w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
            w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
            // egui draws weak text halfway between the text colour and
            // this fill, so this is the fill that lands it on `muted`.
            w.noninteractive.weak_bg_fill = mirror(p.text, p.muted);
            button_states(w, p, p.raised, p.border);
            for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                state.fg_stroke = Stroke::new(1.0_f32, p.text);
                state.rounding = Rounding::same(CONTROL_ROUNDING);
            }
            w.noninteractive.rounding = Rounding::same(CONTROL_ROUNDING);
        });
    }
    choice.apply(ctx);
}

/// How far a hovered button is drawn beyond its own edges, in points.
pub const HOVER_GROW: f32 = 1.5;

/// Every button's looks, in one place. Hover tints it and draws it a little
/// bigger (egui's expansion: only the painting grows, so nothing beside it
/// moves); a press darkens it, back at its own size. Disabled buttons get
/// no hover or press from egui and are drawn faded.
pub fn button_states(w: &mut egui::style::Widgets, p: &Palette, fill: Color32, stroke: Color32) {
    let (hover, press) = hover_press(p, fill);
    for (state, fill, grow) in [
        (&mut w.inactive, fill, 0.0),
        (&mut w.hovered, hover, HOVER_GROW),
        (&mut w.active, press, 0.0),
        (&mut w.open, hover, 0.0),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0_f32, stroke);
        state.expansion = grow;
    }
}

fn hover_press(p: &Palette, fill: Color32) -> (Color32, Color32) {
    // A button with no fill of its own (a trash can) lights up raised.
    if fill.a() == 0 {
        (p.raised, p.border)
    } else {
        (lerp(fill, p.text, 0.10), lerp(fill, Color32::BLACK, 0.15))
    }
}

/// The same looks for a button painted by hand: its fill now, and how far
/// to draw it beyond its rect.
pub fn painted_look(p: &Palette, fill: Color32, response: &egui::Response) -> (Color32, f32) {
    let (hover, press) = hover_press(p, fill);
    if response.is_pointer_button_down_on() {
        (press, 0.0)
    } else if response.hovered() {
        (hover, HOVER_GROW)
    } else {
        (fill, 0.0)
    }
}

/// The colour that sits as far beyond `mid` as `from` sits before it.
fn mirror(from: Color32, mid: Color32) -> Color32 {
    let c = |a: u8, m: u8| (2 * i32::from(m) - i32::from(a)).clamp(0, 255) as u8;
    Color32::from_rgb(
        c(from.r(), mid.r()),
        c(from.g(), mid.g()),
        c(from.b(), mid.b()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_text_lands_on_the_muted_token() {
        for p in [&DARK, &LIGHT] {
            let weak = egui::ecolor::tint_color_towards(p.text, mirror(p.text, p.muted));
            for (a, b) in [
                (weak.r(), p.muted.r()),
                (weak.g(), p.muted.g()),
                (weak.b(), p.muted.b()),
            ] {
                assert!(a.abs_diff(b) <= 1, "{weak:?} vs {:?}", p.muted);
            }
        }
    }

    #[test]
    fn the_heat_scale_runs_cool_to_hot() {
        assert_eq!(heat_color(0.0), HEAT[0]);
        assert_eq!(heat_color(1.0), HEAT[4]);
        assert_eq!(heat_color(0.5), HEAT[2]);
        assert_eq!(heat_color(-3.0), HEAT[0]);
        assert!((temp_frac(65.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_unknown_theme_falls_back_to_following_windows() {
        assert!(Choice::parse("Dark") == Choice::Dark);
        assert!(Choice::parse("") == Choice::System);
        assert!(Choice::parse("purple") == Choice::System);
    }
}
