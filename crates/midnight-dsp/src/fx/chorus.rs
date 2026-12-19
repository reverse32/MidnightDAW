//! Dual-Quadrature LFO Stereo Chorus / Ensemble effect.

use core::f32::consts::TAU;

use crate::math::{flush_denormal, sanitize_sample};

const CHORUS_BUF_LEN: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StereoChorusParams {
    pub rate_hz: f32,
    pub depth_ms: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for StereoChorusParams {
    fn default() -> Self {
        Self {
            rate_hz: 0.85,
            depth_ms: 4.5,
            feedback: 0.15,
            mix: 0.35,
        }
    }
}

/// Zero-allocation stereo chorus with quadrature L/R modulation for wide stereo ensembles.
#[derive(Clone, Debug)]
pub struct StereoChorus {
    sample_rate: f32,
    params: StereoChorusParams,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    lfo_phase: f32,
}

impl StereoChorus {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            params: StereoChorusParams::default(),
            buf_l: vec![0.0; CHORUS_BUF_LEN],
            buf_r: vec![0.0; CHORUS_BUF_LEN],
            write_pos: 0,
            lfo_phase: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
    }

    pub fn params(&self) -> &StereoChorusParams {
        &self.params
    }

    pub fn set_params(&mut self, params: StereoChorusParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
        self.lfo_phase = 0.0;
    }

    #[inline(always)]
    fn read_frac(buf: &[f32], write_pos: usize, delay_samples: f32) -> f32 {
        let d_int = delay_samples.floor() as usize;
        let frac = delay_samples - d_int as f32;
        let idx0 = (write_pos + CHORUS_BUF_LEN - d_int) % CHORUS_BUF_LEN;
        let idx1 = (idx0 + CHORUS_BUF_LEN - 1) % CHORUS_BUF_LEN;
        buf[idx0] * (1.0 - frac) + buf[idx1] * frac
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let sr = self.sample_rate;
        let dt = self.params.rate_hz.clamp(0.05, 8.0) / sr;
        let center_samples = 0.008 * sr; // 8 ms base delay
        let depth_samples = (self.params.depth_ms.clamp(0.2, 12.0) * 0.001) * sr;
        let fb = self.params.feedback.clamp(0.0, 0.7);
        let mix = self.params.mix.clamp(0.0, 1.0);

        // Quadrature rotation matrix avoids per-sample sin()/cos() libm calls.
        let step_rad = dt * TAU;
        let (step_s, step_c) = step_rad.sin_cos();
        let init_rad = self.lfo_phase * TAU;
        let (mut mod_l, mut mod_r) = init_rad.sin_cos();

        for i in 0..len {
            let del_l_samples =
                (center_samples + mod_l * depth_samples).clamp(2.0, (CHORUS_BUF_LEN - 4) as f32);
            let del_r_samples =
                (center_samples + mod_r * depth_samples).clamp(2.0, (CHORUS_BUF_LEN - 4) as f32);

            let wet_l = Self::read_frac(&self.buf_l, self.write_pos, del_l_samples);
            let wet_r = Self::read_frac(&self.buf_r, self.write_pos, del_r_samples);

            let in_l = left[i];
            let in_r = right[i];

            self.buf_l[self.write_pos] = flush_denormal(in_l + wet_l * fb);
            self.buf_r[self.write_pos] = flush_denormal(in_r + wet_r * fb);
            self.write_pos = (self.write_pos + 1) % CHORUS_BUF_LEN;

            let next_l = mod_l * step_c + mod_r * step_s;
            let next_r = mod_r * step_c - mod_l * step_s;
            mod_l = next_l;
            mod_r = next_r;

            left[i] = sanitize_sample(in_l * (1.0 - mix * 0.5) + wet_l * mix);
            right[i] = sanitize_sample(in_r * (1.0 - mix * 0.5) + wet_r * mix);
        }
        self.lfo_phase = (self.lfo_phase + dt * len as f32).fract();
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn chorus_creates_stereo_spread_from_mono_and_preserves_silence() {
        let mut chorus = StereoChorus::new(48_000.0);
        let mut sl = [0.0_f32; 256];
        let mut sr = [0.0_f32; 256];
        chorus.process_block(&mut sl, &mut sr);
        assert!(sl.iter().all(|&x| x == 0.0) && sr.iter().all(|&x| x == 0.0));

        let mut l: Vec<f32> = (0..4800)
            .map(|i| 0.4 * (TAU * 330.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut r = l.clone();
        chorus.process_block(&mut l, &mut r);

        let stereo_diff: f32 = l[1000..]
            .iter()
            .zip(r[1000..].iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            stereo_diff > 1.0,
            "expected stereo spread, diff={stereo_diff}"
        );
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
    }
}
