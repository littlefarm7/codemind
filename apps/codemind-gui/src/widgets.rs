//! Custom widgets: logo, circular gauges, cards, badges, diffs.

use crate::theme::{self, Palette, ACCENT};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Sense, Stroke, Ui, Vec2};
use std::f32::consts::PI;

/// CodeMind mark: a ring with code chevrons (original design).
pub fn logo(ui: &mut Ui, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_logo(ui.painter(), rect.center(), size);
    resp
}

pub fn paint_logo(p: &egui::Painter, c: Pos2, size: f32) {
    let r = size * 0.42;
    let w = (size * 0.08).max(1.5);
    // ring with a gap (like an open circuit)
    let n = 48;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = PI * 0.35 + (2.0 * PI - 0.7 * PI / 2.0) * i as f32 / n as f32;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(w, ACCENT)));
    p.circle_filled(Pos2::new(c.x + r * (PI * 0.35).cos(), c.y + r * (PI * 0.35).sin()), w * 0.9, ACCENT);
    // chevrons < >
    let s = size * 0.15;
    let l = vec![Pos2::new(c.x - s * 0.4, c.y - s), Pos2::new(c.x - s * 1.4, c.y), Pos2::new(c.x - s * 0.4, c.y + s)];
    let rr = vec![Pos2::new(c.x + s * 0.4, c.y - s), Pos2::new(c.x + s * 1.4, c.y), Pos2::new(c.x + s * 0.4, c.y + s)];
    p.add(egui::Shape::line(l, Stroke::new(w, ACCENT)));
    p.add(egui::Shape::line(rr, Stroke::new(w, ACCENT)));
}

/// RGBA window icon rendered from the same geometry.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let c = s / 2.0;
    let r = s * 0.30;
    let w = s * 0.06;
    let radius = s * 0.22;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // rounded square background
            let dx = (fx - c).abs() - (c - radius - 1.0);
            let dy = (fy - c).abs() - (c - radius - 1.0);
            let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() - radius;
            let i = ((y * size + x) * 4) as usize;
            if outside > 0.0 {
                continue;
            }
            let mut col = [0x10u8, 0x16, 0x15, 255];
            let d = ((fx - c).powi(2) + (fy - c).powi(2)).sqrt();
            let ang = (fy - c).atan2(fx - c);
            let in_gap = ang > -0.2 * PI && ang < 0.35 * PI * 0.5;
            let on_ring = (d - r).abs() < w && !in_gap;
            // chevrons: distance to segments
            let sg = s * 0.11;
            let seg = |ax: f32, ay: f32, bx: f32, by: f32| {
                let (px_, py_) = (fx - ax, fy - ay);
                let (vx, vy) = (bx - ax, by - ay);
                let t = ((px_ * vx + py_ * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
                ((px_ - vx * t).powi(2) + (py_ - vy * t).powi(2)).sqrt()
            };
            let chev = [
                seg(c - sg * 0.4, c - sg, c - sg * 1.4, c),
                seg(c - sg * 1.4, c, c - sg * 0.4, c + sg),
                seg(c + sg * 0.4, c - sg, c + sg * 1.4, c),
                seg(c + sg * 1.4, c, c + sg * 0.4, c + sg),
            ]
            .iter()
            .cloned()
            .fold(f32::MAX, f32::min);
            if on_ring || chev < w * 0.8 {
                col = [0x1e, 0xd6, 0xa0, 255];
            }
            px[i..i + 4].copy_from_slice(&col);
        }
    }
    px
}

