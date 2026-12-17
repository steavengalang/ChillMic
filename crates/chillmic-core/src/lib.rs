//! ChillMic core: offline AI noise suppression for microphones.

pub mod denoise;
pub mod devices;
pub mod pipeline;
pub mod resample;
pub mod voicecheck;

pub use cpal;
pub use denoise::{Denoiser, SAMPLE_RATE};
pub use pipeline::{Pipeline, PipelineConfig, Stats, ATTEN_UNLIMITED};
