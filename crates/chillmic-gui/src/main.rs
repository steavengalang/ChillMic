#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! THESIS: ChillMic is one channel of a broadcast desk, not a settings form.
//! OWN-WORLD: graphite chassis, recessed wells, silkscreen labels, LED ladders,
//!   one mint signal color for "clean and live", amber for setup/bypass.
//! STORY: see that it works (lit power, moving meters), set it once, hide it.
//! FIRST VIEWPORT: wordmark + status header; IN ladder | power well | reduction
//!   knob | OUT ladder; routing selectors; setup/guide plate; rockers + LCD.
//! FORM: fixed 760x640 canvas scaled uniformly (0.7x..2.4x) to the window. See DESIGN.md.

mod check;
mod i18n;
mod theme;
mod tray;
mod widgets;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::f32::consts::TAU;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chillmic_core::{cpal, devices, Pipeline, PipelineConfig, ATTEN_UNLIMITED};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, UiBuilder, ViewportCommand};
use serde::{Deserialize, Serialize};

use i18n::{Lang, Tr};
use theme::*;
use tray::{Tray, TrayAction};
use widgets::*;

const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";
const MODULE: egui::Vec2 = egui::vec2(720.0, 600.0);
const ATTEN_MIN: f32 = 6.0;
const ATTEN_TOP: f32 = 60.0;

/// Local port used to keep a single instance: the first one listens, a second
/// launch asks it to show its window and exits.
const INSTANCE_PORT: u16 = 47291;

fn main() -> eframe::Result {
    let minimized = std::env::args().any(|a| a == "--minimized");
    let listener = match TcpListener::bind(("127.0.0.1", INSTANCE_PORT)) {
        Ok(l) => Some(l),
        Err(_) => {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], INSTANCE_PORT));
            if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
                // Already running. Bring it forward unless this is the login launch.
                if !minimized {
                    let _ = s.write_all(b"show");
                }
                return Ok(());
            }
            None
        }
    };
    let (rgba, size) = icon_rgba(true);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ChillMic")
            .with_inner_size(CANVAS)
            .with_min_inner_size(CANVAS * 0.7)
            .with_icon(Arc::new(egui::IconData { rgba, width: size, height: size }))
            .with_visible(!minimized),
        ..Default::default()
    };
    eframe::run_native("ChillMic", options, Box::new(|cc| Ok(Box::new(App::new(cc, listener)))))
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    mic: Option<String>,
    output: Option<String>,
    /// Max noise reduction in dB; `ATTEN_UNLIMITED` = no limit.
    atten: f32,
    /// Resume cleaning when the app starts.
    enabled: bool,
    lang: Lang,
}

impl Default for Settings {
    fn default() -> Self {
        Self { mic: None, output: None, atten: ATTEN_UNLIMITED, enabled: false, lang: Lang::En }
    }
}

/// Smoothed level with a 1 s peak hold, in 0..1 meter units.
#[derive(Default)]
struct Meter {
    fill: f32,
    peak: f32,
    peak_at: Option<Instant>,
}

