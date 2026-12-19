//! Zero-Delay Feedback State-Variable Filter (ZDF SVF) and Audio EQ Cookbook Biquad filter.

use core::f32::consts::PI;

use crate::math::{flush_denormal, linear_to_db, soft_clip_tanh};

/// Multi-mode filter response selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FilterMode {
    #[default]
    LowPass,
    HighPass,
    BandPass,
    Notch,
}

impl FilterMode {
    pub const ALL: [Self; 4] = [Self::LowPass, Self::HighPass, Self::BandPass, Self::Notch];

    pub const fn name(self) -> &'static str {
        match self {
            Self::LowPass => "LowPass",
            Self::HighPass => "HighPass",
            Self::BandPass => "BandPass",
            Self::Notch => "Notch",
        }
    }
}

/// Cytomic / Topology-Preserving Transform Zero-Delay Feedback State-Variable Filter.
/// Unconditionally stable under fast cutoff modulation and supports internal saturation drive.
#[derive(Clone, Debug)]
pub struct ZdfSvf {
    ic1eq: f32,
    ic2eq: f32,
    g: f32,
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    mode: FilterMode,
}

impl Default for ZdfSvf {
    fn default() -> Self {
        let mut f = Self {
            ic1eq: 0.0,
            ic2eq: 0.0,
            g: 0.1,
            k: 2.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            mode: FilterMode::LowPass,
        };
        f.set_params(FilterMode::LowPass, 2000.0, 0.2, 48_000.0);
        f
    }
}

impl ZdfSvf {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
    }

    /// Update filter coefficients (`cutoff_hz` clamped to `[20, 0.45 * sr]`, `resonance` in `[0, 0.98]`).
    #[inline]
    pub fn set_params(
        &mut self,
        mode: FilterMode,
        cutoff_hz: f32,
        resonance: f32,
        sample_rate: f32,
    ) {
        self.mode = mode;
        let sr = sample_rate.max(8_000.0);
        let cutoff = cutoff_hz.clamp(20.0, sr * 0.45);
        let res = resonance.clamp(0.0, 0.98);
        self.g = (PI * cutoff / sr).tan();
        self.k = 2.0 - 2.0 * res;
        self.a1 = 1.0 / (1.0 + self.g * (self.g + self.k));
        self.a2 = self.g * self.a1;
        self.a3 = self.g * self.a2;
    }

    /// Copy precomputed filter coefficients from another [`ZdfSvf`] without calling `tan()`.
    #[inline(always)]
    pub fn copy_coeffs_from(&mut self, other: &Self) {
        self.mode = other.mode;
        self.g = other.g;
        self.k = other.k;
        self.a1 = other.a1;
        self.a2 = other.a2;
        self.a3 = other.a3;
    }

    #[inline(always)]
    pub fn process(&mut self, input: f32) -> f32 {
        self.process_with_drive(input, 0.0)
    }

    /// Process one sample with optional internal feedback saturation `drive` in `[0.0, 1.0]`.
    #[inline]
    pub fn process_with_drive(&mut self, input: f32, drive: f32) -> f32 {
        let v3 = input - self.ic2eq;
        let v1 = self.a1 * self.ic1eq + self.a2 * v3;
        let v2 = self.ic2eq + self.a2 * self.ic1eq + self.a3 * v3;

        let next_ic1 = 2.0 * v1 - self.ic1eq;
        self.ic1eq = if drive > 0.005 {
            let d = 1.0 + drive.clamp(0.0, 1.0) * 3.0;
            let scale = 0.25 * d;
            flush_denormal(soft_clip_tanh(next_ic1 * scale) / scale)
        } else {
            flush_denormal(next_ic1)
        };
        self.ic2eq = flush_denormal(2.0 * v2 - self.ic2eq);

        match self.mode {
            FilterMode::LowPass => v2,
            FilterMode::BandPass => v1,
            FilterMode::HighPass => input - self.k * v1 - v2,
            FilterMode::Notch => input - self.k * v1,
        }
    }
}

/// Direct Form II Transposed Biquad filter with exact complex magnitude query for EQ graphing.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::bypass()
    }
}

impl Biquad {
    pub const fn bypass() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    pub fn set_coefficients(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        let inv_a0 = if a0.abs() > 1e-12 { 1.0 / a0 } else { 1.0 };
        self.b0 = b0 * inv_a0;
        self.b1 = b1 * inv_a0;
        self.b2 = b2 * inv_a0;
        self.a1 = a1 * inv_a0;
        self.a2 = a2 * inv_a0;
    }

