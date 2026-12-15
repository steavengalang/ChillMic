//! Hand-painted hardware controls for the channel strip.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    self, text::LayoutJob, Align2, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, TextFormat, Ui, Vec2,
};

use crate::i18n::Lang;
use crate::theme::*;

pub fn level_to_fill(peak: f32) -> f32 {
    let db = 20.0 * peak.max(1e-6).log10();
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let n = (((a1 - a0).abs() * r) / 4.0).ceil().max(8.0) as usize;
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            c + r * Vec2::angled(a)
        })
        .collect()
}

/// Soft radial light behind the module, darkening toward the window edges.
pub fn room(painter: &Painter, rect: Rect, focus: Pos2) {
    painter.rect_filled(rect, 0.0, ROOM);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(focus, ROOM_LIFT);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let steps = 16;
    for side in 0..4 {
        let (a, b) = (corners[side], corners[(side + 1) % 4]);
        for s in 0..steps {
            mesh.colored_vertex(a.lerp(b, s as f32 / steps as f32), ROOM);
        }
    }
    let ring = (4 * steps) as u32;
    for i in 0..ring {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % ring);
    }
    painter.add(Shape::mesh(mesh));
}

/// The module face: drop shadow, body, bevel highlight and four screws.
pub fn chassis(painter: &Painter, rect: Rect) {
    for (grow, alpha) in [(18.0, 18u8), (10.0, 28), (4.0, 40)] {
        painter.rect_filled(
            rect.expand(grow).translate(egui::vec2(0.0, grow * 0.6)),
            CornerRadius::same((22.0 + grow) as u8),
            Color32::from_black_alpha(alpha),
        );
    }
    painter.rect_filled(rect, CornerRadius::same(22), CHASSIS);
    painter.rect_stroke(rect, CornerRadius::same(22), Stroke::new(1.0, EDGE), StrokeKind::Inside);
    // Top bevel catch-light.
    painter.line_segment(
        [rect.left_top() + egui::vec2(24.0, 1.5), rect.right_top() + egui::vec2(-24.0, 1.5)],
        Stroke::new(1.0, Color32::from_white_alpha(14)),
    );
    for c in [
        rect.left_top() + egui::vec2(14.0, 14.0),
        rect.right_top() + egui::vec2(-14.0, 14.0),
        rect.left_bottom() + egui::vec2(14.0, -14.0),
        rect.right_bottom() + egui::vec2(-14.0, -14.0),
    ] {
        painter.circle_filled(c, 4.0, RECESS);
        painter.circle_stroke(c, 4.0, Stroke::new(1.0, EDGE));
        painter.line_segment([c + egui::vec2(-2.2, -1.2), c + egui::vec2(2.2, 1.2)], Stroke::new(1.0, EDGE));
    }
}

/// Recessed horizontal groove separating sections.
pub fn groove(painter: &Painter, x0: f32, x1: f32, y: f32) {
    painter.line_segment([egui::pos2(x0, y), egui::pos2(x1, y)], Stroke::new(1.0, RECESS));
    painter.line_segment(
        [egui::pos2(x0, y + 1.0), egui::pos2(x1, y + 1.0)],
        Stroke::new(1.0, Color32::from_white_alpha(8)),
    );
}

/// Silkscreen label: small, uppercase, letter-spaced.
pub fn silk(painter: &Painter, pos: Pos2, anchor: Align2, text: &str, size: f32, color: Color32) -> Rect {
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat { font_id: prop(size), color, extra_letter_spacing: size * 0.16, ..Default::default() },
    );
    let galley = painter.layout_job(job);
    let rect = anchor.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

pub fn status_led(painter: &Painter, c: Pos2, color: Color32, lit: bool) {
    if lit {
        for (r, a) in [(9.0, 0.10), (6.5, 0.22)] {
            painter.circle_filled(c, r, color.gamma_multiply(a));
        }
        painter.circle_filled(c, 4.0, color);
        painter.circle_filled(c + egui::vec2(-1.2, -1.2), 1.3, Color32::from_white_alpha(140));
    } else {
        painter.circle_filled(c, 4.0, UNLIT);
        painter.circle_stroke(c, 4.0, Stroke::new(1.0, RECESS));
    }
}