impl Meter {
    fn push(&mut self, raw_peak: f32) {
        let f = level_to_fill(raw_peak);
        self.fill = f.max(self.fill * 0.86);
        let expired = self.peak_at.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        if self.fill >= self.peak || expired {
            self.peak = self.fill;
            self.peak_at = Some(Instant::now());
        }
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

struct App {
    settings: Settings,
    inputs: Vec<String>,
    outputs: Vec<String>,
    pipeline: Option<Pipeline>,
    error: Option<String>,
    bypass: bool,
    meter_in: Meter,
    meter_out: Meter,
    glow: f32,
    cpu: f32,
    cpu_sample: (Instant, u64),
    tray: Option<Tray>,
    autostart: Option<auto_launch::AutoLaunch>,
    autostart_on: bool,
    quitting: bool,
    /// Device scan running on a worker thread (WASAPI enumeration can stall).
    scan: Option<mpsc::Receiver<Result<devices::DeviceList, String>>>,
    scan_started: Instant,
    last_scan: Instant,
    /// When a virtual cable first appeared while the app was open.
    cable_found_at: Option<Instant>,
    check: check::VoiceCheck,
    /// Set by a second launch of the app.
    show_requested: Arc<AtomicBool>,
    /// Last automatic restart after a device error, to avoid tight loops.
    last_recovery: Option<Instant>,
}

/// While no virtual cable exists, look for one this often.
const CABLE_POLL: Duration = Duration::from_secs(3);
/// Otherwise rescan this often to notice plugged or removed devices.
const DEVICE_POLL: Duration = Duration::from_secs(10);
/// Keep the spinner up at least this long so a click reads as a check.
const MIN_SCAN: Duration = Duration::from_millis(700);
/// How long the "cable found" note stays.
const FOUND_NOTE: Duration = Duration::from_secs(12);

fn build_autostart() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    let mut builder = auto_launch::AutoLaunchBuilder::new();
    builder
        .set_app_name("ChillMic")
        .set_app_path(exe.to_str()?)
        .set_args(&["--minimized"]);
    // Per-user only: never touch HKLM even when launched elevated.
    #[cfg(windows)]
    builder.set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser);
    builder.build().ok()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, listener: Option<TcpListener>) -> Self {
        let show_requested = Arc::new(AtomicBool::new(false));
        if let Some(listener) = listener {
            let flag = show_requested.clone();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                for conn in listener.incoming().flatten() {
                    drop(conn);
                    flag.store(true, Relaxed);
                    ctx.request_repaint();
                }
            });
        }
        theme::apply(&cc.egui_ctx);
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();
        let tray = Tray::new(&cc.egui_ctx, settings.lang.tr());
        let autostart = build_autostart();
        let autostart_on = autostart.as_ref().and_then(|a| a.is_enabled().ok()).unwrap_or(false);
        let mut app = Self {
            settings,
            inputs: Vec::new(),
            outputs: Vec::new(),
            pipeline: None,
            error: None,
            bypass: false,
            meter_in: Meter::default(),
            meter_out: Meter::default(),
            glow: 0.0,
            cpu: 0.0,
            cpu_sample: (Instant::now(), 0),
            tray,
            autostart,
            autostart_on,
            quitting: false,
            scan: None,
            scan_started: Instant::now(),
            last_scan: Instant::now(),
            cable_found_at: None,
            check: check::VoiceCheck::default(),
            show_requested,
            last_recovery: None,
        };
        app.refresh_devices();
        // CLI overrides: `--output <name>` picks a device, `--on` starts cleaning.
        let args: Vec<String> = std::env::args().collect();
        if let Some(name) = args.iter().position(|a| a == "--output").and_then(|i| args.get(i + 1)) {
            app.settings.output = app.outputs.iter().find(|o| o.contains(name.as_str())).cloned();
        }
        if args.iter().any(|a| a == "--on") {
            app.settings.enabled = true;
        }
        if args.iter().any(|a| a == "--voice-check") {
            app.check.open();
            // Development aid for screenshots: start recording right away.
            if std::env::var_os("CHILLMIC_AUTORECORD").is_some() {
                app.check.start_recording(app.settings.mic.as_deref());
            }
        }
        if app.settings.enabled {
            app.start();
        }
        app
    }

    fn tr(&self) -> &'static Tr {
        self.settings.lang.tr()
    }

    /// Synchronous scan, used once at startup.
    fn refresh_devices(&mut self) {
        let r = devices::list(&cpal::default_host()).map_err(|e| e.to_string());
        self.last_scan = Instant::now();
        self.apply_devices(r, false);
    }

    /// Starts a background scan unless one is already running.
    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.scan.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = devices::list(&cpal::default_host()).map_err(|e| e.to_string());
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.scan = Some(rx);
        self.scan_started = Instant::now();
    }

    fn poll_scan(&mut self) {
        if self.scan_started.elapsed() < MIN_SCAN {
            return;
        }
        let Some(rx) = &self.scan else { return };
        match rx.try_recv() {
            Ok(r) => {
                self.scan = None;
                self.last_scan = Instant::now();
                self.apply_devices(r, true);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.scan = None,
        }
    }

    fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    /// `announce`: a cable that newly appeared gets selected and a note shown.
    fn apply_devices(&mut self, r: Result<devices::DeviceList, String>, announce: bool) {
        let had_cable = self.has_cable();
        match r {
            Ok(l) => {
                self.inputs = l.inputs.into_iter().filter(|n| !devices::is_virtual_cable(n)).collect();
                let (mut cables, others): (Vec<_>, Vec<_>) =
                    l.outputs.into_iter().partition(|n| devices::is_virtual_cable(n));
                cables.extend(others);
                self.outputs = cables;
                if self.settings.mic.as_ref().is_some_and(|m| !self.inputs.contains(m)) {
                    self.settings.mic = None;
                }
                if !self.settings.output.as_ref().is_some_and(|o| self.outputs.contains(o)) {
                    self.settings.output = self.outputs.iter().find(|n| devices::is_virtual_cable(n)).cloned();
                }
                // Only clear errors from scanning; keep start/autostart errors visible.
                if self.error.as_deref().is_some_and(|e| e.starts_with("Audio devices:")) {
                    self.error = None;
                }
                if announce && !had_cable && self.has_cable() {
                    self.cable_found_at = Some(Instant::now());
                    if !self.running() {
                        self.settings.output = self.outputs.iter().find(|n| devices::is_virtual_cable(n)).cloned();
                    }
                }
            }
            Err(e) => self.error = Some(format!("Audio devices: {e}")),
        }
    }

    fn has_cable(&self) -> bool {
        self.outputs.iter().any(|n| devices::is_virtual_cable(n))
    }

    fn running(&self) -> bool {
        self.pipeline.is_some()
    }

    fn start(&mut self) {
        self.pipeline = None;
        let host = cpal::default_host();
        let result = (|| {
            let input = devices::find_input(&host, self.settings.mic.as_deref())?;
            let output = devices::find_output(&host, self.settings.output.as_deref())?;
            Pipeline::start(PipelineConfig {
                input,
                output,
                atten_lim_db: Some(self.settings.atten),
                max_buffer_ms: 120,
            })
        })();
        match result {
            Ok(p) => {
                p.bypass.store(self.bypass, Relaxed);
                self.cpu_sample = (Instant::now(), p.stats.busy_ns.load(Relaxed));
                self.pipeline = Some(p);
                self.settings.enabled = true;
                self.error = None;
            }
            Err(e) => {
                self.settings.enabled = false;
                // First line only; the LCD is one row.
                self.error = Some(e.to_string().lines().next().unwrap_or_default().to_string());
            }
        }
    }

    fn stop(&mut self) {
        self.pipeline = None;
        self.settings.enabled = false;
        self.meter_in.reset();
        self.meter_out.reset();
    }

    fn toggle(&mut self) {
        if self.running() { self.stop() } else { self.start() }
    }

    fn restart_if_running(&mut self) {
        if self.running() {
            self.start();
        }
    }

    fn set_autostart(&mut self, on: bool) {
        let Some(a) = &self.autostart else { return };
        let result = if on { a.enable() } else { a.disable() };
        match result {
            Ok(()) => self.autostart_on = on,
            Err(e) => self.error = Some(format!("Autostart: {e}")),
        }
    }

    fn sample_stats(&mut self) {
        let Some(p) = &self.pipeline else { return };
        let (inp, out) = p.stats.take_peaks();
        self.meter_in.push(inp);
        self.meter_out.push(out);
        let elapsed = self.cpu_sample.0.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let busy = p.stats.busy_ns.load(Relaxed);
            self.cpu = (busy - self.cpu_sample.1) as f32 / elapsed.as_nanos() as f32 * 100.0;
            self.cpu_sample = (Instant::now(), busy);
        }
    }

    fn knob_t(&self) -> f32 {
        if self.settings.atten >= ATTEN_UNLIMITED {
            1.0
        } else {
            ((self.settings.atten - ATTEN_MIN) / (ATTEN_TOP - ATTEN_MIN)).clamp(0.0, 0.99)
        }
    }

    fn set_knob_t(&mut self, t: f32) {
        self.settings.atten = if t >= 0.995 { ATTEN_UNLIMITED } else { ATTEN_MIN + t * (ATTEN_TOP - ATTEN_MIN) };
        if let Some(p) = &self.pipeline {
            p.set_atten_lim(self.settings.atten);
        }
    }

    /// Scales the fixed design canvas to fill the window.
    fn fit_zoom(ctx: &egui::Context) {
        let zoom = ctx.zoom_factor();
        let base = ctx.content_rect().size() * zoom;
        let target = (base.x / CANVAS.x).min(base.y / CANVAS.y).clamp(0.7, 2.4);
        if (target - zoom).abs() > 0.005 {
            ctx.set_zoom_factor(target);
        }
    }

    /// Meters, power, knob, routing and the setup plate.
    fn draw_channel(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, module: Rect) {
        let tr = self.tr();
        let m = module.min.to_vec2();
        let at = |x: f32, y: f32| Pos2::new(x, y) + m;
        let painter = painter.clone();

        // ---- Strip
        let ladder_in = Rect::from_min_max(at(70.0, 112.0), at(98.0, 326.0));
        let ladder_out = Rect::from_min_max(at(622.0, 112.0), at(650.0, 326.0));
        silk(&painter, at(84.0, 92.0), Align2::CENTER_CENTER, tr.input, 10.5, SILK);
        silk(&painter, at(636.0, 92.0), Align2::CENTER_CENTER, tr.output, 10.5, SILK);
        let running = self.running();
        ladder(&painter, ladder_in, self.meter_in.fill, self.meter_in.peak, running);
        ladder(&painter, ladder_out, self.meter_out.fill, self.meter_out.peak, running);
        ladder_scale(&painter, ladder_in, false);
        ladder_scale(&painter, ladder_out, true);

        let power_state = if running { tr.on } else { tr.off };
        if power_button(ui, at(278.0, 219.0), self.glow, self.meter_out.fill, power_state, tr.power_hint).clicked() {
            self.toggle();
        }

        let knob_c = at(482.0, 206.0);
        silk(&painter, at(482.0, 104.0), Align2::CENTER_CENTER, tr.reduction, 10.5, SILK);
        let mut t = self.knob_t();
        if knob(ui, knob_c, &mut t, tr.knob_hint).changed() {
            self.set_knob_t(t);
        }
        silk(&painter, at(430.0, 274.0), Align2::CENTER_CENTER, tr.less, 9.5, SILK.gamma_multiply(0.8));
        silk(&painter, at(534.0, 274.0), Align2::CENTER_CENTER, tr.max, 9.5, SILK.gamma_multiply(0.8));
        let value = if self.settings.atten >= ATTEN_UNLIMITED {
            tr.max.to_string()
        } else {
            format!("{:.0} dB", self.settings.atten)
        };
        painter.text(at(482.0, 306.0), Align2::CENTER_CENTER, value, mono(17.0), INK);
        groove(&painter, module.left() + 24.0, module.right() - 24.0, module.top() + 356.0);

        // ---- Routing
        silk(&painter, at(36.0, 382.0), Align2::LEFT_CENTER, tr.source, 10.0, SILK);
        silk(&painter, at(354.0, 382.0), Align2::LEFT_CENTER, tr.route_to, 10.0, SILK);
        let mut changed = false;
        let mic_rect = Rect::from_min_size(at(36.0, 396.0), egui::vec2(300.0, 38.0));
        let out_rect = Rect::from_min_size(at(354.0, 396.0), egui::vec2(282.0, 38.0));
        let refresh_rect = Rect::from_min_size(at(646.0, 396.0), egui::vec2(38.0, 38.0));
        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(mic_rect));
            let label = self.settings.mic.clone().unwrap_or_else(|| tr.system_default.into());
            egui::ComboBox::from_id_salt("mic")
                .width(mic_rect.width())
                .selected_text(elide(&label, 36))
                .show_ui(&mut child, |ui| {
                    changed |= ui.selectable_value(&mut self.settings.mic, None, tr.system_default).changed();
                    for n in &self.inputs {
                        changed |= ui.selectable_value(&mut self.settings.mic, Some(n.clone()), n).changed();
                    }
                });
        }
        {
            let mut child = ui.new_child(UiBuilder::new().max_rect(out_rect));
            let label = self.settings.output.clone().unwrap_or_else(|| tr.choose_cable.into());
            egui::ComboBox::from_id_salt("out")
                .width(out_rect.width())
                .selected_text(elide(&label, 32))
                .show_ui(&mut child, |ui| {
                    for n in &self.outputs {
                        let text = if devices::is_virtual_cable(n) { format!("{n}  · {}", tr.virtual_tag) } else { n.clone() };
                        changed |= ui.selectable_value(&mut self.settings.output, Some(n.clone()), text).changed();
                    }
                });
        }
        let spin = self.scanning().then(|| self.scan_started.elapsed().as_secs_f32() * TAU * 1.1);
        if refresh_button(ui, refresh_rect, tr.refresh, "refresh", spin).clicked() {
            self.start_scan(ui.ctx());
        }
        if changed {
            self.restart_if_running();
        }

        // ---- Setup / guide plate
        let plate_rect = Rect::from_min_size(at(36.0, 450.0), egui::vec2(648.0, 70.0));
        let found = self
            .cable_found_at
            .filter(|t| t.elapsed() < FOUND_NOTE && self.has_cable())
            .map(|_| self.settings.output.clone().unwrap_or_default());
        if !self.has_cable() {
            plate(&painter, plate_rect, AMBER);
            painter.text(plate_rect.min + egui::vec2(26.0, 17.0), Align2::LEFT_CENTER, tr.no_cable_title, prop(14.0), INK);
            let galley = painter.layout(tr.no_cable_body.to_string(), prop(12.5), SILK, 400.0);
            painter.galley(plate_rect.min + egui::vec2(26.0, 28.0), galley, SILK);

            // Live check status: pulsing LED while scanning, last result otherwise.
            let led = plate_rect.min + egui::vec2(30.0, 55.0);
            let (status, lit) = if self.scanning() {
                let pulse = 0.55 + 0.45 * (self.scan_started.elapsed().as_secs_f32() * 7.0).sin();
                (tr.searching.to_string(), AMBER.gamma_multiply(pulse))
            } else {
                let ago = self.last_scan.elapsed().as_secs();
                (format!("{} · {}", tr.not_found, tr.checked_ago.replace("{}", &ago.to_string())), AMBER.gamma_multiply(0.35))
            };
            painter.circle_filled(led, 3.0, lit);
            silk(&painter, led + egui::vec2(9.0, 0.0), Align2::LEFT_CENTER, &status, 9.5, AMBER.gamma_multiply(0.8));

            let check = Rect::from_min_size(plate_rect.right_top() + egui::vec2(-206.0, 17.0), egui::vec2(36.0, 36.0));
            if refresh_button(ui, check, tr.check_hint, "check_cable", spin).clicked() {
                self.start_scan(ui.ctx());
            }
            let b = Rect::from_min_size(plate_rect.right_top() + egui::vec2(-160.0, 17.0), egui::vec2(142.0, 36.0));
            let resp = ui
                .interact(b, ui.scope_id().with("get_cable"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(VB_CABLE_URL);
            let hot = resp.hovered();
            painter.rect_filled(b, 9.0, if hot { AMBER.gamma_multiply(0.22) } else { AMBER.gamma_multiply(0.12) });
            painter.rect_stroke(b, 9.0, egui::Stroke::new(1.0, AMBER), egui::StrokeKind::Inside);
            painter.text(b.center(), Align2::CENTER_CENTER, tr.get_cable, prop(13.5), AMBER);
            if resp.clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(VB_CABLE_URL));
            }
        } else {
            let (accent, title, body) = if let Some(name) = found.filter(|_| !running) {
                (MINT, tr.found_title.to_string(), tr.found_body.replace("{}", &name))
            } else if running {
                (MINT, tr.guide_title.to_string(), tr.guide_body.to_string())
            } else {
                (SILK, tr.ready_title.to_string(), tr.ready_body.to_string())
            };
            plate(&painter, plate_rect, accent);
            painter.text(plate_rect.min + egui::vec2(26.0, 18.0), Align2::LEFT_CENTER, title, prop(14.0), INK);
            let galley = painter.layout(body, prop(12.5), SILK, 590.0);
            painter.galley(plate_rect.min + egui::vec2(26.0, 30.0), galley, SILK);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        let tr = self.tr();
        let full = ui.max_rect();
        let module = Rect::from_center_size(full.center(), MODULE);
        let m = module.min.to_vec2();
        let at = |x: f32, y: f32| Pos2::new(x, y) + m;
        let painter = ui.painter().clone();

        room(&painter, full, module.center());
        chassis(&painter, module);

        // ---- Header
        let word = painter.text(at(36.0, 40.0), Align2::LEFT_CENTER, "ChillMic", prop(25.0), INK);
        let tag = silk(&painter, Pos2::new(word.right() + 18.0, word.center().y + 2.0), Align2::LEFT_CENTER, tr.channel_tag, 10.5, SILK);
        if check::header_button(ui, &painter, Pos2::new(tag.right() + 18.0, word.center().y), tr.check_button, self.check.open).clicked() {
            if self.check.open { self.check.close() } else { self.check.open() }
        }
        let lang_rect = Rect::from_min_size(at(MODULE.x - 36.0 - 78.0, 26.0), egui::vec2(78.0, 30.0));
        if lang_switch(ui, lang_rect, &mut self.settings.lang) {
            if let Some(t) = &mut self.tray {
                t.relabel(self.settings.lang.tr());
            }
        }
        let tr = self.tr();
        let (state, color, lit) = match (self.running(), self.bypass) {
            (true, false) => (tr.live, MINT, true),
            (true, true) => (tr.bypassed, AMBER, true),
            _ => (tr.standby, SILK, false),
        };
        let state_rect = silk(&painter, Pos2::new(lang_rect.left() - 22.0, lang_rect.center().y), Align2::RIGHT_CENTER, state, 11.0, if lit { color } else { SILK });
        status_led(&painter, Pos2::new(state_rect.left() - 14.0, state_rect.center().y), color, lit);
        groove(&painter, module.left() + 24.0, module.right() - 24.0, module.top() + 70.0);

        if self.check.open {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.check.close();
            }
            self.check.draw(ui, &painter, m, tr, self.settings.mic.as_deref());
        } else {
            self.draw_channel(ui, &painter, module);
        }

        // ---- Footer
        if rocker(ui, at(36.0, 546.0), self.bypass, tr.bypass, AMBER, "bypass").clicked() {
            self.bypass = !self.bypass;
            if let Some(p) = &self.pipeline {
                p.bypass.store(self.bypass, Relaxed);
            }
        }
        if self.autostart.is_some() {
            let on = self.autostart_on;
            if rocker(ui, at(156.0, 546.0), on, tr.autostart, MINT, "autostart").clicked() {
                self.set_autostart(!on);
            }
        }
        let lcd_rect = Rect::from_min_size(at(404.0, 540.0), egui::vec2(280.0, 38.0));
        let (text, color) = if let Some(e) = &self.error {
            (format!("! {e}"), RED)
        } else if let Some(p) = &self.pipeline {
            let mode = if self.bypass { "RAW" } else { "DSP" };
            (
                format!("{mode} {:>4.1}%  ·  {:.0} MS  ·  {} KHZ", self.cpu, p.delay_ms, p.input_rate / 1000),
                if self.bypass { AMBER } else { MINT },
            )
        } else {
            (tr.lcd_standby.to_string(), SILK)
        };
        lcd(&painter, lcd_rect, &text, color);
    }
}

