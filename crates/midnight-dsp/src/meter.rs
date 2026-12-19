//! Real-time stereo peak/RMS/correlation and ITU-R BS.1770 K-weighted LUFS metering.

use core::f32::consts::{FRAC_1_SQRT_2, LN_10};

use crate::filter::Biquad;
use crate::math::{flush_denormal, linear_to_db, DB_FLOOR};

/// Snapshot of stereo metering values ready for lock-free UI telemetry.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MeterReading {
    pub peak_l_db: f32,
    pub peak_r_db: f32,
    pub rms_l_db: f32,
    pub rms_r_db: f32,
    pub correlation: f32,
    pub momentary_lufs: f32,
    pub clipped: bool,
}

impl Default for MeterReading {
    fn default() -> Self {
        Self {
            peak_l_db: DB_FLOOR,
            peak_r_db: DB_FLOOR,
            rms_l_db: DB_FLOOR,
            rms_r_db: DB_FLOOR,
            correlation: 1.0,
            momentary_lufs: DB_FLOOR,
            clipped: false,
        }
    }
}

/// Zero-allocation stereo meter with peak hold, RMS, phase correlation, and momentary LUFS.
#[derive(Clone, Debug)]
pub struct StereoMeter {
    sample_rate: f32,
    peak_l: f32,
    peak_r: f32,
    rms2_l: f32,
    rms2_r: f32,
    corr_num: f32,
    corr_den_l: f32,
    corr_den_r: f32,
    k_shelf_l: Biquad,
    k_shelf_r: Biquad,
    k_hp_l: Biquad,
    k_hp_r: Biquad,
    lufs_power: f32,
    clipped: bool,
    peak_decay_coeff: f32,
    rms_coeff: f32,
    lufs_coeff: f32,
}

impl Default for StereoMeter {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl StereoMeter {
    pub fn new(sample_rate: f32) -> Self {
        let mut m = Self {
            sample_rate: 48_000.0,
            peak_l: 0.0,
            peak_r: 0.0,
            rms2_l: 0.0,
            rms2_r: 0.0,
            corr_num: 0.0,
            corr_den_l: 0.0,
            corr_den_r: 0.0,
            k_shelf_l: Biquad::bypass(),
            k_shelf_r: Biquad::bypass(),
            k_hp_l: Biquad::bypass(),
            k_hp_r: Biquad::bypass(),
            lufs_power: 0.0,
            clipped: false,
            peak_decay_coeff: 0.999,
            rms_coeff: 0.001,
            lufs_coeff: 0.0001,
        };
        m.set_sample_rate(sample_rate);
        m
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        self.sample_rate = sr;
        // Peak decays ~20 dB/s
        self.peak_decay_coeff = (-LN_10 / sr).exp();
        // RMS integration ~300 ms
        self.rms_coeff = 1.0 - (-1.0 / (0.300 * sr)).exp();
        // Momentary LUFS ~400 ms window
        self.lufs_coeff = 1.0 - (-1.0 / (0.400 * sr)).exp();

        // ITU-R BS.1770 K-weighting pre-filters
        self.k_shelf_l
            .set_high_shelf(1681.97, FRAC_1_SQRT_2, 4.0, sr);
        self.k_shelf_r
            .set_high_shelf(1681.97, FRAC_1_SQRT_2, 4.0, sr);
        self.k_hp_l.set_high_pass(38.13, 0.5003, sr);
        self.k_hp_r.set_high_pass(38.13, 0.5003, sr);
    }

    pub fn reset(&mut self) {
        self.peak_l = 0.0;
        self.peak_r = 0.0;
        self.rms2_l = 0.0;
        self.rms2_r = 0.0;
        self.corr_num = 0.0;
        self.corr_den_l = 0.0;
        self.corr_den_r = 0.0;
        self.lufs_power = 0.0;
        self.clipped = false;
        self.k_shelf_l.reset();
        self.k_shelf_r.reset();
        self.k_hp_l.reset();
        self.k_hp_r.reset();
    }

    pub fn clear_clip(&mut self) {
        self.clipped = false;
    }

    /// Process a stereo block of samples.
    pub fn process_block(&mut self, left: &[f32], right: &[f32]) {
        let len = left.len().min(right.len());
        for i in 0..len {
            let l = if left[i].is_finite() { left[i] } else { 0.0 };
            let r = if right[i].is_finite() { right[i] } else { 0.0 };

            let al = l.abs();
            let ar = r.abs();
            if al > 1.0 || ar > 1.0 {
                self.clipped = true;
            }

            self.peak_l = flush_denormal((self.peak_l * self.peak_decay_coeff).max(al));
            self.peak_r = flush_denormal((self.peak_r * self.peak_decay_coeff).max(ar));

            self.rms2_l = flush_denormal(self.rms2_l + (l * l - self.rms2_l) * self.rms_coeff);
            self.rms2_r = flush_denormal(self.rms2_r + (r * r - self.rms2_r) * self.rms_coeff);

            self.corr_num =
                flush_denormal(self.corr_num + (l * r - self.corr_num) * self.rms_coeff);
            self.corr_den_l =
                flush_denormal(self.corr_den_l + (l * l - self.corr_den_l) * self.rms_coeff);
            self.corr_den_r =
                flush_denormal(self.corr_den_r + (r * r - self.corr_den_r) * self.rms_coeff);

            let kl = self.k_hp_l.process(self.k_shelf_l.process(l));
            let kr = self.k_hp_r.process(self.k_shelf_r.process(r));
            let power = kl * kl + kr * kr;
            self.lufs_power =
                flush_denormal(self.lufs_power + (power - self.lufs_power) * self.lufs_coeff);
        }
    }

    pub fn reading(&self) -> MeterReading {
        let denom = (self.corr_den_l * self.corr_den_r).sqrt();
        let correlation = if denom > 1e-12 {
            (self.corr_num / denom).clamp(-1.0, 1.0)
        } else {
            1.0
        };
        let lufs = if self.lufs_power > 1e-10 {
            (-0.691 + 10.0 * self.lufs_power.log10()).clamp(DB_FLOOR, 6.0)
        } else {
            DB_FLOOR
        };
        MeterReading {
            peak_l_db: linear_to_db(self.peak_l),
            peak_r_db: linear_to_db(self.peak_r),
            rms_l_db: linear_to_db(self.rms2_l.sqrt()),
            rms_r_db: linear_to_db(self.rms2_r.sqrt()),
            correlation,
            momentary_lufs: lufs,
            clipped: self.clipped,
        }
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn stereo_meter_tracks_mono_and_inverted_correlation() {
        let sr = 48_000.0;
        let mut meter = StereoMeter::new(sr);
        let mono: Vec<f32> = (0..24_000)
            .map(|i| 0.5 * (TAU * 440.0 * i as f32 / sr).sin())
            .collect();
        meter.process_block(&mono, &mono);
        let r = meter.reading();
        assert!(r.correlation > 0.99);
        assert!((r.peak_l_db - (-6.02)).abs() < 0.3);
        assert!(!r.clipped);

        let inv: Vec<f32> = mono.iter().map(|x| -x).collect();
        meter.reset();
        meter.process_block(&mono, &inv);
        assert!(meter.reading().correlation < -0.99);
    }
}
