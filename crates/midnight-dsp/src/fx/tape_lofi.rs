//! Warm Tape Wobble / Vinyl Lo-Fi effect (wow & flutter, tape saturation, tone roll-off, signal-gated hiss).

use core::f32::consts::TAU;

use crate::math::{flush_denormal, sanitize_sample, soft_clip_tanh, XorShift32};

const TAPE_BUF_LEN: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TapeLoFiParams {
    /// Slow tape speed drift (0.0..=1.0).
    pub wow: f32,
    /// Faster capstan flutter wobble (0.0..=1.0).
    pub flutter: f32,
    /// Warm asymmetric tape saturation (0.0..=1.0).
    pub saturation: f32,
    /// Warm tape-head low-pass cutoff in Hz (800.0..=18000.0).
    pub tone_hz: f32,
    /// Subtle signal-gated tape hiss & vinyl dust (0.0..=1.0).
    pub noise: f32,
    /// Wet/dry mix (0.0..=1.0).
    pub mix: f32,
}

impl Default for TapeLoFiParams {
    fn default() -> Self {
        Self {
            wow: 0.32,
            flutter: 0.22,
            saturation: 0.35,
            tone_hz: 6_200.0,
            noise: 0.08,
            mix: 1.0,
        }
    }
}

/// Zero-allocation Tape Wobble / Lo-Fi processor with cubic Hermite fractional delay.
#[derive(Clone, Debug)]
pub struct TapeLoFi {
    sample_rate: f32,
    params: TapeLoFiParams,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    wow_phase: f32,
    flutter_phase: f32,
    lp_l: f32,
    lp_r: f32,
    dc_x_l: f32,
    dc_y_l: f32,
    dc_x_r: f32,
    dc_y_r: f32,
    noise_env: f32,
    hiss_lp_l: f32,
    hiss_lp_r: f32,
    rng: XorShift32,
}

