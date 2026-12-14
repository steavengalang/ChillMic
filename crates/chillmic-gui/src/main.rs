#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use chillmic_core::{cpal, devices, Pipeline, PipelineConfig, ATTEN_UNLIMITED};
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";
const ACCENT: Color32 = Color32::from_rgb(64, 190, 160);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ChillMic")
            .with_inner_size([440.0, 540.0])
            .with_min_inner_size([400.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("ChillMic", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    mic: Option<String>,
    output: Option<String>,
    /// Max noise reduction in dB; `ATTEN_UNLIMITED` = no limit.
    atten: f32,
    /// Start cleaning automatically when the app opens.
    enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { mic: None, output: None, atten: ATTEN_UNLIMITED, enabled: false }
    }
}

struct App {
    settings: Settings,
    inputs: Vec<String>,
    outputs: Vec<String>,
    pipeline: Option<Pipeline>,
    error: Option<String>,
    bypass: bool,
    in_level: f32,
    out_level: f32,
    cpu: f32,
    cpu_sample: (Instant, u64),
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();
        let mut app = Self {
            settings,
            inputs: Vec::new(),
            outputs: Vec::new(),
            pipeline: None,
            error: None,
            bypass: false,
            in_level: 0.0,
            out_level: 0.0,
            cpu: 0.0,
            cpu_sample: (Instant::now(), 0),
        };
        app.refresh_devices();
        if app.settings.enabled {
            app.start();
        }
        app
    }

    fn refresh_devices(&mut self) {
        let host = cpal::default_host();
        match devices::list(&host) {
            Ok(l) => {
                self.inputs = l.inputs.into_iter().filter(|n| !devices::is_virtual_cable(n)).collect();
                // Virtual cables first: those are what the user wants here.
                let (mut cables, others): (Vec<_>, Vec<_>) =
                    l.outputs.into_iter().partition(|n| devices::is_virtual_cable(n));
                cables.extend(others);
                self.outputs = cables;
                if self.settings.mic.as_ref().is_some_and(|m| !self.inputs.contains(m)) {
                    self.settings.mic = None;
                }
                if self.settings.output.is_none() || !self.outputs.contains(self.settings.output.as_ref().unwrap()) {
                    self.settings.output =
                        self.outputs.iter().find(|n| devices::is_virtual_cable(n)).cloned();
                }
            }
            Err(e) => self.error = Some(format!("Could not list audio devices: {e}")),
        }
    }

    fn has_cable(&self) -> bool {
        self.outputs.iter().any(|n| devices::is_virtual_cable(n))
    }

    fn start(&mut self) {
        self.stop();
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
                self.error = Some(e.to_string());
            }
        }
    }

    fn stop(&mut self) {
        self.pipeline = None;
        self.settings.enabled = false;
        self.in_level = 0.0;
        self.out_level = 0.0;
    }

    fn restart_if_running(&mut self) {
        if self.pipeline.is_some() {
            self.start();
        }
    }

    fn update_meters(&mut self) {
        let Some(p) = &self.pipeline else { return };
        let (inp, out) = p.stats.take_peaks();
        // Fast attack, slow release.
        self.in_level = inp.max(self.in_level * 0.85);
        self.out_level = out.max(self.out_level * 0.85);

        let elapsed = self.cpu_sample.0.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let busy = p.stats.busy_ns.load(Relaxed);
            self.cpu = (busy - self.cpu_sample.1) as f32 / elapsed.as_nanos() as f32 * 100.0;
            self.cpu_sample = (Instant::now(), busy);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.update_meters();
        if self.pipeline.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            // Header + power button.
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("ChillMic").size(26.0).strong());
                    ui.label(RichText::new("Offline AI noise suppression").weak());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let running = self.pipeline.is_some();
                    let (text, fill) = if running {
                        ("ON", ACCENT)
                    } else {
                        ("OFF", ui.visuals().widgets.inactive.bg_fill)
                    };
                    let button = egui::Button::new(RichText::new(text).size(20.0).strong()).fill(fill);
                    if ui.add_sized([96.0, 44.0], button).clicked() {
                        if running { self.stop() } else { self.start() }
                    }
                });
            });
            ui.separator();

            // Devices.
            let mut changed = false;
            egui::Grid::new("devices").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Microphone");
                let label = self.settings.mic.clone().unwrap_or_else(|| "System default".into());
                egui::ComboBox::from_id_salt("mic").width(260.0).selected_text(label).show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut self.settings.mic, None, "System default").changed();
                    for n in &self.inputs {
                        changed |= ui.selectable_value(&mut self.settings.mic, Some(n.clone()), n).changed();
                    }
                });
                ui.end_row();

                ui.label("Send to");
                let label = self.settings.output.clone().unwrap_or_else(|| "Choose a virtual cable".into());
                egui::ComboBox::from_id_salt("out").width(260.0).selected_text(label).show_ui(ui, |ui| {
                    for n in &self.outputs {
                        let text = if devices::is_virtual_cable(n) { format!("{n}  (virtual)") } else { n.clone() };
                        changed |= ui.selectable_value(&mut self.settings.output, Some(n.clone()), text).changed();
                    }
                });
                ui.end_row();
            });
            if ui.small_button("Refresh devices").clicked() {
                self.refresh_devices();
            }
            if changed {
                self.restart_if_running();
            }

            // Strength.
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Noise reduction");
                let value = if self.settings.atten >= ATTEN_UNLIMITED {
                    "Max".to_string()
                } else {
                    format!("{:.0} dB", self.settings.atten)
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(value).strong());
                });
            });
            ui.spacing_mut().slider_width = ui.available_width();
            let slider = egui::Slider::new(&mut self.settings.atten, 6.0..=ATTEN_UNLIMITED).show_value(false);
            if ui.add(slider).changed() {
                if let Some(p) = &self.pipeline {
                    p.set_atten_lim(self.settings.atten);
                }
            }
            ui.label(RichText::new("Lower keeps some room sound, Max removes as much noise as possible.").weak().small());

            if ui.checkbox(&mut self.bypass, "Bypass (send the raw mic, to compare)").changed() {
                if let Some(p) = &self.pipeline {
                    p.bypass.store(self.bypass, Relaxed);
                }
            }

            // Meters.
            ui.separator();
            meter(ui, "Mic in", self.in_level);
            meter(ui, "Clean out", self.out_level);

            if let Some(p) = &self.pipeline {
                ui.label(
                    RichText::new(format!(
                        "Running · DSP {:.1}% of one core · model delay {:.0} ms · mic {} Hz",
                        self.cpu, p.delay_ms, p.input_rate
                    ))
                    .small()
                    .color(ACCENT),
                );
            }

            // Help / errors.
            if !self.has_cable() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new("No virtual cable found").strong());
                    ui.label("ChillMic sends clean audio into a virtual cable that other apps use as a microphone.");
                    ui.horizontal(|ui| {
                        ui.label("Install");
                        ui.hyperlink_to("VB-CABLE (free)", VB_CABLE_URL);
                        ui.label("then press Refresh devices.");
                    });
                });
            } else if self.pipeline.is_some() {
                ui.label(
                    RichText::new("In Zoom / Discord / Meet, choose the cable's recording side as your microphone (VB-CABLE: \"CABLE Output\").")
                        .small()
                        .weak(),
                );
            }
            if let Some(e) = &self.error {
                ui.colored_label(Color32::from_rgb(230, 90, 90), e);
            }
        });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }
}

/// Level bar on a -60..0 dBFS scale.
fn meter(ui: &mut egui::Ui, label: &str, peak: f32) {
    let db = 20.0 * peak.max(1e-6).log10();
    let fill = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    ui.horizontal(|ui| {
        ui.add_sized([70.0, 16.0], egui::Label::new(label));
        let color = if db > -3.0 { Color32::from_rgb(230, 90, 90) } else { ACCENT };
        ui.add(egui::ProgressBar::new(fill).desired_height(10.0).fill(color));
    });
}
