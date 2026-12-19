//! Dynamics Compressor and Lookahead Brickwall Master Limiter.

use crate::math::{db_to_linear, flush_denormal, linear_to_db, sanitize_sample};

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    /// Optional sidechain trigger track index for ducking (None = self-keyed).
    #[cfg_attr(feature = "serde", serde(default))]
    pub sidechain_track: Option<usize>,
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            threshold_db: -14.0,
            ratio: 3.5,
            attack_ms: 8.0,
            release_ms: 110.0,
            knee_db: 4.0,
            makeup_db: 2.0,
            sidechain_track: None,
        }
    }
}

/// Stereo-linked feed-forward dynamics compressor with soft knee and GR metering.
#[derive(Clone, Debug)]
pub struct Compressor {
    sample_rate: f32,
    params: CompressorParams,
    env_db: f32,
    gain_reduction_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            params: CompressorParams::default(),
            env_db: -96.0,
            gain_reduction_db: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
    }

    pub fn params(&self) -> &CompressorParams {
        &self.params
    }

    pub fn set_params(&mut self, params: CompressorParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.env_db = -96.0;
        self.gain_reduction_db = 0.0;
    }

    /// Current gain reduction in dB (`>= 0.0`, e.g. `4.5` means 4.5 dB of compression).
    pub fn gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_inner(left, right, None);
    }

    /// Processes `left`/`right` using an external `sc_left`/`sc_right` sidechain detector signal.
    pub fn process_block_with_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sc_left: &[f32],
        sc_right: &[f32],
    ) {
        self.process_inner(left, right, Some((sc_left, sc_right)));
    }

    fn process_inner(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sidechain: Option<(&[f32], &[f32])>,
    ) {
        let len = match sidechain {
            Some((scl, scr)) => left.len().min(right.len()).min(scl.len()).min(scr.len()),
            None => left.len().min(right.len()),
        };
        let sr = self.sample_rate;
        let att_c = (-1.0 / ((self.params.attack_ms.max(0.2) * 0.001) * sr)).exp();
        let rel_c = (-1.0 / ((self.params.release_ms.max(5.0) * 0.001) * sr)).exp();

        let thresh = self.params.threshold_db.clamp(-60.0, 0.0);
        let ratio = self.params.ratio.clamp(1.0, 20.0);
        let knee = self.params.knee_db.clamp(0.0, 24.0);
        let makeup_lin = db_to_linear(self.params.makeup_db.clamp(-12.0, 24.0));

        let mut max_gr = 0.0_f32;
        for i in 0..len {
            let peak = match sidechain {
                Some((scl, scr)) => scl[i].abs().max(scr[i].abs()),
                None => left[i].abs().max(right[i].abs()),
            };
            let in_db = linear_to_db(peak);

            if in_db > self.env_db {
                self.env_db = in_db + att_c * (self.env_db - in_db);
            } else {
                self.env_db = in_db + rel_c * (self.env_db - in_db);
            }

            let overshoot = self.env_db - thresh;
            let gr_db = if knee > 0.01 && overshoot > -knee * 0.5 && overshoot < knee * 0.5 {
                let x = overshoot + knee * 0.5;
                ((1.0 - 1.0 / ratio) * x * x) / (2.0 * knee)
            } else if overshoot > 0.0 {
                overshoot * (1.0 - 1.0 / ratio)
            } else {
                0.0
            };

            max_gr = max_gr.max(gr_db);
            let gain = db_to_linear(-gr_db) * makeup_lin;
            left[i] = sanitize_sample(flush_denormal(left[i] * gain));
            right[i] = sanitize_sample(flush_denormal(right[i] * gain));
        }
        self.gain_reduction_db = max_gr;
    }
}

const LIMITER_LOOKAHEAD: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MasterLimiterParams {
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub input_gain_db: f32,
}

impl Default for MasterLimiterParams {
    fn default() -> Self {
        Self {
            ceiling_db: -0.3,
            release_ms: 80.0,
            input_gain_db: 0.0,
        }
    }
}

/// True lookahead brickwall master limiter guaranteeing outputs stay within ceiling.
#[derive(Clone, Debug)]
pub struct MasterLimiter {
    sample_rate: f32,
    params: MasterLimiterParams,
    ring_l: [f32; LIMITER_LOOKAHEAD],
    ring_r: [f32; LIMITER_LOOKAHEAD],
    ring_pos: usize,
    gain_smooth: f32,
    gain_reduction_db: f32,
}

