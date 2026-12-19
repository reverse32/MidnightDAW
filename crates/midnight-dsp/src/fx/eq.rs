//! 4-Band Stereo Parametric EQ + optional high-pass rumble cut with exact curve query.

use core::f32::consts::FRAC_1_SQRT_2;

use crate::filter::Biquad;
use crate::math::{flush_denormal, sanitize_sample};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EqBandKind {
    LowShelf,
    Peak,
    HighShelf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EqBandParams {
    pub enabled: bool,
    pub kind: EqBandKind,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParametricEqParams {
    pub hpf_enabled: bool,
    pub hpf_hz: f32,
    pub bands: [EqBandParams; 4],
}

impl Default for ParametricEqParams {
    fn default() -> Self {
        Self {
            hpf_enabled: false,
            hpf_hz: 35.0,
            bands: [
                EqBandParams {
                    enabled: true,
                    kind: EqBandKind::LowShelf,
                    freq_hz: 100.0,
                    gain_db: 0.0,
                    q: 0.707,
                },
                EqBandParams {
                    enabled: true,
                    kind: EqBandKind::Peak,
                    freq_hz: 420.0,
                    gain_db: 0.0,
                    q: 1.1,
                },
                EqBandParams {
                    enabled: true,
                    kind: EqBandKind::Peak,
                    freq_hz: 2400.0,
                    gain_db: 0.0,
                    q: 1.1,
                },
                EqBandParams {
                    enabled: true,
                    kind: EqBandKind::HighShelf,
                    freq_hz: 8500.0,
                    gain_db: 0.0,
                    q: 0.707,
                },
            ],
        }
    }
}

/// Zero-allocation 4-band stereo parametric equalizer with optional 12 dB/oct HPF.
#[derive(Clone, Debug)]
pub struct ParametricEq {
    sample_rate: f32,
    params: ParametricEqParams,
    hpf_l: Biquad,
    hpf_r: Biquad,
    bands_l: [Biquad; 4],
    bands_r: [Biquad; 4],
}

impl ParametricEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            sample_rate: sample_rate.max(8_000.0),
            params: ParametricEqParams::default(),
            hpf_l: Biquad::bypass(),
            hpf_r: Biquad::bypass(),
            bands_l: [Biquad::bypass(); 4],
            bands_r: [Biquad::bypass(); 4],
        };
        eq.update_coefficients();
        eq
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.update_coefficients();
    }

    pub fn params(&self) -> &ParametricEqParams {
        &self.params
    }

    pub fn set_params(&mut self, params: ParametricEqParams) {
        self.params = params;
        self.update_coefficients();
    }

    pub fn reset(&mut self) {
        self.hpf_l.reset();
        self.hpf_r.reset();
        for b in &mut self.bands_l {
            b.reset();
        }
        for b in &mut self.bands_r {
            b.reset();
        }
    }

    fn update_coefficients(&mut self) {
        let sr = self.sample_rate;
        if self.params.hpf_enabled {
            let f = self.params.hpf_hz.clamp(20.0, 400.0);
            self.hpf_l.set_high_pass(f, FRAC_1_SQRT_2, sr);
            self.hpf_r.set_high_pass(f, FRAC_1_SQRT_2, sr);
        } else {
            self.hpf_l = Biquad::bypass();
            self.hpf_r = Biquad::bypass();
        }

        for i in 0..4 {
            let bp = &self.params.bands[i];
            if !bp.enabled || bp.gain_db.abs() < 0.01 {
                self.bands_l[i].set_coefficients(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
                self.bands_r[i].set_coefficients(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
                continue;
            }
            let freq = bp.freq_hz.clamp(20.0, sr * 0.45);
            let q = bp.q.clamp(0.25, 12.0);
            let gain = bp.gain_db.clamp(-18.0, 18.0);
            match bp.kind {
                EqBandKind::LowShelf => {
                    self.bands_l[i].set_low_shelf(freq, q, gain, sr);
                    self.bands_r[i].set_low_shelf(freq, q, gain, sr);
                }
                EqBandKind::Peak => {
                    self.bands_l[i].set_peaking(freq, q, gain, sr);
                    self.bands_r[i].set_peaking(freq, q, gain, sr);
                }
                EqBandKind::HighShelf => {
                    self.bands_l[i].set_high_shelf(freq, q, gain, sr);
                    self.bands_r[i].set_high_shelf(freq, q, gain, sr);
                }
            }
        }
    }

    /// Exact summed frequency response magnitude (dB) at `freq_hz` for UI EQ curve display.
    pub fn total_magnitude_db(&self, freq_hz: f32) -> f32 {
        let sr = self.sample_rate;
        let mut db = if self.params.hpf_enabled {
            self.hpf_l.magnitude_db(freq_hz, sr)
        } else {
            0.0
        };
        for i in 0..4 {
            if self.params.bands[i].enabled {
                db += self.bands_l[i].magnitude_db(freq_hz, sr);
            }
        }
        db
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let hpf = self.params.hpf_enabled;
        for i in 0..len {
            let mut l = left[i];
            let mut r = right[i];
            if hpf {
                l = self.hpf_l.process(l);
                r = self.hpf_r.process(r);
            }
            for b in 0..4 {
                if self.params.bands[b].enabled {
                    l = self.bands_l[b].process(l);
                    r = self.bands_r[b].process(r);
                }
            }
            left[i] = sanitize_sample(flush_denormal(l));
            right[i] = sanitize_sample(flush_denormal(r));
        }
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;
    use crate::math::linear_to_db;

    #[test]
    fn parametric_eq_boosts_and_matches_curve() {
        let sr = 48_000.0;
        let mut eq = ParametricEq::new(sr);
        let mut p = ParametricEqParams::default();
        p.bands[1].gain_db = 6.0;
        p.bands[1].freq_hz = 1000.0;
        p.bands[1].q = 1.4;
        eq.set_params(p);

        let predicted = eq.total_magnitude_db(1000.0);
        assert!((predicted - 6.0).abs() < 0.1);

        let mut l: Vec<f32> = (0..8000)
            .map(|i| 0.25 * (TAU * 1000.0 * i as f32 / sr).sin())
            .collect();
        let mut r = l.clone();
        eq.process_block(&mut l, &mut r);

        let peak = l[4000..].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let measured_gain = linear_to_db(peak / 0.25);
        assert!((measured_gain - predicted).abs() < 0.25);
    }
}
