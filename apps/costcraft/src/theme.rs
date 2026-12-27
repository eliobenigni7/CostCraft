//! Every colour, size and distance of the app. Pages take them from here and nowhere else.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, vec2};

/// Rows, bars and gaps, in points.
pub const ROW: f32 = 24.0;
pub const BAR: f32 = 10.0;
pub const GAP: f32 = 8.0;
pub const SECTION: f32 = 22.0;
pub const PAGE: Margin = Margin {
    left: 24,
    right: 24,
    top: 18,
    bottom: 12,
};
pub const RAIL: f32 = 148.0;
pub const TRACE: f32 = 392.0;

#[derive(Clone, Copy)]
pub struct Palette {
    pub surface: Color32,
    /// Rail, top bar and other surroundings of the page.
    pub frame: Color32,
    pub raised: Color32,
    pub field: Color32,
    pub line: Color32,
    pub line_strong: Color32,
    pub ink: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    /// Only for cost that stopped before the last tier.
    pub stopped: Color32,
    pub error: Color32,
    /// Cost in motion: bands and bars at rest.
    pub band: Color32,
}

const LIGHT: Palette = Palette {
    surface: Color32::from_rgb(0xFD, 0xFE, 0xFE),
    frame: Color32::from_rgb(0xEC, 0xF1, 0xF3),
    raised: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    field: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    line: Color32::from_rgb(0xDA, 0xE2, 0xE6),
    line_strong: Color32::from_rgb(0x74, 0x84, 0x8D),
    ink: Color32::from_rgb(0x14, 0x20, 0x27),
    weak: Color32::from_rgb(0x52, 0x62, 0x6B),
    accent: Color32::from_rgb(0x0B, 0x5C, 0x73),
    accent_soft: Color32::from_rgb(0xD3, 0xE7, 0xED),
    on_accent: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    stopped: Color32::from_rgb(0xA8, 0x44, 0x00),
    error: Color32::from_rgb(0xA8, 0x1C, 0x2B),
    band: Color32::from_rgb(0xB9, 0xCD, 0xD6),
};

const DARK: Palette = Palette {
    surface: Color32::from_rgb(0x17, 0x1D, 0x21),
    frame: Color32::from_rgb(0x10, 0x15, 0x18),
    raised: Color32::from_rgb(0x20, 0x28, 0x2D),
    field: Color32::from_rgb(0x11, 0x17, 0x1A),
    line: Color32::from_rgb(0x2D, 0x38, 0x3E),
    line_strong: Color32::from_rgb(0x6B, 0x7C, 0x85),
    ink: Color32::from_rgb(0xE8, 0xEE, 0xF0),
    weak: Color32::from_rgb(0x9F, 0xB0, 0xB8),
    accent: Color32::from_rgb(0x6C, 0xBF, 0xD4),
    accent_soft: Color32::from_rgb(0x1F, 0x41, 0x4C),
    on_accent: Color32::from_rgb(0x08, 0x1C, 0x23),
    stopped: Color32::from_rgb(0xF2, 0x9B, 0x4B),
    error: Color32::from_rgb(0xFF, 0x96, 0x9C),
    band: Color32::from_rgb(0x3A, 0x50, 0x5B),
};