impl MasterLimiter {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            params: MasterLimiterParams::default(),
            ring_l: [0.0; LIMITER_LOOKAHEAD],
            ring_r: [0.0; LIMITER_LOOKAHEAD],
            ring_pos: 0,
            gain_smooth: 1.0,
            gain_reduction_db: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
    }

    pub fn params(&self) -> &MasterLimiterParams {
        &self.params
    }

    pub fn set_params(&mut self, params: MasterLimiterParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.ring_l.fill(0.0);
        self.ring_r.fill(0.0);
        self.ring_pos = 0;
        self.gain_smooth = 1.0;
        self.gain_reduction_db = 0.0;
    }

    pub fn gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let sr = self.sample_rate;
        let ceiling_lin = db_to_linear(self.params.ceiling_db.clamp(-12.0, -0.05));
        let in_gain = db_to_linear(self.params.input_gain_db.clamp(-12.0, 24.0));
        let rel_c = (-1.0 / ((self.params.release_ms.max(10.0) * 0.001) * sr)).exp();

        let mut min_gain = 1.0_f32;
        for i in 0..len {
            let in_l = sanitize_sample(left[i] * in_gain);
            let in_r = sanitize_sample(right[i] * in_gain);

            // Pop delayed sample while pushing new lookahead sample.
            let del_l = self.ring_l[self.ring_pos];
            let del_r = self.ring_r[self.ring_pos];
            self.ring_l[self.ring_pos] = in_l;
            self.ring_r[self.ring_pos] = in_r;
            self.ring_pos = (self.ring_pos + 1) % LIMITER_LOOKAHEAD;

            // Scan lookahead window for upcoming peak to drop gain ahead of transient.
            let mut max_peak = 0.0_f32;
            for k in 0..LIMITER_LOOKAHEAD {
                let p = self.ring_l[k].abs().max(self.ring_r[k].abs());
                if p > max_peak {
                    max_peak = p;
                }
            }

            let target_gain = if max_peak > ceiling_lin {
                ceiling_lin / max_peak
            } else {
                1.0
            };

            if target_gain < self.gain_smooth {
                // Fast lookahead attack across ~1.3ms
                let att_c = 1.0 / (LIMITER_LOOKAHEAD as f32 * 0.45);
                self.gain_smooth += (target_gain - self.gain_smooth) * att_c;
            } else {
                self.gain_smooth = target_gain + rel_c * (self.gain_smooth - target_gain);
            }

            // Safety brickwall clamp on the delayed sample itself.
            let del_peak = del_l.abs().max(del_r.abs());
            let safe_gain = if del_peak * self.gain_smooth > ceiling_lin {
                ceiling_lin / del_peak
            } else {
                self.gain_smooth
            };
            min_gain = min_gain.min(safe_gain);

            left[i] = flush_denormal(del_l * safe_gain);
            right[i] = flush_denormal(del_r * safe_gain);
        }
        self.gain_reduction_db = (-linear_to_db(min_gain)).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn compressor_reduces_loud_signal() {
        let mut comp = Compressor::new(48_000.0);
        comp.set_params(CompressorParams {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 2.0,
            release_ms: 50.0,
            knee_db: 0.0,
            makeup_db: 0.0,
            sidechain_track: None,
        });
        let mut l = vec![0.5_f32; 4800]; // -6 dBFS, 12 dB over threshold
        let mut r = l.clone();
        comp.process_block(&mut l, &mut r);
        assert!(comp.gain_reduction_db() > 6.0);
        assert!(l[4799] < 0.25);
    }

    #[test]
    fn compressor_sidechain_ducks_target_signal() {
        let mut comp = Compressor::new(48_000.0);
        comp.set_params(CompressorParams {
            threshold_db: -24.0,
            ratio: 8.0,
            attack_ms: 1.0,
            release_ms: 80.0,
            knee_db: 0.0,
            makeup_db: 0.0,
            sidechain_track: Some(0),
        });
        let mut l = vec![0.05_f32; 2400]; // quiet pad well below -24 dB threshold (~-26 dB)
        let mut r = l.clone();
        let sc = vec![0.8_f32; 2400]; // loud kick sidechain trigger
        comp.process_block_with_sidechain(&mut l, &mut r, &sc, &sc);
        assert!(comp.gain_reduction_db() > 12.0);
        assert!(l[2399] < 0.02);
    }

    #[test]
    fn master_limiter_strictly_enforces_ceiling_on_overdrive() {
        let sr = 48_000.0;
        let mut lim = MasterLimiter::new(sr);
        lim.set_params(MasterLimiterParams {
            ceiling_db: -0.3,
            release_ms: 50.0,
            input_gain_db: 12.0, // +12 dB hot input
        });
        let mut l: Vec<f32> = (0..4800)
            .map(|i| 0.9 * (TAU * 220.0 * i as f32 / sr).sin())
            .collect();
        let mut r = l.clone();
        lim.process_block(&mut l, &mut r);

        let max_out = l
            .iter()
            .chain(r.iter())
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        let ceiling_lin = db_to_linear(-0.3);
        assert!(
            max_out <= ceiling_lin + 1e-5,
            "limiter exceeded ceiling: {max_out} > {ceiling_lin}"
        );
        assert!(lim.gain_reduction_db() > 8.0);
    }
}