impl TapeLoFi {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            params: TapeLoFiParams::default(),
            buf_l: vec![0.0; TAPE_BUF_LEN],
            buf_r: vec![0.0; TAPE_BUF_LEN],
            write_pos: 0,
            wow_phase: 0.0,
            flutter_phase: 0.17,
            lp_l: 0.0,
            lp_r: 0.0,
            dc_x_l: 0.0,
            dc_y_l: 0.0,
            dc_x_r: 0.0,
            dc_y_r: 0.0,
            noise_env: 0.0,
            hiss_lp_l: 0.0,
            hiss_lp_r: 0.0,
            rng: XorShift32::new(0x5A17_7A9E),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
    }

    pub fn params(&self) -> &TapeLoFiParams {
        &self.params
    }

    pub fn set_params(&mut self, params: TapeLoFiParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
        self.wow_phase = 0.0;
        self.flutter_phase = 0.17;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        self.dc_x_l = 0.0;
        self.dc_y_l = 0.0;
        self.dc_x_r = 0.0;
        self.dc_y_r = 0.0;
        self.noise_env = 0.0;
        self.hiss_lp_l = 0.0;
        self.hiss_lp_r = 0.0;
    }

    /// 4-point cubic Hermite interpolation for smooth pitch modulation without high-end dulling.
    #[inline(always)]
    fn read_hermite(buf: &[f32], write_pos: usize, delay_samples: f32) -> f32 {
        let d_int = delay_samples.floor() as usize;
        let frac = delay_samples - d_int as f32;
        let mask = TAPE_BUF_LEN - 1;
        let idx0 = (write_pos + TAPE_BUF_LEN - d_int) & mask;
        let idx_m1 = (idx0 + 1) & mask;
        let idx1 = (idx0 + TAPE_BUF_LEN - 1) & mask;
        let idx2 = (idx0 + TAPE_BUF_LEN - 2) & mask;

        let ym1 = buf[idx_m1];
        let y0 = buf[idx0];
        let y1 = buf[idx1];
        let y2 = buf[idx2];

        let c0 = y0;
        let c1 = 0.5 * (y1 - ym1);
        let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
        let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);
        ((c3 * frac + c2) * frac + c1) * frac + c0
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        if len == 0 {
            return;
        }

        let sr = self.sample_rate;
        let wow_amt = self.params.wow.clamp(0.0, 1.0);
        let flutter_amt = self.params.flutter.clamp(0.0, 1.0);
        let sat = self.params.saturation.clamp(0.0, 1.0);
        let tone_hz = self.params.tone_hz.clamp(800.0, 18_000.0);
        let noise_amt = self.params.noise.clamp(0.0, 1.0);
        let mix = self.params.mix.clamp(0.0, 1.0);

        // Center delay ~12 ms gives ample headroom for wow+flutter modulation.
        let center_samples = (0.012 * sr).clamp(16.0, (TAPE_BUF_LEN / 2) as f32);
        let wow_depth = wow_amt * (0.0055 * sr); // up to ±5.5 ms slow pitch drift
        let flutter_depth = flutter_amt * (0.0012 * sr); // up to ±1.2 ms capstan flutter
        let max_delay = (TAPE_BUF_LEN - 6) as f32;

        // Quadrature rotation matrices for zero-trig per-sample wow & flutter LFOs.
        let wow_dt = 0.45 / sr;
        let (wow_ss, wow_sc) = (wow_dt * TAU).sin_cos();
        let (mut wow_s, mut wow_c) = (self.wow_phase * TAU).sin_cos();

        let flt_dt = 5.8 / sr;
        let (flt_ss, flt_sc) = (flt_dt * TAU).sin_cos();
        let (mut flt_s, mut flt_c) = (self.flutter_phase * TAU).sin_cos();

        // 1-pole low-pass coefficient for tape head warmth.
        let lp_a = 1.0 - (-TAU * tone_hz / sr).exp();
        // Gentle DC blocker (~12 Hz) to remove bias from asymmetric tape saturation.
        let dc_r = 1.0 - (TAU * 12.0 / sr).min(0.05);
        // Signal-gated noise envelope (~12 ms attack, ~350 ms release).
        let env_atk = 1.0 - (-1.0 / (0.012 * sr)).exp();
        let env_rel = 1.0 - (-1.0 / (0.350 * sr)).exp();

        let drive = 1.0 + sat * 4.2;
        let asym_bias = sat * 0.09;
        let asym_zero = soft_clip_tanh(asym_bias);
        let sat_norm = 1.0 / soft_clip_tanh(drive).max(0.25);

        let mask = TAPE_BUF_LEN - 1;

        for i in 0..len {
            let in_l = left[i];
            let in_r = right[i];

            self.buf_l[self.write_pos] = flush_denormal(in_l);
            self.buf_r[self.write_pos] = flush_denormal(in_r);

            // Slight L/R stereo drift on flutter gives authentic dual-track tape width.
            let del_l =
                (center_samples + wow_s * wow_depth + flt_s * flutter_depth).clamp(4.0, max_delay);
            let del_r = (center_samples
                + (wow_s * 0.96 + wow_c * 0.28) * wow_depth
                + flt_c * flutter_depth)
                .clamp(4.0, max_delay);

            let mut wet_l = Self::read_hermite(&self.buf_l, self.write_pos, del_l);
            let mut wet_r = Self::read_hermite(&self.buf_r, self.write_pos, del_r);

            self.write_pos = (self.write_pos + 1) & mask;

            // Warm asymmetric tape saturation + DC removal (exact zero on silence).
            if sat > 1.0e-4 {
                let s_l = (soft_clip_tanh(wet_l * drive + asym_bias) - asym_zero) * sat_norm;
                let s_r = (soft_clip_tanh(wet_r * drive + asym_bias) - asym_zero) * sat_norm;

                let dc_l = s_l - self.dc_x_l + dc_r * self.dc_y_l;
                self.dc_x_l = s_l;
                self.dc_y_l = flush_denormal(dc_l);

                let dc_r_out = s_r - self.dc_x_r + dc_r * self.dc_y_r;
                self.dc_x_r = s_r;
                self.dc_y_r = flush_denormal(dc_r_out);

                wet_l = wet_l * (1.0 - sat) + dc_l * sat;
                wet_r = wet_r * (1.0 - sat) + dc_r_out * sat;
            }

            // Tape-head low-pass warmth.
            self.lp_l = flush_denormal(self.lp_l + lp_a * (wet_l - self.lp_l));
            self.lp_r = flush_denormal(self.lp_r + lp_a * (wet_r - self.lp_r));
            wet_l = self.lp_l;
            wet_r = self.lp_r;

            // Signal-gated tape hiss & subtle vinyl dust (stays dead-silent on idle tracks).
            let level = in_l.abs().max(in_r.abs());
            let gate_target = if level > 1.0e-4 { 1.0 } else { 0.0 };
            let coeff = if gate_target > self.noise_env {
                env_atk
            } else {
                env_rel
            };
            self.noise_env =
                flush_denormal(self.noise_env + coeff * (gate_target - self.noise_env));

            if noise_amt > 1.0e-4 && self.noise_env > 1.0e-5 {
                let n_l = self.rng.next_bipolar();
                let n_r = self.rng.next_bipolar();
                // Gentle pink-ish tilt on hiss so it feels like warm cassette tape.
                self.hiss_lp_l = flush_denormal(self.hiss_lp_l + 0.25 * (n_l - self.hiss_lp_l));
                self.hiss_lp_r = flush_denormal(self.hiss_lp_r + 0.25 * (n_r - self.hiss_lp_r));

                // Rare soft vinyl dust tick.
                let crackle_roll = self.rng.next_bipolar() * 0.5 + 0.5;
                let crackle = if crackle_roll > 0.99965 {
                    (crackle_roll - 0.99965) * 420.0 * self.rng.next_bipolar()
                } else {
                    0.0
                };

                let noise_gain = noise_amt * 0.018 * self.noise_env;
                wet_l += (self.hiss_lp_l + crackle) * noise_gain;
                wet_r += (self.hiss_lp_r + crackle * 0.85) * noise_gain;
            }

            // Advance LFOs via rotation matrix.
            let next_ws = wow_s * wow_sc + wow_c * wow_ss;
            let next_wc = wow_c * wow_sc - wow_s * wow_ss;
            wow_s = next_ws;
            wow_c = next_wc;

            let next_fs = flt_s * flt_sc + flt_c * flt_ss;
            let next_fc = flt_c * flt_sc - flt_s * flt_ss;
            flt_s = next_fs;
            flt_c = next_fc;

            left[i] = sanitize_sample(in_l * (1.0 - mix) + wet_l * mix);
            right[i] = sanitize_sample(in_r * (1.0 - mix) + wet_r * mix);
        }

        self.wow_phase = (self.wow_phase + wow_dt * len as f32).fract();
        self.flutter_phase = (self.flutter_phase + flt_dt * len as f32).fract();
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn tape_lofi_preserves_silence_and_adds_warm_modulation() {
        let mut tape = TapeLoFi::new(48_000.0);
        let mut sl = [0.0_f32; 512];
        let mut sr = [0.0_f32; 512];
        tape.process_block(&mut sl, &mut sr);
        assert!(sl.iter().all(|&x| x == 0.0) && sr.iter().all(|&x| x == 0.0));

        let mut l: Vec<f32> = (0..4800)
            .map(|i| 0.45 * (TAU * 440.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut r = l.clone();
        tape.process_block(&mut l, &mut r);

        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        let energy: f32 = l[1000..].iter().map(|x| x * x).sum();
        assert!(
            energy > 10.0,
            "expected audible tape output, energy={energy}"
        );
        let stereo_diff: f32 = l[1000..]
            .iter()
            .zip(r[1000..].iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            stereo_diff > 0.5,
            "expected subtle stereo tape drift, diff={stereo_diff}"
        );
    }
}