fn elide(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        Self::fit_zoom(ctx);

        while let Some(action) = self.tray.as_ref().and_then(|t| t.poll()) {
            match action {
                TrayAction::Show => {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayAction::Toggle => self.toggle(),
                TrayAction::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        if self.show_requested.swap(false, Relaxed) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }

        // A device went away (unplugged headset, driver reset): rescan and
        // restart once with what is there now, instead of sitting there dead.
        if self.pipeline.as_ref().is_some_and(|p| p.stats.stream_error.load(Relaxed)) {
            self.pipeline = None;
            let recently = self.last_recovery.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
            if recently {
                self.settings.enabled = false;
                self.error = Some("Audio device lost. Check your mic and output, then press power.".into());
            } else {
                self.last_recovery = Some(Instant::now());
                self.refresh_devices();
                self.start();
            }
        }

        // Closing while cleaning hides to the tray so the call keeps working.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.tray.is_some()
            && self.running()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }

        let on = self.running();
        let tr = self.tr();
        if let Some(t) = &mut self.tray {
            t.sync(on, tr);
        }

        self.poll_scan();
        let poll = if self.has_cable() { DEVICE_POLL } else { CABLE_POLL };
        if !self.scanning() && self.last_scan.elapsed() >= poll {
            self.start_scan(ctx);
        }
        // Keep the "checked Ns ago" readout and spinner moving.
        let every = if self.scanning() { 33 } else if self.has_cable() { 1000 } else { 500 };
        ctx.request_repaint_after(Duration::from_millis(every));

        let atten = (self.settings.atten < ATTEN_UNLIMITED).then_some(self.settings.atten);
        self.check.tick(ctx, atten);

        self.sample_stats();
        let target = if on { 1.0 } else { 0.0 };
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.glow += (target - self.glow) * (dt * 12.0).min(1.0);
        if (self.glow - target).abs() < 0.005 {
            self.glow = target;
        }
        if on || self.glow != target {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ROOM))
            .show(ui, |ui| self.draw(ui));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        Color32::from_rgb(0x0E, 0x10, 0x13).to_normalized_gamma_f32()
    }
}
