//! Visual theme: dark and light palettes with a mint accent.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const ACCENT: Color32 = Color32::from_rgb(0x1e, 0xd6, 0xa0);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x12, 0x8a, 0x68);
pub const RED: Color32 = Color32::from_rgb(0xef, 0x5a, 0x5a);
pub const YELLOW: Color32 = Color32::from_rgb(0xf2, 0xc0, 0x4b);
pub const ORANGE: Color32 = Color32::from_rgb(0xf0, 0x8a, 0x4b);

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub code_bg: Color32,
    pub add_bg: Color32,
    pub del_bg: Color32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color32::from_rgb(0x0e, 0x10, 0x12),
            panel: Color32::from_rgb(0x14, 0x17, 0x1a),
            card: Color32::from_rgb(0x1b, 0x1f, 0x23),
            border: Color32::from_rgb(0x2a, 0x2f, 0x35),
            text: Color32::from_rgb(0xe6, 0xe8, 0xea),
            muted: Color32::from_rgb(0x8b, 0x93, 0x9c),
            code_bg: Color32::from_rgb(0x11, 0x13, 0x16),
            add_bg: Color32::from_rgb(0x12, 0x33, 0x26),
            del_bg: Color32::from_rgb(0x3a, 0x18, 0x1b),
        }
    } else {
        Palette {
            bg: Color32::from_rgb(0xf7, 0xf8, 0xf9),
            panel: Color32::from_rgb(0xff, 0xff, 0xff),
            card: Color32::from_rgb(0xf0, 0xf2, 0xf4),
            border: Color32::from_rgb(0xd9, 0xdd, 0xe1),
            text: Color32::from_rgb(0x1d, 0x21, 0x26),
            muted: Color32::from_rgb(0x5f, 0x68, 0x72),
            code_bg: Color32::from_rgb(0xf3, 0xf4, 0xf6),
            add_bg: Color32::from_rgb(0xdc, 0xf5, 0xe9),
            del_bg: Color32::from_rgb(0xfb, 0xe2, 0xe2),
        }
    }
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    let p = palette(dark);
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.code_bg;
    v.faint_bg_color = p.card;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
        w.corner_radius = CornerRadius::same(7);
    }
    v.widgets.inactive.weak_bg_fill = p.card;
    v.widgets.inactive.bg_fill = p.card;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.hovered.weak_bg_fill = p.border;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_DIM);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
    });
}
