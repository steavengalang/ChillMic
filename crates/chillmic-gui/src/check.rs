//! Voice check: record a few seconds, clean them, then A/B the two versions on
//! the user's own speakers or headphones. Works before any virtual cable is
//! installed, so people hear what ChillMic does in the first minute.

use std::sync::mpsc;
use std::time::Instant;

use chillmic_core::voicecheck::{compare, Comparison, Player, Recorder};
use chillmic_core::{cpal, devices};
use eframe::egui::{self, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui};

use crate::i18n::Tr;
use crate::theme::*;
use crate::widgets::{level_to_fill, silk};

pub const SECONDS: f32 = 6.0;
const COLUMNS: usize = 150;

enum Stage {
    Idle,
    Recording(Recorder),
    Cleaning(mpsc::Receiver<Result<Comparison, String>>),
    Ready(Comparison),
}

pub struct VoiceCheck {
    pub open: bool,
    stage: Stage,
    wave_original: Vec<f32>,
    wave_cleaned: Vec<f32>,
    player: Option<Player>,
    /// Last playback position, 0..=1.
    pos: f32,
    /// Which version is heard: false = original, true = cleaned.
    cleaned: bool,
    error: Option<String>,
    monitor: Option<String>,
    started: Instant,
}

impl Default for VoiceCheck {
    fn default() -> Self {
        Self {
            open: false,
            stage: Stage::Idle,
            wave_original: Vec::new(),
            wave_cleaned: Vec::new(),
            player: None,
            pos: 0.0,
            cleaned: false,
            error: None,
            monitor: None,
            started: Instant::now(),
        }
    }
}

/// Per-column peak levels (0..1 meter units) of `samples`, spread over
/// `total` samples so a partial recording fills the lane left to right.
fn columns(samples: &[f32], total: usize) -> Vec<f32> {
    let per = (total / COLUMNS).max(1);
    samples.chunks(per).map(|c| level_to_fill(c.iter().fold(0f32, |m, s| m.max(s.abs())))).collect()
}

