//! Real-time pipeline: microphone -> DeepFilterNet -> output device.
//!
//! The audio callbacks only move samples through lock-free ring buffers; the
//! model runs on its own worker thread so a slow frame never blocks the
//! audio driver.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::denoise::{Denoiser, SAMPLE_RATE};
use crate::resample::LinearResampler;

pub struct PipelineConfig {
    pub input: Device,
    pub output: Device,
    /// Max noise attenuation in dB; `None` = unlimited.
    pub atten_lim_db: Option<f32>,
    /// Output buffer above this is trimmed to keep latency bounded when the
    /// input and output clocks drift apart.
    pub max_buffer_ms: u32,
}

/// Live counters shared with the caller.
#[derive(Default)]
pub struct Stats {
    pub frames: AtomicU64,
    /// Total time spent inside the model, in nanoseconds.
    pub busy_ns: AtomicU64,
    /// Last local SNR estimate, in milli-dB.
    pub lsnr_mdb: AtomicI32,
    pub input_overflows: AtomicU64,
    pub output_underruns: AtomicU64,
    pub trimmed_samples: AtomicU64,
    /// Set when a device stream reports an error (unplugged, driver reset).
    /// The pipeline is dead after this; the caller should restart it.
    pub stream_error: AtomicBool,
    /// Peak |sample| since last read, as f32 bits. Read with [`Stats::take_peaks`].
    in_peak: AtomicU32,
    out_peak: AtomicU32,
}

impl Stats {
    /// Returns (input peak, output peak) since the previous call and resets them.
    pub fn take_peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.in_peak.swap(0, Relaxed)),
            f32::from_bits(self.out_peak.swap(0, Relaxed)),
        )
    }

    fn record_peak(slot: &AtomicU32, frame: &[f32]) {
        let peak = frame.iter().fold(0f32, |m, s| m.max(s.abs()));
        // Bit patterns of non-negative floats order like the floats themselves.
        slot.fetch_max(peak.to_bits(), Relaxed);
    }
}

/// Attenuation limit value meaning "no limit".
pub const ATTEN_UNLIMITED: f32 = 100.0;

/// Whether a stream error means the stream is dead. Glitches (xruns), route
/// changes the stream already followed, and refused real-time priority are
/// reported through the same callback but need no restart.
pub(crate) fn is_fatal(e: &cpal::Error) -> bool {
    use cpal::ErrorKind as K;
    !matches!(e.kind(), K::Xrun | K::DeviceChanged | K::RealtimeDenied | K::DeviceBusy)
}

/// Audio the output side holds before it starts (and after an underrun),
/// so jitter between the input and output clocks does not crackle.
const PRIME_MS: u32 = 20;

/// Running pipeline. Dropping it stops audio.
pub struct Pipeline {
    pub stats: Arc<Stats>,
    pub bypass: Arc<AtomicBool>,
    atten_db: Arc<AtomicU32>,
    pub input_rate: u32,
    pub delay_ms: f32,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    _input: Stream,
    _output: Stream,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

impl Pipeline {
    /// Changes the max noise reduction live. `>= ATTEN_UNLIMITED` = no limit.
    pub fn set_atten_lim(&self, db: f32) {
        self.atten_db.store(db.to_bits(), Relaxed);
    }

