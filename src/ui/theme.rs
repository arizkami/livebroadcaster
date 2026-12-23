//! The look of the window: rune-kit's components in dark grey (or light), after JetBrains Fleet.
//! Panels are rounded islands on a darker frame, controls are flat, and text is 12-point Inter.

use rune::{oklch, Color, El, Shadow, TextStyle};
use rune_kit::{
    BadgeMetrics, BySize, ButtonMetrics, ControlSize, DialogMetrics, FieldMetrics, IconButtonMetrics, Kit, MenuMetrics, PopupRowMetrics, SegmentedLook, SegmentedMetrics, StateColors,
};

/// Inter 4 as a variable font. Its `opsz` axis (14–32) follows the text's size in points, which
/// Rune sets for every run (`OpticalSize::Auto`); the static files Rune ships have no such axis.
pub const INTER: &[u8] = include_bytes!("../../res/fonts/InterVariable.ttf");
/// The sans and mono families.
pub const FAMILIES: (&str, &str) = ("Inter", "ui-monospace");

/// Frame showing between and around the islands.
pub const GAP: f32 = 6.0;
/// The top bar.
pub const TOP_BAR: f32 = 40.0;
/// The strip of tabs at the top of an island.
pub const HEADER: f32 = 38.0;

/// Digits of one width, for numbers that keep changing.
pub fn digits(style: TextStyle) -> TextStyle {
    TextStyle { features: "'tnum' 1", ..style }
}

fn grey(v: u8) -> Color {
    Color::srgba_u8(v, v, v, 255)
}

fn rgb(hex: u32) -> Color {
    Color::srgba_u8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255)
}

/// The greys of one appearance, from the frame up to the text.
struct Greys {
    frame: Color,
    island: Color,
    popup: Color,
    layers: [Color; 3],
    /// Lines on an island, around a control, and around what floats.
    lines: [Color; 3],
    text: [Color; 3],
    /// The picked one of a few choices.
    picked: Color,
    hover: Color,
    pressed: Color,
    accent: Color,
    accent_text: Color,
}

impl Greys {
    fn dark() -> Greys {
        Greys {
            frame: grey(0x1B),
            island: grey(0x26),
            popup: grey(0x2D),
            layers: [grey(0x33), grey(0x3F), grey(0x4D)],
            lines: [grey(0x30), grey(0x42), grey(0x4A)],
            text: [grey(0xDC), grey(0xA3), grey(0x8C)],
            picked: grey(0x3F),
            hover: Color::WHITE.alpha(0.06),
            pressed: Color::WHITE.alpha(0.11),
            accent: rgb(0x2A7DEB),
            accent_text: rgb(0x87C3FF),
        }
    }

    fn light() -> Greys {
        Greys {
            frame: grey(0xE4),
            island: grey(0xFB),
            popup: grey(0xFF),
            layers: [grey(0xEE), grey(0xDE), grey(0xC4)],
            lines: [grey(0xE2), grey(0xD0), grey(0xC6)],
            text: [grey(0x1F), grey(0x5C), grey(0x70)],
            picked: grey(0xFF),
            hover: Color::BLACK.alpha(0.05),
            pressed: Color::BLACK.alpha(0.09),
            accent: rgb(0x1F6FDE),
            accent_text: rgb(0x1A62C7),
        }
    }
}

pub fn kit(dark: bool) -> Kit {
    let g = if dark { Greys::dark() } else { Greys::light() };
    let mut k = Kit::neutral(dark);
    colors(&mut k, &g, dark);
    type_sizes(&mut k);
    metrics(&mut k, &g);
    k
}

