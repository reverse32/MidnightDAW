//! Multi-stage Analog-Style Stereo Phaser (4/6/8-stage allpass cascade with resonant feedback).

use core::f32::consts::{PI, TAU};

use crate::math::{flush_denormal, sanitize_sample, soft_clip_tanh};

const MAX_STAGES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StereoPhaserParams {
    /// LFO sweep rate in Hz (0.05..=8.0).
    pub rate_hz: f32,
    /// LFO sweep depth (0.0..=1.0).
    pub depth: f32,
    /// Center notch frequency in Hz (150.0..=4000.0).
    pub center_hz: f32,
    /// Resonant feedback (-0.85..=0.85).
    pub feedback: f32,
    /// Number of 1st-order allpass stages (4, 6, or 8).
    pub stages: u8,
    /// Stereo L/R LFO phase offset (0.0..=0.5).
    pub stereo_phase: f32,
    /// Wet/dry mix (0.0..=1.0, 0.5 gives deepest notch cancellation).
    pub mix: f32,
}

impl Default for StereoPhaserParams {
    fn default() -> Self {
        Self {
            rate_hz: 0.38,
            depth: 0.78,
            center_hz: 820.0,
            feedback: 0.55,
            stages: 4,
            stereo_phase: 0.30,
            mix: 0.50,
        }
    }
}

/// Zero-allocation stereo allpass phaser inspired by classic 4-stage psychedelic pedals.
#[derive(Clone, Debug)]
pub struct StereoPhaser {
    sample_rate: f32,
    params: StereoPhaserParams,
    ap_l: [f32; MAX_STAGES],
    ap_r: [f32; MAX_STAGES],
    fb_l: f32,
    fb_r: f32,
    lfo_phase: f32,
}

impl StereoPhaser {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            params: StereoPhaserParams::default(),
            ap_l: [0.0; MAX_STAGES],
            ap_r: [0.0; MAX_STAGES],
            fb_l: 0.0,
            fb_r: 0.0,
            lfo_phase: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
    }

    pub fn params(&self) -> &StereoPhaserParams {
        &self.params
    }

    pub fn set_params(&mut self, params: StereoPhaserParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.ap_l = [0.0; MAX_STAGES];
        self.ap_r = [0.0; MAX_STAGES];
        self.fb_l = 0.0;
        self.fb_r = 0.0;
        self.lfo_phase = 0.0;
    }

    #[inline(always)]
    fn allpass_coeff(freq_hz: f32, sample_rate: f32) -> f32 {
        let fc = freq_hz.clamp(40.0, sample_rate * 0.40);
        let t = (PI * fc / sample_rate).tan();
        (1.0 - t) / (1.0 + t)
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        if len == 0 {
            return;
        }

        let sr = self.sample_rate;
        let rate = self.params.rate_hz.clamp(0.05, 8.0);
        let depth = self.params.depth.clamp(0.0, 1.0);
        let center_hz = self.params.center_hz.clamp(150.0, 4_000.0);
        let feedback = self.params.feedback.clamp(-0.85, 0.85);
        let stages = (self.params.stages.clamp(2, MAX_STAGES as u8) & !1).max(2) as usize;
        let stereo_offset = self.params.stereo_phase.clamp(0.0, 0.5);
        let mix = self.params.mix.clamp(0.0, 1.0);

        let dt = rate / sr;
        let (step_s, step_c) = (dt * TAU).sin_cos();

        let (mut lfo_ls, mut lfo_lc) = (self.lfo_phase * TAU).sin_cos();
        let (mut lfo_rs, mut lfo_rc) = ((self.lfo_phase + stereo_offset) * TAU).sin_cos();

        // Update allpass filter coefficients every 8 samples (control rate) for speed & smoothness.
        let mut a_l = 0.0_f32;
        let mut a_r = 0.0_f32;

        for i in 0..len {
            if (i & 7) == 0 {
                // Exponential pitch-space sweep (±2.2 octaves at full depth) sounds natural & lush.
                let oct_l = lfo_ls * depth * 2.2;
                let oct_r = lfo_rs * depth * 2.2;
                let f_l = center_hz * 2.0_f32.powf(oct_l);
                let f_r = center_hz * 2.0_f32.powf(oct_r);
                a_l = Self::allpass_coeff(f_l, sr);
                a_r = Self::allpass_coeff(f_r, sr);
            }

            let in_l = left[i];
            let in_r = right[i];

            let mut x_l = in_l + soft_clip_tanh(self.fb_l * feedback);
            let mut x_r = in_r + soft_clip_tanh(self.fb_r * feedback);

            for s in 0..stages {
                let y_l = a_l * x_l + self.ap_l[s];
                self.ap_l[s] = flush_denormal(x_l - a_l * y_l);
                x_l = y_l;

                let y_r = a_r * x_r + self.ap_r[s];
                self.ap_r[s] = flush_denormal(x_r - a_r * y_r);
                x_r = y_r;
            }

            self.fb_l = flush_denormal(x_l);
            self.fb_r = flush_denormal(x_r);

            left[i] = sanitize_sample(in_l * (1.0 - mix) + x_l * mix);
            right[i] = sanitize_sample(in_r * (1.0 - mix) + x_r * mix);

            // Advance quadrature LFOs.
            let n_ls = lfo_ls * step_c + lfo_lc * step_s;
            let n_lc = lfo_lc * step_c - lfo_ls * step_s;
            lfo_ls = n_ls;
            lfo_lc = n_lc;

            let n_rs = lfo_rs * step_c + lfo_rc * step_s;
            let n_rc = lfo_rc * step_c - lfo_rs * step_s;
            lfo_rs = n_rs;
            lfo_rc = n_rc;
        }

        self.lfo_phase = (self.lfo_phase + dt * len as f32).fract();
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn phaser_preserves_silence_and_creates_stereo_sweep() {
        let mut phaser = StereoPhaser::new(48_000.0);
        let mut sl = [0.0_f32; 256];
        let mut sr = [0.0_f32; 256];
        phaser.process_block(&mut sl, &mut sr);
        assert!(sl.iter().all(|&x| x == 0.0) && sr.iter().all(|&x| x == 0.0));

        // Rich harmonic test signal (saw-like sum of harmonics).
        let mut l: Vec<f32> = (0..9600)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                0.25 * (TAU * 220.0 * t).sin()
                    + 0.15 * (TAU * 440.0 * t).sin()
                    + 0.10 * (TAU * 880.0 * t).sin()
            })
            .collect();
        let mut r = l.clone();
        phaser.process_block(&mut l, &mut r);

        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        let stereo_diff: f32 = l[1000..]
            .iter()
            .zip(r[1000..].iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            stereo_diff > 5.0,
            "expected stereo phaser movement, diff={stereo_diff}"
        );
    }
}