/// Big power button inside a well ringed by an LED level ring.
/// `glow` is the eased ON amount (0..1).
pub fn power_button(ui: &mut Ui, c: Pos2, glow: f32, level_fill: f32, state: &str, hint: &str) -> Response {
    let well_r = 104.0;
    let cap_r = 70.0;
    let rect = Rect::from_center_size(c, Vec2::splat(cap_r * 2.0));
    let resp = ui
        .interact(rect, ui.scope_id().with("power"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hint);
    let p = ui.painter();

    p.circle_filled(c, well_r, RECESS);
    p.circle_stroke(c, well_r, Stroke::new(1.0, Color32::from_white_alpha(10)));

    // LED ring: 48 dots, clockwise from 12 o'clock.
    let dots = 48;
    let lit = (level_fill * dots as f32).round() as usize;
    for i in 0..dots {
        let a = -PI / 2.0 + TAU * i as f32 / dots as f32;
        let pos = c + 90.0 * Vec2::angled(a);
        let on = glow > 0.01 && i < lit;
        let color = if on {
            let t = i as f32 / dots as f32;
            if t > 0.95 { RED } else if t > 0.8 { AMBER } else { MINT }
        } else {
            UNLIT
        };
        p.circle_filled(pos, 2.6, color);
    }

    // Glow behind the cap.
    if glow > 0.0 {
        for (r, a) in [(cap_r + 14.0, 0.06), (cap_r + 8.0, 0.12), (cap_r + 3.0, 0.22)] {
            p.circle_filled(c, r, MINT.gamma_multiply(a * glow));
        }
    }
    let hover = resp.hovered() as u8 as f32;
    let press = resp.is_pointer_button_down_on() as u8 as f32;
    let cap = mix(CAP, Color32::from_rgb(0x2B, 0x30, 0x37), hover * 0.6 - press * 0.4);
    p.circle_filled(c + egui::vec2(0.0, 2.0), cap_r, Color32::from_black_alpha(90));
    p.circle_filled(c, cap_r, cap);
    p.circle_stroke(c, cap_r, Stroke::new(1.5, mix(EDGE, MINT, glow * 0.8)));
    p.add(Shape::line(arc(c, cap_r - 3.0, -PI * 0.85, -PI * 0.15), Stroke::new(1.0, Color32::from_white_alpha(16))));

    // Power glyph.
    let glyph = mix(SILK, MINT, glow);
    let gc = c + egui::vec2(0.0, -10.0);
    let gr = 17.0;
    p.add(Shape::line(arc(gc, gr, -PI / 2.0 + 0.6, 1.5 * PI - 0.6), Stroke::new(3.5, glyph)));
    p.line_segment([gc + egui::vec2(0.0, -gr - 4.0), gc + egui::vec2(0.0, -3.0)], Stroke::new(3.5, glyph));
    silk(p, c + egui::vec2(0.0, 30.0), Align2::CENTER_CENTER, state, 12.5, mix(SILK, INK, glow));
    resp
}

/// Rotary knob, `t` in 0..1. 270 degree sweep from 7:30 to 4:30.
pub fn knob(ui: &mut Ui, c: Pos2, t: &mut f32, hint: &str) -> Response {
    let r = 44.0;
    let rect = Rect::from_center_size(c, Vec2::splat(r * 2.0 + 20.0));
    let mut resp = ui
        .interact(rect, ui.scope_id().with("knob"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text(hint);
    let before = *t;
    if resp.dragged() {
        *t -= resp.drag_delta().y * 0.006;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        *t += scroll * 0.0025;
    }
    if resp.double_clicked() {
        *t = 1.0;
    }
    *t = t.clamp(0.0, 1.0);
    if *t != before {
        resp.mark_changed();
    }

    let p = ui.painter();
    let a0 = 0.75 * PI;
    let sweep = 1.5 * PI;
    let a = a0 + sweep * *t;
    p.circle_filled(c, r + 16.0, RECESS);
    p.add(Shape::line(arc(c, r + 9.0, a0, a0 + sweep), Stroke::new(5.0, UNLIT)));
    if *t > 0.0 {
        p.add(Shape::line(arc(c, r + 9.0, a0, a), Stroke::new(5.0, MINT)));
    }
    // Tick marks.
    for i in 0..=10 {
        let ta = a0 + sweep * i as f32 / 10.0;
        let (i0, i1) = (r + 15.0, r + 19.0);
        p.line_segment([c + i0 * Vec2::angled(ta), c + i1 * Vec2::angled(ta)], Stroke::new(1.0, SILK.gamma_multiply(0.6)));
    }
    let active = resp.hovered() || resp.dragged();
    p.circle_filled(c + egui::vec2(0.0, 2.0), r, Color32::from_black_alpha(90));
    p.circle_filled(c, r, if active { mix(CAP, INK, 0.05) } else { CAP });
    p.circle_stroke(c, r, Stroke::new(1.0, EDGE));
    // Knurled rim.
    for i in 0..36 {
        let ka = TAU * i as f32 / 36.0;
        p.line_segment([c + (r - 5.0) * Vec2::angled(ka), c + (r - 1.5) * Vec2::angled(ka)], Stroke::new(1.0, Color32::from_black_alpha(70)));
    }
    p.line_segment([c + (r * 0.25) * Vec2::angled(a), c + (r - 9.0) * Vec2::angled(a)], Stroke::new(3.0, INK));
    resp
}

/// Vertical LED meter ladder with peak-hold segment.
pub fn ladder(painter: &Painter, rect: Rect, fill: f32, peak_fill: f32, active: bool) {
    painter.rect_filled(rect.expand(5.0), CornerRadius::same(8), RECESS);
    let n = 24;
    let gap = 3.0;
    let seg_h = (rect.height() - gap * (n - 1) as f32) / n as f32;
    let lit = (fill * n as f32).round() as usize;
    let peak = ((peak_fill * n as f32).round() as usize).min(n);
    for i in 0..n {
        let y1 = rect.bottom() - i as f32 * (seg_h + gap);
        let seg = Rect::from_min_max(egui::pos2(rect.left(), y1 - seg_h), egui::pos2(rect.right(), y1));
        let db = -60.0 + (i + 1) as f32 * 60.0 / n as f32;
        let color = if db > -3.0 { RED } else if db > -12.0 { AMBER } else { MINT };
        let on = active && (i < lit || (peak > 0 && i + 1 == peak));
        if on {
            painter.rect_filled(seg.expand(1.5), CornerRadius::same(3), color.gamma_multiply(0.18));
            painter.rect_filled(seg, CornerRadius::same(2), color);
        } else {
            painter.rect_filled(seg, CornerRadius::same(2), UNLIT);
        }
    }
}

/// dB scale beside a ladder.
pub fn ladder_scale(painter: &Painter, rect: Rect, right_side: bool) {
    for db in [0.0f32, -12.0, -24.0, -36.0, -48.0] {
        let y = rect.bottom() - (db + 60.0) / 60.0 * rect.height();
        let (x, align) = if right_side {
            (rect.right() + 12.0, Align2::LEFT_CENTER)
        } else {
            (rect.left() - 12.0, Align2::RIGHT_CENTER)
        };
        painter.text(egui::pos2(x, y), align, format!("{}", db as i32), mono(10.0), SILK.gamma_multiply(0.8));
    }
}

/// Pill rocker switch with label. Returns clicked response.
pub fn rocker(ui: &mut Ui, origin: Pos2, on: bool, label: &str, on_color: Color32, id: &str) -> Response {
    let track = Rect::from_min_size(origin, egui::vec2(46.0, 26.0));
    let galley = ui.painter().layout_no_wrap(label.to_string(), prop(13.5), INK);
    let hit = Rect::from_min_size(origin, egui::vec2(46.0 + 12.0 + galley.size().x, 26.0));
    let resp = ui.interact(hit, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(13), RECESS);
    p.rect_stroke(track, CornerRadius::same(13), Stroke::new(1.0, if on { on_color.gamma_multiply(0.6) } else { EDGE }), StrokeKind::Inside);
    let x = if on { track.right() - 13.0 } else { track.left() + 13.0 };
    let knob = egui::pos2(x, track.center().y);
    if on {
        p.circle_filled(knob, 13.0, on_color.gamma_multiply(0.18));
    }
    p.circle_filled(knob, 9.5, if on { on_color } else { CAP });
    p.circle_stroke(knob, 9.5, Stroke::new(1.0, if on { on_color } else { EDGE }));
    let text_color = if on || resp.hovered() { INK } else { SILK };
    p.galley(egui::pos2(track.right() + 12.0, track.center().y - galley.size().y / 2.0), galley, text_color);
    resp
}

/// Recessed LCD strip with monospace text.
pub fn lcd(painter: &Painter, rect: Rect, text: &str, color: Color32) {
    painter.rect_filled(rect, CornerRadius::same(8), RECESS);
    painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, Color32::from_white_alpha(8)), StrokeKind::Inside);
    // Faint scanlines.
    let mut y = rect.top() + 3.0;
    while y < rect.bottom() - 2.0 {
        painter.line_segment([egui::pos2(rect.left() + 4.0, y), egui::pos2(rect.right() - 4.0, y)], Stroke::new(1.0, Color32::from_white_alpha(3)));
        y += 3.0;
    }
    let clipped = painter.with_clip_rect(rect.shrink(6.0));
    clipped.text(egui::pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, text, mono(12.5), color);
}

/// EN | ID segmented switch.
pub fn lang_switch(ui: &mut Ui, rect: Rect, lang: &mut Lang) -> bool {
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(8), RECESS);
    let half = rect.width() / 2.0;
    let mut changed = false;
    for (i, (l, text)) in [(Lang::En, "EN"), (Lang::Id, "ID")].into_iter().enumerate() {
        let r = Rect::from_min_size(rect.min + egui::vec2(half * i as f32, 0.0), egui::vec2(half, rect.height())).shrink(3.0);
        let resp = ui.interact(r, ui.scope_id().with(("lang", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let sel = *lang == l;
        if sel {
            p.rect_filled(r, CornerRadius::same(6), CAP);
            p.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, EDGE), StrokeKind::Inside);
        }
        let color = if sel { INK } else if resp.hovered() { INK.gamma_multiply(0.8) } else { SILK };
        silk(&p, r.center(), Align2::CENTER_CENTER, text, 11.0, color);
        if resp.clicked() && !sel {
            *lang = l;
            changed = true;
        }
    }
    changed
}

/// Square recessed button with a circular-arrow glyph. `spin` (radians)
/// rotates the glyph while a device scan is in flight.
pub fn refresh_button(ui: &mut Ui, rect: Rect, hint: &str, id: &str, spin: Option<f32>) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint);
    let p = ui.painter();
    let hot = resp.hovered();
    p.rect_filled(rect, CornerRadius::same(9), RECESS);
    p.rect_stroke(rect, CornerRadius::same(9), Stroke::new(1.0, if hot { MINT.gamma_multiply(0.55) } else { EDGE }), StrokeKind::Inside);
    let c = rect.center();
    let color = if spin.is_some() { MINT } else if hot { INK } else { SILK };
    let r = 8.0;
    let a = spin.unwrap_or(0.0);
    p.add(Shape::line(arc(c, r, a - PI * 0.35, a + PI * 1.35), Stroke::new(2.0, color)));
    let tip = c + r * Vec2::angled(a - PI * 0.35);
    let rot = |v: Vec2| Vec2::new(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos());
    p.add(Shape::convex_polygon(
        vec![tip + rot(egui::vec2(-4.5, -3.5)), tip + rot(egui::vec2(3.5, 1.0)), tip + rot(egui::vec2(-3.0, 4.0))],
        color,
        Stroke::NONE,
    ));
    resp
}