fn colors(k: &mut Kit, g: &Greys, dark: bool) {
    let [text, muted, faint] = g.text;
    let [line, control, float] = g.lines;
    let state = |hue: f32| StateColors {
        bg: oklch(if dark { 0.31 } else { 0.95 }, 0.04, hue),
        fg: oklch(if dark { 0.78 } else { 0.48 }, 0.13, hue),
        border: oklch(if dark { 0.42 } else { 0.86 }, 0.07, hue),
        icon: oklch(if dark { 0.74 } else { 0.55 }, 0.14, hue),
    };
    let c = &mut k.c;
    (c.page, c.bg_deep, c.bg_base) = (g.frame, g.frame, g.island);
    (c.layer_01, c.layer_02, c.layer_03, c.layer_04) = (g.popup, g.layers[0], g.layers[1], g.layers[2]);
    c.bg_button_neutral = g.layers[0];
    // The one filled button of a view is the accent's blue.
    (c.bg_accent, c.bg_contrast, c.bg_icon_button_contrast) = (g.accent, g.accent, g.accent);
    (c.text_contrast, c.icon_contrast, c.submit_fg, c.submit_icon) = (Color::WHITE, Color::WHITE, Color::WHITE, Color::WHITE);
    (c.text_base, c.text_muted, c.text_faint, c.text_accent) = (text, muted, faint, g.accent_text);
    (c.icon_base, c.icon_muted, c.icon_faint, c.icon_accent) = (text, muted, faint, g.accent_text);
    (c.border_muted, c.border_weak, c.border_base, c.border_strong) = (line, line, control, float);
    (c.border_focus, c.border_active) = (g.accent, g.accent);
    (c.hover, c.pressed) = (g.hover, g.pressed);
    c.scrim = Color::BLACK.alpha(if dark { 0.45 } else { 0.25 });
    (c.success, c.warning, c.danger, c.info) = (state(150.0), state(75.0), state(25.0), state(255.0));
    // What the kit's older components call the same things.
    (c.surface_base, c.surface_weak, c.surface_disabled) = (g.layers[0], g.layers[0], g.layers[0]);
    (c.surface_raised, c.surface_raised_base) = (g.popup, g.popup);
    (c.surface_hover, c.surface_raised_hover) = (g.hover, g.hover);
    (c.border_hover, c.border_disabled, c.std_border) = (control, line, float);
    (c.text_strong, c.text_weak, c.std_text) = (text, muted, text);
    (c.icon_weaker, c.std_icon, c.std_icon_strong) = (muted, muted, text);

    // Flat: only what floats over the window casts a shadow.
    let ring = |color: Color| Shadow { spread: 1.0, color, ..Shadow::default() };
    let drop = |y: f32, blur: f32| Shadow { y, blur, color: Color::BLACK.alpha(if dark { 0.4 } else { 0.16 }), ..Shadow::default() };
    let e = &mut k.elevation;
    e.button_neutral = vec![Shadow { spread: 0.5, color: control, ..Shadow::default() }];
    e.button_contrast = Vec::new();
    e.raised = vec![drop(1.0, 3.0), ring(line)];
    e.floating = vec![drop(6.0, 18.0), ring(float)];
    e.md = e.floating.clone();
    e.overlay = vec![drop(12.0, 36.0), ring(float)];
}

fn type_sizes(k: &mut Kit) {
    let regular = |size: f32, line: f32| TextStyle::new(size, 400.0).lh(line);
    let medium = |size: f32, line: f32| TextStyle::new(size, 500.0).lh(line);
    let t = &mut k.ty;
    (t.ui, t.ui_medium, t.ui_compact) = (regular(12.0, 18.0), medium(12.0, 18.0), regular(12.0, 16.0));
    (t.small, t.small_medium) = (regular(11.0, 14.0), medium(11.0, 14.0));
    (t.text_xsmall, t.text_xsmall_medium) = (regular(12.0, 17.0), medium(12.0, 17.0));
    (t.text_small, t.text_small_medium) = (regular(12.0, 18.0), medium(12.0, 18.0));
    (t.body, t.body_medium) = (regular(13.0, 19.0), medium(13.0, 19.0));
}

