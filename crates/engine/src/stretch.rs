//! Time-stretch without pitch change (signalsmith-stretch).

use signalsmith_stretch::Stretch;

/// Interleaved-stereo time stretcher; the input/output length ratio sets the speed.
pub(crate) struct Stretcher {
    inner: Stretch,
}

impl Stretcher {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            inner: Stretch::preset_default(2, sample_rate),
        }
    }

    /// Turns `input.len() / 2` frames into `output.len() / 2` frames. Does not allocate.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        self.inner.process(input, output);
    }

    pub fn reset(&mut self) {
        self.inner.reset();
    }

    /// Pre-roll length `seek` wants: one block plus one interval, which is 2.5x the input latency.
    pub fn preroll_frames(&self) -> usize {
        self.inner.input_latency() * 5 / 2
    }

    /// Feeds interleaved `input` as pre-roll so output starts at once, without a silent gap.
    pub fn seek(&mut self, input: &[f32], speed: f64) {
        self.inner.seek(input, speed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn sine_block(start: usize, frames: usize) -> Vec<f32> {
        (start..start + frames)
            .flat_map(|i| {
                let s = 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / SR as f32).sin();
                [s, s]
            })
            .collect()
    }

    #[test]
    fn output_is_finite_and_bounded() {
        let mut st = Stretcher::new(SR);
        let mut out = vec![0.0; 683 * 2];
        let (mut sum_sq, mut n) = (0.0f32, 0usize);
        for b in 0..50 {
            st.process(&sine_block(b * 512, 512), &mut out);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            if b >= 20 {
                sum_sq += out.iter().map(|s| s * s).sum::<f32>();
                n += out.len();
            }
        }
        let rms = (sum_sq / n as f32).sqrt();
        assert!(rms > 0.1, "output is silent, rms {rms}");
    }

    #[test]
    fn preserves_pitch() {
        let mut st = Stretcher::new(SR);
        let mut out = vec![0.0; 683 * 2];
        let mut left = Vec::new();
        for b in 0..25 {
            st.process(&sine_block(b * 512, 512), &mut out);
            if b >= 20 {
                left.extend(out.chunks(2).map(|f| f[0]));
            }
        }
        let crossings = left
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        let hz = crossings as f32 * SR as f32 / left.len() as f32;
        assert!((hz - 440.0).abs() <= 10.0, "got {hz} Hz");
    }

    #[test]
    fn reset_clears_state() {
        let mut st = Stretcher::new(SR);
        let mut out = vec![0.0; 512 * 2];
        let noise: Vec<f32> = (0..512 * 2)
            .map(|i| ((i * 7919 % 1000) as f32 / 500.0) - 1.0)
            .collect();
        for _ in 0..20 {
            st.process(&noise, &mut out);
        }
        st.reset();
        let silence = vec![0.0; 512 * 2];
        let mut fresh = Stretcher::new(SR);
        let mut expected = vec![0.0; 512 * 2];
        // Compare against a fresh stretcher: any surviving noise tail shows up as a difference.
        let latency = st.inner.input_latency() + st.inner.output_latency();
        for _ in 0..(latency / 512 + 3) {
            st.process(&silence, &mut out);
            fresh.process(&silence, &mut expected);
            assert!(!out.is_empty());
            assert!(out.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 1e-6));
            assert!(out.iter().all(|s| s.abs() < 1e-6));
        }
    }
}
