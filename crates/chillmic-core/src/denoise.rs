//! Thin wrapper around the DeepFilterNet3 tract runtime.

use anyhow::{ensure, Result};
use df::tract::{DfParams, DfTract, RuntimeParams};
use ndarray::{ArrayView2, ArrayViewMut2};

/// Sample rate DeepFilterNet3 works at.
pub const SAMPLE_RATE: u32 = 48_000;

/// Mono DeepFilterNet3 noise suppressor working on fixed-size frames.
pub struct Denoiser {
    model: DfTract,
}

impl Denoiser {
    /// Loads the embedded DeepFilterNet3 model.
    ///
    /// `atten_lim_db` caps how much noise is removed (e.g. `Some(30.0)` keeps
    /// some ambience, `None` removes as much as possible).
    pub fn new(atten_lim_db: Option<f32>) -> Result<Self> {
        let mut params = RuntimeParams::default_with_ch(1);
        if let Some(db) = atten_lim_db {
            params = params.with_atten_lim(db);
        }
        let model = DfTract::new(DfParams::default(), &params)?;
        ensure!(
            model.sr as u32 == SAMPLE_RATE,
            "model expects {} Hz, wanted {SAMPLE_RATE} Hz",
            model.sr
        );
        Ok(Self { model })
    }

    /// Number of samples per frame (10 ms at 48 kHz).
    pub fn hop_size(&self) -> usize {
        self.model.hop_size
    }

    /// Algorithmic delay of the model in samples.
    pub fn delay_samples(&self) -> usize {
        (self.model.fft_size - self.model.hop_size) + self.model.lookahead * self.model.hop_size
    }

    pub fn set_atten_lim(&mut self, db: f32) {
        self.model.set_atten_lim(db);
    }

    /// Denoises one frame of `hop_size()` samples. Returns the estimated
    /// local SNR in dB.
    pub fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> Result<f32> {
        let hop = self.hop_size();
        ensure!(input.len() == hop && output.len() == hop, "frame must be {hop} samples");
        let noisy = ArrayView2::from_shape((1, hop), input)?;
        let enh = ArrayViewMut2::from_shape((1, hop), output)?;
        self.model.process(noisy, enh)
    }
}