    pub fn start(cfg: PipelineConfig) -> Result<Self> {
        let stats = Arc::new(Stats::default());
        let bypass = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let atten_db =
            Arc::new(AtomicU32::new(cfg.atten_lim_db.unwrap_or(ATTEN_UNLIMITED).to_bits()));

        let in_supported = cfg.input.default_input_config().context("microphone config")?;
        let in_cfg: StreamConfig = in_supported.config();
        let input_rate = in_cfg.sample_rate;

        let out_supported = cfg.output.default_output_config().context("output config")?;
        // Ask for 48 kHz directly; WASAPI converts in shared mode.
        let out_cfg = StreamConfig { sample_rate: SAMPLE_RATE, ..out_supported.config() };

        // ~1 s of headroom on both sides.
        let (in_tx, in_rx) = RingBuffer::<f32>::new(input_rate as usize);
        let (out_tx, out_rx) = RingBuffer::<f32>::new(SAMPLE_RATE as usize);

        // Load the model on the worker thread and wait for it to be ready
        // before opening the devices.
        let (ready_tx, ready_rx) = mpsc::channel::<Result<f32>>();
        let worker = {
            let stats = stats.clone();
            let bypass = bypass.clone();
            let stop = stop.clone();
            let max_buffer = (SAMPLE_RATE * cfg.max_buffer_ms / 1000) as usize;
            let atten = cfg.atten_lim_db;
            let atten_db = atten_db.clone();
            std::thread::Builder::new().name("chillmic-dsp".into()).spawn(move || {
                let denoiser = match Denoiser::new(atten) {
                    Ok(d) => d,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let delay_ms =
                    denoiser.delay_samples() as f32 * 1000.0 / SAMPLE_RATE as f32 + PRIME_MS as f32;
                let _ = ready_tx.send(Ok(delay_ms));
                let worker = Worker {
                    denoiser,
                    resampler: LinearResampler::new(input_rate, SAMPLE_RATE),
                    in_rx,
                    out_tx,
                    stats,
                    bypass,
                    stop,
                    atten_db,
                    max_buffer,
                };
                worker.run();
            })?
        };
        let delay_ms = ready_rx
            .recv()
            .map_err(|_| anyhow!("DSP thread died while loading the model"))??;

        let input = build_input(&cfg.input, &in_cfg, in_supported.sample_format(), in_tx, &stats)?;
        let output =
            build_output(&cfg.output, &out_cfg, out_supported.sample_format(), out_rx, &stats)?;
        input.play()?;
        output.play()?;

        Ok(Self {
            stats,
            bypass,
            atten_db,
            input_rate,
            delay_ms,
            stop,
            worker: Some(worker),
            _input: input,
            _output: output,
        })
    }
}

struct Worker {
    denoiser: Denoiser,
    resampler: LinearResampler,
    in_rx: Consumer<f32>,
    out_tx: Producer<f32>,
    stats: Arc<Stats>,
    bypass: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    atten_db: Arc<AtomicU32>,
    max_buffer: usize,
}

impl Worker {
    fn run(mut self) {
        let hop = self.denoiser.hop_size();
        let mut raw = Vec::with_capacity(4096);
        let mut pending: Vec<f32> = Vec::with_capacity(4096);
        let mut out_frame = vec![0.0f32; hop];
        let capacity = self.out_tx.buffer().capacity();
        let mut atten_bits = self.atten_db.load(Relaxed);

        while !self.stop.load(Relaxed) {
            raw.clear();
            while let Ok(s) = self.in_rx.pop() {
                raw.push(s);
            }
            if raw.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            self.resampler.process(&raw, &mut pending);

            let mut consumed = 0;
            while pending.len() - consumed >= hop {
                let frame = &pending[consumed..consumed + hop];
                consumed += hop;
                Stats::record_peak(&self.stats.in_peak, frame);

                let bits = self.atten_db.load(Relaxed);
                if bits != atten_bits {
                    atten_bits = bits;
                    self.denoiser.set_atten_lim(f32::from_bits(bits));
                }

                if self.bypass.load(Relaxed) {
                    out_frame.copy_from_slice(frame);
                } else {
                    let t = Instant::now();
                    match self.denoiser.process_frame(frame, &mut out_frame) {
                        Ok(lsnr) => self.stats.lsnr_mdb.store((lsnr * 1000.0) as i32, Relaxed),
                        Err(_) => out_frame.copy_from_slice(frame),
                    }
                    self.stats.busy_ns.fetch_add(t.elapsed().as_nanos() as u64, Relaxed);
                }
                self.stats.frames.fetch_add(1, Relaxed);
                Stats::record_peak(&self.stats.out_peak, &out_frame);

                // Keep latency bounded: drop this frame if the output side is
                // already holding too much audio (clock drift).
                let buffered = capacity - self.out_tx.slots();
                if buffered + hop > self.max_buffer {
                    self.stats.trimmed_samples.fetch_add(hop as u64, Relaxed);
                    continue;
                }
                for &s in &out_frame {
                    let _ = self.out_tx.push(s);
                }
            }
            pending.drain(..consumed);
        }
    }
}

fn build_input(
    device: &Device,
    cfg: &StreamConfig,
    format: SampleFormat,
    tx: Producer<f32>,
    stats: &Arc<Stats>,
) -> Result<Stream> {
    Ok(match format {
        SampleFormat::F32 => input_stream::<f32>(device, cfg, tx, stats.clone())?,
        SampleFormat::I16 => input_stream::<i16>(device, cfg, tx, stats.clone())?,
        SampleFormat::I32 => input_stream::<i32>(device, cfg, tx, stats.clone())?,
        SampleFormat::U16 => input_stream::<u16>(device, cfg, tx, stats.clone())?,
        SampleFormat::I8 => input_stream::<i8>(device, cfg, tx, stats.clone())?,
        SampleFormat::U8 => input_stream::<u8>(device, cfg, tx, stats.clone())?,
        SampleFormat::F64 => input_stream::<f64>(device, cfg, tx, stats.clone())?,
        f => bail!("unsupported microphone sample format {f:?}"),
    })
}

fn input_stream<T>(
    device: &Device,
    cfg: &StreamConfig,
    mut tx: Producer<f32>,
    stats: Arc<Stats>,
) -> Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = cfg.channels as usize;
    let err_stats = stats.clone();
    let stream = device.build_input_stream(
        cfg.clone(),
        move |data: &[T], _| {
            // Downmix to mono.
            for frame in data.chunks(channels) {
                let sum: f32 = frame.iter().map(|&s| f32::from_sample(s)).sum();
                if tx.push(sum / channels as f32).is_err() {
                    stats.input_overflows.fetch_add(1, Relaxed);
                }
            }
        },
        move |e| {
            eprintln!("microphone error: {e}");
            if is_fatal(&e) {
                err_stats.stream_error.store(true, Relaxed);
            }
        },
        None,
    )?;
    Ok(stream)
}

fn build_output(
    device: &Device,
    cfg: &StreamConfig,
    format: SampleFormat,
    rx: Consumer<f32>,
    stats: &Arc<Stats>,
) -> Result<Stream> {
    Ok(match format {
        SampleFormat::F32 => output_stream::<f32>(device, cfg, rx, stats.clone())?,
        SampleFormat::I16 => output_stream::<i16>(device, cfg, rx, stats.clone())?,
        SampleFormat::I32 => output_stream::<i32>(device, cfg, rx, stats.clone())?,
        SampleFormat::U16 => output_stream::<u16>(device, cfg, rx, stats.clone())?,
        SampleFormat::I8 => output_stream::<i8>(device, cfg, rx, stats.clone())?,
        SampleFormat::U8 => output_stream::<u8>(device, cfg, rx, stats.clone())?,
        SampleFormat::F64 => output_stream::<f64>(device, cfg, rx, stats.clone())?,
        f => bail!("unsupported output sample format {f:?}"),
    })
}

fn output_stream<T>(
    device: &Device,
    cfg: &StreamConfig,
    mut rx: Consumer<f32>,
    stats: Arc<Stats>,
) -> Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = cfg.channels as usize;
    let prime = (SAMPLE_RATE * PRIME_MS / 1000) as usize;
    let mut primed = false;
    let err_stats = stats.clone();
    let stream = device.build_output_stream(
        cfg.clone(),
        move |data: &mut [T], _| {
            if !primed && rx.slots() >= prime {
                primed = true;
            }
            for frame in data.chunks_mut(channels) {
                let s = if primed {
                    rx.pop().unwrap_or_else(|_| {
                        // Ran dry: go silent until a full prime is buffered again.
                        stats.output_underruns.fetch_add(1, Relaxed);
                        primed = false;
                        0.0
                    })
                } else {
                    0.0
                };
                let v = T::from_sample(s);
                frame.iter_mut().for_each(|o| *o = v);
            }
        },
        move |e| {
            eprintln!("output error: {e}");
            if is_fatal(&e) {
                err_stats.stream_error.store(true, Relaxed);
            }
        },
        None,
    )?;
    Ok(stream)
}
