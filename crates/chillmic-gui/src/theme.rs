//! "Channel strip" palette and egui style. See DESIGN.md.

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke};

pub const ROOM: Color32 = Color32::from_rgb(0x0E, 0x10, 0x13);
pub const ROOM_LIFT: Color32 = Color32::from_rgb(0x19, 0x1C, 0x21);
pub const CHASSIS: Color32 = Color32::from_rgb(0x1B, 0x1E, 0x23);
pub const CAP: Color32 = Color32::from_rgb(0x24, 0x28, 0x2E);
pub const EDGE: Color32 = Color32::from_rgb(0x2C, 0x31, 0x38);
pub const RECESS: Color32 = Color32::from_rgb(0x0C, 0x0E, 0x11);
pub const SILK: Color32 = Color32::from_rgb(0x7D, 0x85, 0x90);
pub const INK: Color32 = Color32::from_rgb(0xE6, 0xE9, 0xED);
pub const MINT: Color32 = Color32::from_rgb(0x4B, 0xE3, 0xB0);
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xB5, 0x44);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x5D, 0x5D);
pub const UNLIT: Color32 = Color32::from_rgb(0x22, 0x26, 0x2C);

/// Design canvas the whole UI is laid out on, then scaled to the window.
pub const CANVAS: egui::Vec2 = egui::vec2(760.0, 640.0);

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn prop(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn apply(ctx: &egui::Context) {
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    let mut style = (*ctx.global_style()).clone();
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = ROOM;
    v.window_fill = CHASSIS;
    v.extreme_bg_color = RECESS;
    v.override_text_color = Some(INK);
    v.hyperlink_color = AMBER;
    v.selection.bg_fill = MINT.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, MINT);
    v.window_stroke = Stroke::new(1.0, EDGE);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(10);

    let radius = CornerRadius::same(9);
    let w = &mut v.widgets;
    for (state, stroke) in [
        (&mut w.inactive, EDGE),
        (&mut w.hovered, MINT.gamma_multiply(0.55)),
        (&mut w.active, MINT),
        (&mut w.open, MINT.gamma_multiply(0.7)),
    ] {
        state.bg_fill = RECESS;
        state.weak_bg_fill = RECESS;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.corner_radius = radius;
        state.fg_stroke = Stroke::new(1.5, INK);
        state.expansion = 0.0;
    }
    w.noninteractive.bg_stroke = Stroke::new(1.0, EDGE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, SILK);

    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    style.spacing.interact_size.y = 38.0;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.text_styles.insert(egui::TextStyle::Button, prop(14.0));
    style.text_styles.insert(egui::TextStyle::Body, prop(14.0));
    ctx.set_global_style(style);
}

/// Blend `a` toward `b` by `t` (0..1), in gamma space; good enough for UI.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}