pub fn palette(ui: &egui::Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

/// A colour of a chart.
pub fn paint(ui: &egui::Ui, paint: costcraft_io::Paint) -> Color32 {
    let (light, dark) = paint.rgb();
    let rgb = if ui.visuals().dark_mode { dark } else { light };
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub fn body() -> FontId {
    FontId::proportional(13.0)
}

pub fn small() -> FontId {
    FontId::proportional(11.5)
}

/// Bold with digits of equal width, for totals.
pub fn strong() -> FontId {
    FontId::new(13.0, FontFamily::Name("strong".into()))
}

/// The lettering of instruments and drawings, for headings and column titles.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    for (theme, p) in [(Theme::Light, LIGHT), (Theme::Dark, DARK)] {
        ctx.style_mut_of(theme, |style| {
            style.text_styles = [
                (TextStyle::Small, small()),
                (TextStyle::Body, body()),
                (TextStyle::Button, body()),
                (TextStyle::Monospace, body()),
                (TextStyle::Heading, display(22.0)),
            ]
            .into();
            style.interaction.selectable_labels = false;
            style.interaction.tooltip_delay = 0.35;
            style.animation_time = 0.08;

            let s = &mut style.spacing;
            s.item_spacing = vec2(GAP, 6.0);
            s.button_padding = vec2(10.0, 3.0);
            s.interact_size = vec2(24.0, ROW);
            s.menu_margin = Margin::same(6);
            s.window_margin = Margin::same(20);
            s.combo_width = 120.0;
            s.text_edit_width = 220.0;
            s.tooltip_width = 420.0;
            s.combo_height = 320.0;
            s.scroll.floating_allocated_width = 0.0;

            let v = &mut style.visuals;
            v.panel_fill = p.surface;
            v.window_fill = p.raised;
            v.window_stroke = Stroke::new(1.0, p.line_strong);
            v.window_corner_radius = CornerRadius::same(4);
            v.menu_corner_radius = CornerRadius::same(4);
            v.extreme_bg_color = p.field;
            v.text_edit_bg_color = Some(p.field);
            v.faint_bg_color = p.frame;
            v.code_bg_color = p.frame;
            v.weak_text_color = Some(p.weak);
            v.hyperlink_color = p.accent;
            v.error_fg_color = p.error;
            v.warn_fg_color = p.ink;
            v.selection.bg_fill = p.accent_soft;
            v.selection.stroke = Stroke::new(1.0, p.ink);
            v.text_cursor.stroke = Stroke::new(1.5, p.accent);

            let square = CornerRadius::same(3);
            let w = &mut v.widgets;
            for (x, fill, edge, text) in [
                (&mut w.noninteractive, p.surface, p.line, p.ink),
                (&mut w.inactive, p.raised, p.line_strong, p.ink),
                (&mut w.hovered, p.frame, p.ink, p.ink),
                (&mut w.active, p.accent_soft, p.accent, p.ink),
                (&mut w.open, p.accent_soft, p.line_strong, p.ink),
            ] {
                x.bg_fill = fill;
                x.weak_bg_fill = fill;
                x.bg_stroke = Stroke::new(1.0, edge);
                x.fg_stroke = Stroke::new(1.0, text);
                x.corner_radius = square;
                x.expansion = 0.0;
            }
            // `active` is also what a focused widget wears.
            w.active.bg_stroke = Stroke::new(2.0, p.accent);
        });
    }
}

/// Uses lettering that the system already has; the bundled fonts remain as a fallback.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, files: &[&str]| -> bool {
        let Some(bytes) = files.iter().find_map(|f| std::fs::read(f).ok()) else {
            return false;
        };
        let mut data = egui::FontData::from_owned(bytes);
        if name == "display" {
            data.tweak.coords.push("wght", 600.0);
            data.tweak.coords.push("wdth", 88.0);
        }
        fonts.font_data.insert(name.into(), data.into());
        true
    };
    let text = add(
        "text",
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
    );
    let strong = add(
        "strong",
        &[
            r"C:\Windows\Fonts\segoeuib.ttf",
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ],
    );
    let display = add(
        "display",
        &[
            r"C:\Windows\Fonts\bahnschrift.ttf",
            "/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf",
        ],
    );
    let mut fallback = fonts.families[&FontFamily::Proportional].clone();
    if text {
        fallback.insert(0, "text".into());
    }
    let mut family = |name: &str, has: bool| {
        let mut list = fallback.clone();
        if has {
            list.insert(0, name.into());
        }
        fonts.families.insert(FontFamily::Name(name.into()), list);
    };
    family("strong", strong);
    family("display", display || strong);
    if !display && strong {
        let bold = fonts.font_data["strong"].clone();
        fonts.font_data.insert("display".into(), bold);
    }
    fonts.families.insert(FontFamily::Proportional, fallback);
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let [r, g, b, _] = egui::Rgba::from(c).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_and_controls_stand_out_in_both_themes() {
        for p in [LIGHT, DARK] {
            for back in [p.surface, p.frame, p.raised, p.field, p.accent_soft] {
                for text in [p.ink, p.weak, p.accent, p.stopped, p.error] {
                    assert!(contrast(text, back) >= 4.5, "{text:?} on {back:?}");
                }
            }
            for back in [p.surface, p.frame, p.raised, p.field] {
                assert!(contrast(p.line_strong, back) >= 3.0, "edge on {back:?}");
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.ink, p.band) >= 4.5);
        }
    }
}
