//! Minimal streaming linear resampler, used only when the microphone does not
//! run at 48 kHz. Good enough for speech; swap for a sinc resampler later.

pub struct LinearResampler {
    /// Input samples per output sample.
    step: f64,
    /// Fractional read position relative to `prev`.
    pos: f64,
    prev: f32,
}

impl LinearResampler {
    pub fn new(from_hz: u32, to_hz: u32) -> Self {
        Self { step: from_hz as f64 / to_hz as f64, pos: 0.0, prev: 0.0 }
    }

    pub fn is_passthrough(&self) -> bool {
        self.step == 1.0
    }

    /// Resamples `input`, appending to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.is_passthrough() {
            out.extend_from_slice(input);
            return;
        }
        // Virtual signal: [prev, input[0], input[1], ...], index 0 = prev.
        let len = input.len() as f64;
        while self.pos < len {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.prev } else { input[i - 1] };
            let b = input[i];
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= len;
        if let Some(&last) = input.last() {
            self.prev = last;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_keeps_samples() {
        let mut r = LinearResampler::new(48_000, 48_000);
        let mut out = Vec::new();
        r.process(&[1.0, 2.0, 3.0], &mut out);
        assert_eq!(out, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn ratio_is_respected_across_chunks() {
        let mut r = LinearResampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..100 {
            r.process(&[0.0; 441], &mut out);
        }
        // 44_100 input samples -> ~48_000 output samples.
        assert!((out.len() as i64 - 48_000).abs() <= 2, "got {}", out.len());
    }

    #[test]
    fn upsample_interpolates() {
        let mut r = LinearResampler::new(24_000, 48_000);
        let mut out = Vec::new();
        r.process(&[2.0, 4.0], &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0]);
    }
}