/// Thin plate with a colored edge used for setup and guidance notes.
pub fn plate(painter: &Painter, rect: Rect, accent: Color32) {
    painter.rect_filled(rect, CornerRadius::same(12), mix(CHASSIS, accent, 0.06));
    painter.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0, accent.gamma_multiply(0.45)), StrokeKind::Inside);
    let bar = Rect::from_min_size(rect.min + egui::vec2(10.0, 12.0), egui::vec2(3.0, rect.height() - 24.0));
    painter.rect_filled(bar, CornerRadius::same(2), accent);
}

/// Simple icon for the window and tray: lit ring + dot, 64x64 RGBA.
pub fn icon_rgba(on: bool) -> (Vec<u8>, u32) {
    let size = 64u32;
    let ring = if on { MINT } else { Color32::from_rgb(0x9A, 0xA1, 0xAB) };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let c = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let cover = |inner: f32, outer: f32| (d - inner + 0.5).clamp(0.0, 1.0) * (outer - d + 0.5).clamp(0.0, 1.0);
            let body = cover(-1.0, 31.0);
            let ring_a = cover(20.0, 27.0);
            let dot_a = cover(-1.0, 9.0);
            let base = CHASSIS;
            let mut col = [base.r() as f32, base.g() as f32, base.b() as f32];
            for (a, cc) in [(ring_a, ring), (dot_a, ring)] {
                for k in 0..3 {
                    let v = [cc.r(), cc.g(), cc.b()][k] as f32;
                    col[k] = col[k] + (v - col[k]) * a;
                }
            }
            out.extend_from_slice(&[col[0] as u8, col[1] as u8, col[2] as u8, (body * 255.0) as u8]);
        }
    }
    (out, size)
}