impl VoiceCheck {
    pub fn open(&mut self) {
        self.open = true;
        if self.monitor.is_none() {
            self.monitor = devices::find_monitor_output(&cpal::default_host()).ok().map(|d| devices::name(&d));
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.player = None;
        if matches!(self.stage, Stage::Recording(_)) {
            self.stage = Stage::Idle;
        }
    }

    fn busy(&self) -> bool {
        matches!(self.stage, Stage::Recording(_) | Stage::Cleaning(_))
    }

    pub fn start_recording(&mut self, mic: Option<&str>) {
        self.record(mic);
    }

    fn record(&mut self, mic: Option<&str>) {
        self.player = None;
        self.pos = 0.0;
        self.error = None;
        self.wave_original.clear();
        self.wave_cleaned.clear();
        let host = cpal::default_host();
        let result = devices::find_input(&host, mic).and_then(|d| Recorder::start(&d, SECONDS));
        match result {
            Ok(r) => {
                self.stage = Stage::Recording(r);
                self.started = Instant::now();
            }
            Err(e) => {
                self.stage = Stage::Idle;
                self.error = Some(e.to_string());
            }
        }
    }

    fn play(&mut self) {
        let Stage::Ready(cmp) = &self.stage else { return };
        let from = if self.pos >= 0.999 { 0.0 } else { self.pos };
        let host = cpal::default_host();
        let result = devices::find_monitor_output(&host).and_then(|d| {
            self.monitor = Some(devices::name(&d));
            Player::start(&d, cmp, self.cleaned, from)
        });
        match result {
            Ok(p) => {
                self.player = Some(p);
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn select(&mut self, cleaned: bool) {
        self.cleaned = cleaned;
        if let Some(p) = &self.player {
            p.set_cleaned(cleaned);
        }
    }

    /// Advances recording, cleaning and playback. Call every frame.
    pub fn tick(&mut self, ctx: &egui::Context, atten: Option<f32>) {
        if !self.open {
            return;
        }
        match &mut self.stage {
            Stage::Recording(r) => {
                r.poll();
                let total = (r.rate() as f32 * SECONDS) as usize;
                self.wave_original = columns(r.captured(), total);
                if r.failed() {
                    self.stage = Stage::Idle;
                    self.error = Some("Microphone stopped while recording".into());
                } else if r.is_done() {
                    let Stage::Recording(r) = std::mem::replace(&mut self.stage, Stage::Idle) else { unreachable!() };
                    let clip = r.finish();
                    let (tx, rx) = mpsc::channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(compare(clip, atten).map_err(|e| e.to_string()));
                        ctx.request_repaint();
                    });
                    self.stage = Stage::Cleaning(rx);
                }
            }
            Stage::Cleaning(rx) => match rx.try_recv() {
                Ok(Ok(cmp)) => {
                    self.wave_original = columns(&cmp.original, cmp.original.len());
                    self.wave_cleaned = columns(&cmp.cleaned, cmp.cleaned.len());
                    self.stage = Stage::Ready(cmp);
                    // Start on the cleaned side: the first thing heard is the result.
                    self.cleaned = true;
                    self.play();
                }
                Ok(Err(e)) => {
                    self.stage = Stage::Idle;
                    self.error = Some(e);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.stage = Stage::Idle,
            },
            _ => {}
        }
        if let Some(p) = &self.player {
            self.pos = p.position();
            if p.is_done() {
                self.player = None;
            }
        }
        if self.busy() || self.player.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// Draws the sheet over `area` (module coordinates offset by `m`).
    pub fn draw(&mut self, ui: &mut Ui, painter: &Painter, m: egui::Vec2, tr: &Tr, mic: Option<&str>) {
        let at = |x: f32, y: f32| Pos2::new(x, y) + m;

        // Title + close
        silk(painter, at(36.0, 100.0), Align2::LEFT_CENTER, tr.check_title, 10.5, INK);
        let close = Rect::from_center_size(at(670.0, 100.0), egui::vec2(30.0, 30.0));
        let resp = ui
            .interact(close, ui.scope_id().with("check_close"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tr.check_close);
        let c = close.center();
        let col = if resp.hovered() { INK } else { SILK };
        for (a, b) in [(egui::vec2(-6.0, -6.0), egui::vec2(6.0, 6.0)), (egui::vec2(-6.0, 6.0), egui::vec2(6.0, -6.0))] {
            painter.line_segment([c + a, c + b], Stroke::new(1.6, col));
        }
        if resp.clicked() {
            self.close();
            return;
        }

        // Prompt line
        let (prompt, prompt_color) = match &self.stage {
            Stage::Idle => (tr.check_intro, SILK),
            Stage::Recording(_) => (tr.check_talk, INK),
            Stage::Cleaning(_) => (tr.check_intro, SILK),
            Stage::Ready(_) => (tr.check_switch_hint, SILK),
        };
        let galley = painter.layout(prompt.to_string(), prop(13.0), prompt_color, 640.0);
        painter.galley(at(36.0, 120.0), galley, prompt_color);

        // Lanes
        let lane_a = Rect::from_min_max(at(36.0, 184.0), at(684.0, 256.0));
        let lane_b = Rect::from_min_max(at(36.0, 296.0), at(684.0, 368.0));
        let ready = matches!(self.stage, Stage::Ready(_));
        let a_on = ready && !self.cleaned;
        let b_on = ready && self.cleaned;
        silk(painter, at(36.0, 170.0), Align2::LEFT_CENTER, tr.check_original, 10.0, if a_on { AMBER } else { SILK });
        silk(painter, at(36.0, 282.0), Align2::LEFT_CENTER, tr.check_cleaned, 10.0, if b_on { MINT } else { SILK });
        if let Stage::Recording(_) = &self.stage {
            let secs = (SECONDS - self.started.elapsed().as_secs_f32()).max(0.0).ceil();
            let blink = (self.started.elapsed().as_secs_f32() * 3.0).sin() > 0.0;
            let r = silk(painter, at(684.0, 170.0), Align2::RIGHT_CENTER, &format!("{} · {secs:.0}S", tr.check_recording), 10.0, RED);
            if blink {
                painter.circle_filled(Pos2::new(r.left() - 10.0, r.center().y), 3.5, RED);
            }
        }
        let hit_a = lane(ui, painter, lane_a, &self.wave_original, AMBER, a_on, self.player.is_some().then_some(self.pos).or(ready.then_some(self.pos)), "lane_a", ready);
        let hit_b = lane(ui, painter, lane_b, &self.wave_cleaned, MINT, b_on, self.player.is_some().then_some(self.pos).or(ready.then_some(self.pos)), "lane_b", ready);
        match &self.stage {
            Stage::Cleaning(_) => {
                let dots = ".".repeat(1 + (self.started.elapsed().as_millis() / 300 % 3) as usize);
                silk(painter, lane_b.center(), Align2::CENTER_CENTER, &format!("{}{dots}", tr.check_cleaning), 10.0, MINT);
            }
            Stage::Idle | Stage::Recording(_) if self.wave_cleaned.is_empty() => {
                painter.text(lane_b.center(), Align2::CENTER_CENTER, tr.check_empty, prop(12.5), SILK.gamma_multiply(0.7));
            }
            Stage::Ready(_) if self.wave_cleaned.iter().all(|f| *f < 0.08) => {
                let r = Rect::from_center_size(lane_b.center(), egui::vec2(lane_b.width() - 60.0, 40.0));
                painter.rect_filled(r, CornerRadius::same(6), RECESS);
                painter.text(lane_b.center(), Align2::CENTER_CENTER, tr.check_no_voice, prop(12.5), SILK);
            }
            _ => {}
        }
        // Clicking a lane picks that version and plays from that point.
        for (hit, cleaned) in [(hit_a, false), (hit_b, true)] {
            if let Some(x) = hit {
                self.select(cleaned);
                self.pos = x;
                self.player = None;
                self.play();
            }
        }

        // Controls
        let y = 418.0;
        let rec_c = at(62.0, y);
        let recording = matches!(self.stage, Stage::Recording(_));
        if round_button(ui, painter, rec_c, "check_rec", !self.busy() || recording, |p, c, hot| {
            if recording {
                p.rect_filled(Rect::from_center_size(c, egui::vec2(12.0, 12.0)), CornerRadius::same(2), RED);
            } else {
                p.circle_filled(c, 8.0, if hot { RED } else { RED.gamma_multiply(0.85) });
            }
        })
        .clicked()
        {
            if recording {
                self.stage = Stage::Idle;
            } else {
                self.record(mic);
            }
        }
        if let Stage::Recording(_) = &self.stage {
            let t = (self.started.elapsed().as_secs_f32() / SECONDS).min(1.0);
            let pts: Vec<Pos2> = (0..=48)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * t * i as f32 / 48.0;
                    rec_c + 27.0 * egui::Vec2::angled(a)
                })
                .collect();
            painter.add(Shape::line(pts, Stroke::new(2.0, RED)));
        }
        let rec_label = if ready || !self.wave_cleaned.is_empty() { tr.check_again } else { tr.check_record };
        painter.text(at(96.0, y), Align2::LEFT_CENTER, rec_label, prop(13.5), INK);

        let play_c = at(258.0, y);
        let playing = self.player.is_some();
        if round_button(ui, painter, play_c, "check_play", ready, |p, c, hot| {
            let col = if !ready { UNLIT } else if hot { INK } else { MINT };
            if playing {
                for dx in [-4.0, 4.0] {
                    p.rect_filled(Rect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(4.0, 14.0)), CornerRadius::same(1), col);
                }
            } else {
                p.add(Shape::convex_polygon(
                    vec![c + egui::vec2(-4.0, -8.0), c + egui::vec2(8.0, 0.0), c + egui::vec2(-4.0, 8.0)],
                    col,
                    Stroke::NONE,
                ));
            }
        })
        .clicked()
        {
            if playing {
                self.player = None;
            } else {
                self.play();
            }
        }
        painter.text(at(292.0, y), Align2::LEFT_CENTER, if playing { tr.check_stop } else { tr.check_play }, prop(13.5), if ready { INK } else { SILK.gamma_multiply(0.6) });

        // A/B switch
        let ab = Rect::from_min_size(at(372.0, y - 18.0), egui::vec2(188.0, 36.0));
        painter.rect_filled(ab, CornerRadius::same(10), RECESS);
        painter.rect_stroke(ab, CornerRadius::same(10), Stroke::new(1.0, EDGE), StrokeKind::Inside);
        for (i, (label, cleaned, accent)) in [(tr.check_original, false, AMBER), (tr.check_cleaned, true, MINT)].into_iter().enumerate() {
            let seg = Rect::from_min_size(ab.min + egui::vec2(4.0 + i as f32 * 90.0, 4.0), egui::vec2(90.0, 28.0));
            let resp = ui
                .interact(seg, ui.scope_id().with(("ab", i)), if ready { Sense::click() } else { Sense::hover() })
                .on_hover_cursor(if ready { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
            let sel = ready && self.cleaned == cleaned;
            if sel {
                painter.rect_filled(seg, CornerRadius::same(7), CAP);
                painter.rect_stroke(seg, CornerRadius::same(7), Stroke::new(1.0, accent.gamma_multiply(0.7)), StrokeKind::Inside);
            }
            let color = if sel { accent } else if ready && resp.hovered() { INK } else { SILK.gamma_multiply(if ready { 1.0 } else { 0.6 }) };
            silk(painter, seg.center(), Align2::CENTER_CENTER, label, 10.0, color);
            if resp.clicked() {
                self.select(cleaned);
                if self.player.is_none() {
                    self.play();
                }
            }
        }

        // Result readout
        if let Stage::Ready(cmp) = &self.stage {
            let value = if cmp.noise_drop_db >= 60.0 { "60+ dB".to_string() } else { format!("{:.0} dB", cmp.noise_drop_db) };
            painter.text(at(684.0, y - 6.0), Align2::RIGHT_CENTER, value, mono(22.0), MINT);
            silk(painter, at(684.0, y + 18.0), Align2::RIGHT_CENTER, tr.check_drop, 9.0, SILK);
        }

        // Footnote: where it plays, or what went wrong.
        let (note, color) = match (&self.error, &self.monitor) {
            (Some(e), _) => (format!("! {}", e.lines().next().unwrap_or_default()), RED),
            (None, Some(name)) => (tr.check_plays_on.replace("{}", name), SILK),
            (None, None) => (String::new(), SILK),
        };
        let clipped = painter.with_clip_rect(Rect::from_min_max(at(36.0, 462.0), at(684.0, 500.0)));
        clipped.text(at(36.0, 478.0), Align2::LEFT_CENTER, note, prop(12.5), color);
    }
}

/// One waveform lane. Returns the clicked position (0..1) when `clickable`.
#[allow(clippy::too_many_arguments)]
fn lane(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    wave: &[f32],
    accent: Color32,
    selected: bool,
    playhead: Option<f32>,
    id: &str,
    clickable: bool,
) -> Option<f32> {
    let resp = ui.interact(rect, ui.scope_id().with(id), if clickable { Sense::click() } else { Sense::hover() });
    let resp = if clickable { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    painter.rect_filled(rect, CornerRadius::same(10), RECESS);
    let border = if selected { accent.gamma_multiply(0.7) } else if clickable && resp.hovered() { EDGE.gamma_multiply(1.6) } else { EDGE };
    painter.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, border), StrokeKind::Inside);
    // Center line
    let mid = rect.center().y;
    painter.line_segment([Pos2::new(rect.left() + 10.0, mid), Pos2::new(rect.right() - 10.0, mid)], Stroke::new(1.0, Color32::from_white_alpha(6)));

    let inner = rect.shrink2(egui::vec2(12.0, 8.0));
    let step = inner.width() / COLUMNS as f32;
    let color = if selected || !clickable { accent } else { accent.gamma_multiply(0.55) };
    for (i, &f) in wave.iter().enumerate().take(COLUMNS) {
        let x = inner.left() + (i as f32 + 0.5) * step;
        let h = (f * inner.height() / 2.0).max(1.0);
        let played = playhead.is_some_and(|p| (i as f32 + 0.5) / COLUMNS as f32 <= p);
        let c = if played { mix(color, INK, 0.25) } else { color };
        painter.rect_filled(Rect::from_center_size(Pos2::new(x, mid), egui::vec2((step - 1.4).max(1.0), h * 2.0)), CornerRadius::same(1), c);
    }
    if let Some(p) = playhead.filter(|p| *p > 0.0 && *p < 1.0) {
        let x = inner.left() + p * inner.width();
        painter.line_segment([Pos2::new(x, rect.top() + 4.0), Pos2::new(x, rect.bottom() - 4.0)], Stroke::new(1.5, INK));
    }
    if clickable && resp.clicked() {
        resp.interact_pointer_pos().map(|pt| ((pt.x - inner.left()) / inner.width()).clamp(0.0, 1.0))
    } else {
        None
    }
}

/// Round recessed button with a custom glyph.
fn round_button(ui: &mut Ui, painter: &Painter, c: Pos2, id: &str, enabled: bool, glyph: impl FnOnce(&Painter, Pos2, bool)) -> egui::Response {
    let rect = Rect::from_center_size(c, egui::vec2(48.0, 48.0));
    let resp = ui.interact(rect, ui.scope_id().with(id), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    painter.circle_filled(c, 24.0, RECESS);
    painter.circle_filled(c, 20.0, if hot { mix(CAP, INK, 0.06) } else { CAP });
    painter.circle_stroke(c, 20.0, Stroke::new(1.0, EDGE));
    glyph(painter, c, hot);
    resp
}

/// Header pill that opens the voice check.
pub fn header_button(ui: &mut Ui, painter: &Painter, left_center: Pos2, label: &str, active: bool) -> egui::Response {
    let text = painter.layout_no_wrap(label.to_string(), prop(10.0), SILK);
    // Glyph at +14, label at +28, letter spacing 1.6 per char (see `silk`), 14 right padding.
    let w = 28.0 + text.size().x + label.chars().count() as f32 * 1.6 + 14.0;
    let rect = Rect::from_min_size(left_center - egui::vec2(0.0, 13.0), egui::vec2(w, 26.0));
    let resp = ui
        .interact(rect, ui.scope_id().with("check_open"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = resp.hovered();
    painter.rect_filled(rect, CornerRadius::same(13), if active { CAP } else { RECESS });
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0, if active || hot { MINT.gamma_multiply(0.6) } else { EDGE }),
        StrokeKind::Inside,
    );
    let color = if active { MINT } else if hot { INK } else { SILK };
    // Waveform glyph
    let gx = rect.left() + 14.0;
    for (i, h) in [4.0, 9.0, 6.0].into_iter().enumerate() {
        let x = gx + i as f32 * 3.6;
        painter.line_segment([Pos2::new(x, rect.center().y - h / 2.0), Pos2::new(x, rect.center().y + h / 2.0)], Stroke::new(1.6, color));
    }
    silk(painter, Pos2::new(gx + 14.0, rect.center().y), Align2::LEFT_CENTER, label, 10.0, color);
    resp
}