fn metrics(k: &mut Kit, g: &Greys) {
    (k.radius.sm, k.radius.md, k.radius.lg, k.radius.xl) = (5.0, 6.0, 9.0, 10.0);
    let b = |height, padding_x, icon| ButtonMetrics { height, padding_x, radius: 6.0, icon };
    k.metrics.button = Some(BySize { mini: b(18.0, 6.0, 12.0), small: b(22.0, 8.0, 14.0), regular: b(26.0, 10.0, 14.0), large: b(28.0, 12.0, 16.0), extra_large: b(34.0, 16.0, 16.0) });
    let i = |size, icon| IconButtonMetrics { size, radius: 6.0, icon };
    k.metrics.icon_button = Some(BySize { mini: i(18.0, 12.0), small: i(22.0, 14.0), regular: i(26.0, 15.0), large: i(28.0, 16.0), extra_large: i(34.0, 18.0) });
    k.metrics.field = Some(FieldMetrics { height: 26.0, large_height: 30.0, ..FieldMetrics::kit(k) });
    k.metrics.popup_row = Some(PopupRowMetrics { height: 24.0, radius: 5.0, selected_fill: None });
    k.metrics.menu = Some(MenuMetrics { padding: 4.0, separator_above: 4.0, separator_below: 4.0, ..MenuMetrics::kit(k) });
    k.metrics.dialog = Some(DialogMetrics { close_button_size: Some(ControlSize::Small), ..DialogMetrics::kit(k) });
    k.metrics.badge = Some(BadgeMetrics { height: 17.0, padding_x: 5.0, radius: 4.0, ..BadgeMetrics::kit(k) });
    k.metrics.segmented = Some(SegmentedMetrics { height: 26.0, padding_x: 10.0, radius: 6.0, inset: 2.0, gap: 0.0 });
    k.metrics.segmented_look = Some(SegmentedLook { track_fill: g.frame, indicator_fill: g.picked, ..SegmentedLook::flat(k) });
}

/// The look of an island's tabs: no groove, and the open one filled.
pub fn tabs(k: &Kit) -> SegmentedLook {
    SegmentedLook { track_fill: Color::TRANSPARENT, indicator_fill: k.c.layer_02, ..SegmentedLook::flat(k) }
}

/// A panel: a rounded sheet on the frame.
pub fn island(k: &Kit, el: El) -> El {
    el.fill(k.c.bg_base).radius(k.radius.lg).border(1.0, k.c.border_muted).clip_rounded(k.radius.lg)
}

#[cfg(test)]
mod tests {
    use super::INTER;

    /// (tag, minimum, maximum) of the font's variation axes.
    fn axes(font: &[u8]) -> Vec<(String, f32, f32)> {
        let u16_at = |i: usize| u16::from_be_bytes([font[i], font[i + 1]]) as usize;
        let u32_at = |i: usize| u32::from_be_bytes([font[i], font[i + 1], font[i + 2], font[i + 3]]);
        let fvar = (0..u16_at(4)).map(|t| 12 + t * 16).find(|t| &font[*t..*t + 4] == b"fvar").map(|t| u32_at(t + 8) as usize).expect("a variable font");
        let (first, count, size) = (fvar + u16_at(fvar + 4), u16_at(fvar + 8), u16_at(fvar + 10));
        let fixed = |i: usize| u32_at(i) as i32 as f32 / 65536.0;
        (0..count).map(|a| first + a * size).map(|a| (String::from_utf8_lossy(&font[a..a + 4]).into_owned(), fixed(a + 4), fixed(a + 12))).collect()
    }

    /// Text wider than 14 points is set in its own optical size, not in the 14-point one.
    #[test]
    fn text_follows_the_optical_size() {
        let _fonts = rune::text::with_fonts(&[INTER], super::FAMILIES);
        let width = |style| rune::text::measure("LiveBroadcaster", &[], style, None).0;
        let style = rune::TextStyle::new(28.0, 400.0);
        let (auto, text, display) = (width(style), width(style.optical_size(14.0)), width(style.optical_size(28.0)));
        assert!((auto - display).abs() < 0.01 && text - auto > 1.0, "auto {auto}, 14 pt {text}, 28 pt {display}");
    }

    #[test]
    fn inter_has_optical_sizes_and_weights() {
        let axes = axes(INTER);
        assert!(axes.contains(&("opsz".into(), 14.0, 32.0)), "{axes:?}");
        assert!(axes.contains(&("wght".into(), 100.0, 900.0)), "{axes:?}");
    }
}
