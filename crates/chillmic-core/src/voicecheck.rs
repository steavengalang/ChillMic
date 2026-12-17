//! Voice check: record a short clip, clean it offline, and play the original
//! and the cleaned version in sync so the listener can switch between them.
//!
//! Needs no virtual cable: playback goes to the user's normal speakers or
//! headphones.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

use anyhow::{bail, Result};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::denoise::{Denoiser, SAMPLE_RATE};
use crate::resample::LinearResampler;

/// Records mono audio from a microphone for a fixed duration.
pub struct Recorder {
    rx: Consumer<f32>,
    raw: Vec<f32>,
    rate: u32,
    target: usize,
    peak: Arc<AtomicU32>,
    failed: Arc<AtomicBool>,
    _stream: Stream,
}

impl Recorder {
    pub fn start(device: &Device, seconds: f32) -> Result<Self> {
        let supported = device.default_input_config()?;
        let cfg: StreamConfig = supported.config();
        let rate = cfg.sample_rate;
        let target = (rate as f32 * seconds) as usize;
        let (tx, rx) = RingBuffer::<f32>::new(target + rate as usize);
        let peak = Arc::new(AtomicU32::new(0));
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => capture::<f32>(device, &cfg, tx, &peak, &failed)?,
            SampleFormat::I16 => capture::<i16>(device, &cfg, tx, &peak, &failed)?,
            SampleFormat::I32 => capture::<i32>(device, &cfg, tx, &peak, &failed)?,
            SampleFormat::U16 => capture::<u16>(device, &cfg, tx, &peak, &failed)?,
            SampleFormat::I8 => capture::<i8>(device, &cfg, tx, &peak, &failed)?,
            SampleFormat::U8 => capture::<u8>(device, &cfg, tx, &peak, &failed)?,
            SampleFormat::F64 => capture::<f64>(device, &cfg, tx, &peak, &failed)?,
            f => bail!("unsupported microphone sample format {f:?}"),
        };
        stream.play()?;
        Ok(Self { rx, raw: Vec::with_capacity(target), rate, target, peak, failed, _stream: stream })
    }

    /// Moves captured audio out of the ring buffer. Returns progress 0..=1.
    pub fn poll(&mut self) -> f32 {
        while self.raw.len() < self.target {
            match self.rx.pop() {
                Ok(s) => self.raw.push(s),
                Err(_) => break,
            }
        }
        self.raw.len() as f32 / self.target as f32
    }

    pub fn is_done(&self) -> bool {
        self.raw.len() >= self.target
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Relaxed)
    }

    /// Audio captured so far at the device rate.
    pub fn captured(&self) -> &[f32] {
        &self.raw
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Peak |sample| since the previous call.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Relaxed))
    }

    /// Stops recording and returns the clip as 48 kHz mono.
    pub fn finish(mut self) -> Vec<f32> {
        self.poll();
        let mut out = Vec::with_capacity(self.raw.len() * SAMPLE_RATE as usize / self.rate as usize + 1);
        LinearResampler::new(self.rate, SAMPLE_RATE).process(&self.raw, &mut out);
        out
    }
}

fn capture<T>(
    device: &Device,
    cfg: &StreamConfig,
    mut tx: Producer<f32>,
    peak: &Arc<AtomicU32>,
    failed: &Arc<AtomicBool>,
) -> Result<Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = cfg.channels as usize;
    let peak = peak.clone();
    let failed = failed.clone();
    Ok(device.build_input_stream(
        cfg.clone(),
        move |data: &[T], _| {
            let mut p = 0f32;
            for frame in data.chunks(channels) {
                let s = frame.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / channels as f32;
                p = p.max(s.abs());
                let _ = tx.push(s);
            }
            peak.fetch_max(p.to_bits(), Relaxed);
        },
        move |e| {
            if crate::pipeline::is_fatal(&e) {
                failed.store(true, Relaxed);
            }
        },
        None,
    )?)
}

/// A recorded clip and its cleaned version, both 48 kHz mono and time-aligned.
pub struct Comparison {
    pub original: Arc<Vec<f32>>,
    pub cleaned: Arc<Vec<f32>>,
    /// How much quieter the background got, in dB (measured on the quietest
    /// parts of the clip, where there is no speech).
    pub noise_drop_db: f32,
}

/// Cleans `clip` (48 kHz mono) with DeepFilterNet3. `atten_lim_db` as in
/// [`Denoiser::new`]. Output is aligned with the input (model delay removed).
pub fn compare(clip: Vec<f32>, atten_lim_db: Option<f32>) -> Result<Comparison> {
    let mut denoiser = Denoiser::new(atten_lim_db)?;
    let hop = denoiser.hop_size();
    let delay = denoiser.delay_samples();

    let mut padded = clip.clone();
    padded.resize(clip.len() + delay + hop, 0.0);
    let frames = padded.len() / hop;
    let mut out = vec![0.0f32; frames * hop];
    for i in 0..frames {
        let r = i * hop..(i + 1) * hop;
        denoiser.process_frame(&padded[r.clone()], &mut out[r])?;
    }
    let cleaned: Vec<f32> = out.into_iter().skip(delay).take(clip.len()).collect();
    let noise_drop_db = noise_drop_db(&clip, &cleaned, hop);
    Ok(Comparison { original: Arc::new(clip), cleaned: Arc::new(cleaned), noise_drop_db })
}