    pub fn set_low_pass(&mut self, freq_hz: f32, q: f32, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sr * 0.45) / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.clamp(0.1, 20.0));
        let b0 = (1.0 - cos_w0) * 0.5;
        let b1 = 1.0 - cos_w0;
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn set_high_pass(&mut self, freq_hz: f32, q: f32, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sr * 0.45) / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.clamp(0.1, 20.0));
        let b0 = (1.0 + cos_w0) * 0.5;
        let b1 = -(1.0 + cos_w0);
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn set_band_pass(&mut self, freq_hz: f32, q: f32, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sr * 0.45) / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.clamp(0.1, 20.0));
        let b0 = alpha;
        let b1 = 0.0;
        let b2 = -alpha;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn set_peaking(&mut self, freq_hz: f32, q: f32, gain_db: f32, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        let a = 10.0_f32.powf(gain_db.clamp(-24.0, 24.0) / 40.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sr * 0.45) / sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.clamp(0.1, 20.0));
        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn set_low_shelf(&mut self, freq_hz: f32, q: f32, gain_db: f32, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        let a = 10.0_f32.powf(gain_db.clamp(-24.0, 24.0) / 40.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sr * 0.45) / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.clamp(0.1, 10.0));
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn set_high_shelf(&mut self, freq_hz: f32, q: f32, gain_db: f32, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        let a = 10.0_f32.powf(gain_db.clamp(-24.0, 24.0) / 40.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sr * 0.45) / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.clamp(0.1, 10.0));
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    #[inline(always)]
    pub fn process(&mut self, input: f32) -> f32 {
        let out = self.b0 * input + self.z1;
        self.z1 = flush_denormal(self.b1 * input - self.a1 * out + self.z2);
        self.z2 = flush_denormal(self.b2 * input - self.a2 * out);
        out
    }

    /// Evaluate exact complex transfer magnitude `|H(e^{j\omega})|` in dB at `freq_hz`.
    pub fn magnitude_db(&self, freq_hz: f32, sample_rate: f32) -> f32 {
        let w = 2.0 * PI * freq_hz.clamp(1.0, sample_rate * 0.499) / sample_rate.max(8_000.0);
        let cw = w.cos();
        let sw = w.sin();
        let c2w = (2.0 * w).cos();
        let s2w = (2.0 * w).sin();

        let num_re = self.b0 + self.b1 * cw + self.b2 * c2w;
        let num_im = -(self.b1 * sw + self.b2 * s2w);
        let den_re = 1.0 + self.a1 * cw + self.a2 * c2w;
        let den_im = -(self.a1 * sw + self.a2 * s2w);

        let num_mag2 = num_re * num_re + num_im * num_im;
        let den_mag2 = (den_re * den_re + den_im * den_im).max(1e-24);
        linear_to_db((num_mag2 / den_mag2).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    fn measure_sine_gain_db(mut process_fn: impl FnMut(f32) -> f32, freq: f32, sr: f32) -> f32 {
        let mut peak = 0.0_f32;
        for i in 0..8000 {
            let x = (TAU * freq * (i as f32) / sr).sin();
            let y = process_fn(x);
            if i >= 4000 {
                peak = peak.max(y.abs());
            }
        }
        linear_to_db(peak)
    }

    #[test]
    fn svf_lowpass_and_highpass_attenuation() {
        let sr = 48_000.0;
        let mut lp = ZdfSvf::new();
        lp.set_params(FilterMode::LowPass, 400.0, 0.0, sr);
        let pass_db = measure_sine_gain_db(|x| lp.process(x), 100.0, sr);
        lp.reset();
        let stop_db = measure_sine_gain_db(|x| lp.process(x), 10_000.0, sr);
        assert!(pass_db > -1.0, "100 Hz should pass: {pass_db}");
        assert!(stop_db < -35.0, "10 kHz should attenuate: {stop_db}");

        let mut hp = ZdfSvf::new();
        hp.set_params(FilterMode::HighPass, 2000.0, 0.0, sr);
        let hp_stop = measure_sine_gain_db(|x| hp.process(x), 100.0, sr);
        hp.reset();
        let hp_pass = measure_sine_gain_db(|x| hp.process(x), 8000.0, sr);
        assert!(hp_stop < -30.0, "100 Hz should attenuate: {hp_stop}");
        assert!(hp_pass > -1.0, "8 kHz should pass: {hp_pass}");
    }

    #[test]
    fn biquad_magnitude_matches_measured_response() {
        let sr = 48_000.0;
        let mut eq = Biquad::bypass();
        eq.set_peaking(1000.0, 1.4, 6.0, sr);

        for test_freq in [250.0, 1000.0, 4000.0] {
            let predicted = eq.magnitude_db(test_freq, sr);
            eq.reset();
            let measured = measure_sine_gain_db(|x| eq.process(x), test_freq, sr);
            assert!(
                (predicted - measured).abs() < 0.25,
                "freq={test_freq}: predicted={predicted}, measured={measured}"
            );
        }
    }
}