/// Circular gauge (0..=1) with a label and value.
pub fn gauge(ui: &mut Ui, pal: &Palette, label: &str, value: &str, frac: f32, color: Color32) {
    let size = 74.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.42;
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        let n = 40;
        (0..=n)
            .map(|i| {
                let a = from + (to - from) * i as f32 / n as f32;
                Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
            })
            .collect()
    };
    let start = PI * 0.75;
    let full = PI * 1.5;
    p.add(egui::Shape::line(arc(start, start + full), Stroke::new(5.0_f32, pal.border)));
    let f = frac.clamp(0.0, 1.0);
    if f > 0.001 {
        p.add(egui::Shape::line(arc(start, start + full * f), Stroke::new(5.0_f32, color)));
    }
    p.text(Pos2::new(c.x, c.y - 9.0), Align2::CENTER_CENTER, label, FontId::proportional(11.0), pal.muted);
    p.text(Pos2::new(c.x, c.y + 8.0), Align2::CENTER_CENTER, value, FontId::proportional(15.0), pal.text);
}

pub fn gauge_color(f: f32) -> Color32 {
    if f > 0.85 {
        theme::RED
    } else if f > 0.6 {
        theme::YELLOW
    } else {
        ACCENT
    }
}

pub fn card<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn badge(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::new().fill(color.gamma_multiply(0.18)).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
        ui.label(egui::RichText::new(text).color(color).size(11.5));
    });
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(15.0).strong());
}

/// Colored unified diff.
pub fn diff_view(ui: &mut Ui, pal: &Palette, diff: &str, max_lines: usize) {
    egui::Frame::new().fill(pal.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (i, line) in diff.lines().enumerate() {
            if i >= max_lines {
                ui.label(egui::RichText::new(format!("… mais {} linhas", diff.lines().count() - max_lines)).color(pal.muted).monospace());
                break;
            }
            let (bg, fg) = if line.starts_with("+++") || line.starts_with("---") {
                (Color32::TRANSPARENT, pal.muted)
            } else if line.starts_with('+') {
                (pal.add_bg, pal.text)
            } else if line.starts_with('-') {
                (pal.del_bg, pal.text)
            } else if line.starts_with("@@") {
                (Color32::TRANSPARENT, Color32::from_rgb(0x5a, 0xa9, 0xe6))
            } else {
                (Color32::TRANSPARENT, pal.muted)
            };
            egui::Frame::new().fill(bg).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(line).monospace().size(12.0).color(fg));
            });
        }
    });
}

pub fn code_view(ui: &mut Ui, pal: &Palette, text: &str) {
    egui::Frame::new().fill(pal.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut job = String::new();
        for (i, l) in text.lines().enumerate() {
            job.push_str(&format!("{:>5}  {}\n", i + 1, l));
        }
        ui.add(egui::Label::new(egui::RichText::new(job).monospace().size(12.5)).selectable(true));
    });
}

pub fn muted(ui: &mut Ui, pal: &Palette, t: impl Into<String>) -> egui::Response {
    ui.label(egui::RichText::new(t.into()).color(pal.muted))
}

pub fn primary_button(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(egui::RichText::new(text).color(Color32::from_rgb(0x06, 0x1a, 0x14)).strong()).fill(ACCENT))
}

/// Monospace block without line numbers (selectable).
pub fn code_block(ui: &mut Ui, pal: &Palette, text: &str) {
    egui::Frame::new().fill(pal.code_bg).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(egui::RichText::new(text.trim_end()).monospace().size(12.0)).selectable(true).wrap());
    });
}

/// Left-aligned sidebar entry with hover/selected background.
pub fn nav_item(ui: &mut Ui, pal: &Palette, icon: &str, text: &str, selected: bool, height: f32) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected || resp.hovered() {
            let fill = if selected { crate::theme::ACCENT.gamma_multiply(0.16) } else { pal.card };
            p.rect_filled(rect, 6.0, fill);
        }
        let color = if selected { crate::theme::ACCENT } else { pal.text };
        let font = egui::FontId::proportional(13.5);
        p.text(rect.left_center() + egui::vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, icon, font.clone(), color);
        p.text(rect.left_center() + egui::vec2(34.0, 0.0), egui::Align2::LEFT_CENTER, text, font, color);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