/// Energy drop over the quietest 20% of frames of the original.
fn noise_drop_db(original: &[f32], cleaned: &[f32], hop: usize) -> f32 {
    let energy = |x: &[f32]| x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32;
    let mut frames: Vec<(f32, f32)> = original
        .chunks_exact(hop)
        .zip(cleaned.chunks_exact(hop))
        .map(|(o, c)| (energy(o), energy(c)))
        .collect();
    if frames.is_empty() {
        return 0.0;
    }
    frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = (frames.len() / 5).max(1);
    let (o, c) = frames[..n].iter().fold((0.0, 0.0), |(a, b), f| (a + f.0, b + f.1));
    if o <= 1e-12 {
        return 0.0;
    }
    (10.0 * (o / c.max(1e-12)).log10()).clamp(0.0, 80.0)
}

/// Plays the original and cleaned clips in sync; [`Player::set_cleaned`]
/// switches which one is heard without restarting.
pub struct Player {
    pos: Arc<AtomicUsize>,
    cleaned: Arc<AtomicBool>,
    len: usize,
    _stream: Stream,
}

impl Player {
    pub fn start(device: &Device, cmp: &Comparison, cleaned: bool, from: f32) -> Result<Self> {
        let supported = device.default_output_config()?;
        // Ask for 48 kHz directly; WASAPI converts in shared mode.
        let cfg = StreamConfig { sample_rate: SAMPLE_RATE, ..supported.config() };
        let len = cmp.original.len().min(cmp.cleaned.len());
        let pos = Arc::new(AtomicUsize::new(((from.clamp(0.0, 1.0)) * len as f32) as usize));
        let use_cleaned = Arc::new(AtomicBool::new(cleaned));
        let clips = (cmp.original.clone(), cmp.cleaned.clone());
        let stream = match supported.sample_format() {
            SampleFormat::F32 => playback::<f32>(device, &cfg, clips, &pos, &use_cleaned)?,
            SampleFormat::I16 => playback::<i16>(device, &cfg, clips, &pos, &use_cleaned)?,
            SampleFormat::I32 => playback::<i32>(device, &cfg, clips, &pos, &use_cleaned)?,
            SampleFormat::U16 => playback::<u16>(device, &cfg, clips, &pos, &use_cleaned)?,
            SampleFormat::I8 => playback::<i8>(device, &cfg, clips, &pos, &use_cleaned)?,
            SampleFormat::U8 => playback::<u8>(device, &cfg, clips, &pos, &use_cleaned)?,
            SampleFormat::F64 => playback::<f64>(device, &cfg, clips, &pos, &use_cleaned)?,
            f => bail!("unsupported output sample format {f:?}"),
        };
        stream.play()?;
        Ok(Self { pos, cleaned: use_cleaned, len, _stream: stream })
    }

    pub fn set_cleaned(&self, cleaned: bool) {
        self.cleaned.store(cleaned, Relaxed);
    }

    /// Playback position 0..=1.
    pub fn position(&self) -> f32 {
        self.pos.load(Relaxed).min(self.len) as f32 / self.len.max(1) as f32
    }

    pub fn is_done(&self) -> bool {
        self.pos.load(Relaxed) >= self.len
    }
}

fn playback<T>(
    device: &Device,
    cfg: &StreamConfig,
    (original, cleaned): (Arc<Vec<f32>>, Arc<Vec<f32>>),
    pos: &Arc<AtomicUsize>,
    use_cleaned: &Arc<AtomicBool>,
) -> Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = cfg.channels as usize;
    let pos = pos.clone();
    let use_cleaned = use_cleaned.clone();
    let len = original.len().min(cleaned.len());
    Ok(device.build_output_stream(
        cfg.clone(),
        move |data: &mut [T], _| {
            let src = if use_cleaned.load(Relaxed) { &cleaned } else { &original };
            let mut i = pos.load(Relaxed);
            for frame in data.chunks_mut(channels) {
                let s = if i < len { src[i] } else { 0.0 };
                i += 1;
                let v = T::from_sample(s);
                frame.iter_mut().for_each(|o| *o = v);
            }
            pos.store(i.min(len), Relaxed);
        },
        |e| eprintln!("playback error: {e}"),
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_drop_measures_quiet_frames() {
        let hop = 480;
        // Loud "speech" half, quiet "noise" half; cleaned version removes the noise by 20 dB.
        let mut original = vec![0.5f32; hop * 10];
        original.extend(vec![0.01f32; hop * 10]);
        let mut cleaned = vec![0.5f32; hop * 10];
        cleaned.extend(vec![0.001f32; hop * 10]);
        let db = noise_drop_db(&original, &cleaned, hop);
        assert!((db - 20.0).abs() < 0.1, "{db}");
    }

    /// Real model on a real recording: speech kept, aligned, noise removed.
    /// `CHILLMIC_TEST_WAV=noisy.wav cargo test --release -- --ignored`
    /// (48 kHz mono 16-bit, about 1 s of noise only at the start).
    #[test]
    #[ignore]
    fn compare_keeps_speech_aligned() {
        let path = std::env::var("CHILLMIC_TEST_WAV").expect("set CHILLMIC_TEST_WAV");
        let clip: Vec<f32> = hound::WavReader::open(path)
            .unwrap()
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect();
        let cmp = compare(clip, None).unwrap();
        assert_eq!(cmp.original.len(), cmp.cleaned.len());
        assert!(cmp.noise_drop_db > 20.0, "noise drop {}", cmp.noise_drop_db);
        // Cross-correlation peaks at lag 0 when the model delay is removed.
        let (o, c) = (&cmp.original[48_000..], &cmp.cleaned[48_000..]);
        let corr = |lag: usize| o.iter().zip(&c[lag..]).map(|(a, b)| a * b).sum::<f32>();
        let best = (0..2400).step_by(24).max_by(|a, b| corr(*a).total_cmp(&corr(*b))).unwrap();
        assert!(best < 48, "cleaned audio lags by {best} samples");
    }
}
