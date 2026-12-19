//! Core DSP math, denormal protection, parameter smoothing, PRNG, and TPDF dithering.

use core::f32::consts::PI;

/// Threshold below which floating-point values are flushed to zero to avoid
/// CPU denormal stalls in recursive IIR filters and reverb feedback loops.
const DENORMAL_THRESHOLD: f32 = 1.0e-24;

/// Minimum audible dB floor used across meters and converters.
pub const DB_FLOOR: f32 = -96.0;

/// Linear gain corresponding to [`DB_FLOOR`] (-96 dBFS).
const LINEAR_FLOOR: f32 = 1.584_893_2e-5;

/// Flush denormals and non-finite numbers (`NaN`, `Inf`) to `0.0`.
#[inline(always)]
pub fn flush_denormal(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < DENORMAL_THRESHOLD {
        0.0
    } else {
        x
    }
}

/// Sanitize an audio sample, replacing non-finite values with `0.0` and
/// clamping extreme excursions to `[-16.0, 16.0]` (+24 dBFS internal headroom).
#[inline(always)]
pub fn sanitize_sample(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-16.0, 16.0)
    } else {
        0.0
    }
}

/// Convert a fractional MIDI note number (`A4 = 69.0`) to frequency in Hz.
#[inline(always)]
pub fn midi_to_hz(note: f32) -> f32 {
    440.0 * 2.0_f32.powf((note - 69.0) / 12.0)
}

/// Convert decibels to linear amplitude (`<= -96.0 dB` yields `0.0`).
#[inline(always)]
pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() || db <= DB_FLOOR {
        0.0
    } else {
        10.0_f32.powf(db * 0.05)
    }
}

/// Convert linear amplitude to decibels (clamped at [`DB_FLOOR`]).
#[inline(always)]
pub fn linear_to_db(linear: f32) -> f32 {
    let abs = linear.abs();
    if !abs.is_finite() || abs <= LINEAR_FLOOR {
        DB_FLOOR
    } else {
        20.0 * abs.log10()
    }
}

/// Equal-power stereo pan law for `pan` in `[-1.0, 1.0]`.
/// Returns `(left_gain, right_gain)` such that `L^2 + R^2 == 1.0`.
#[inline(always)]
pub fn equal_power_pan(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    let angle = (p + 1.0) * 0.25 * PI;
    (angle.cos(), angle.sin())
}

/// Fast rational Padé approximation of `tanh(x)` clamped smoothly to `[-1.0, 1.0]`.
/// C1-continuous at `|x| = 3.0` and zero-branch for typical audio ranges.
#[inline(always)]
pub fn soft_clip_tanh(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    if x >= 3.0 {
        return 1.0;
    }
    if x <= -3.0 {
        return -1.0;
    }
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Fast deterministic 32-bit XorShift PRNG for noise oscillators and dithering.
#[derive(Clone, Copy, Debug)]
pub struct XorShift32 {
    state: u32,
}

impl Default for XorShift32 {
    fn default() -> Self {
        Self::new(0x9E37_79B9)
    }
}

impl XorShift32 {
    /// Create a new PRNG seeded with `seed` (zero seeds are remapped safely).
    pub const fn new(seed: u32) -> Self {
        Self {
            state: if seed == 0 { 0x6D2B_79F5 } else { seed },
        }
    }

    #[inline(always)]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    /// Uniform float in `[0.0, 1.0)`.
    #[inline(always)]
    pub fn next_unipolar(&mut self) -> f32 {
        // Use upper 24 bits for crisp mantissa precision.
        ((self.next_u32() >> 8) as f32) * (1.0 / 16_777_216.0)
    }

    /// Uniform float in `[-1.0, 1.0)`.
    #[inline(always)]
    pub fn next_bipolar(&mut self) -> f32 {
        self.next_unipolar() * 2.0 - 1.0
    }
}

/// One-pole exponential parameter smoother to eliminate zipper noise.
/// Uses `f64` state internally to prevent `f32` ULP quantization stalls on slow ramps.
#[derive(Clone, Copy, Debug)]
pub struct SmoothedParam {
    current: f64,
    target: f64,
    coeff: f64,
}

impl SmoothedParam {
    /// Create a smoother initialized at `initial` with `time_ms` settling time.
    pub fn new(initial: f32, time_ms: f32, sample_rate: f32) -> Self {
        let init = if initial.is_finite() {
            initial as f64
        } else {
            0.0
        };
        let mut s = Self {
            current: init,
            target: init,
            coeff: 1.0,
        };
        s.set_time(time_ms, sample_rate);
        s
    }

    /// Recompute smoothing coefficient when sample rate or smoothing time changes.
    pub fn set_time(&mut self, time_ms: f32, sample_rate: f32) {
        let samples = (time_ms.max(0.01) as f64 * 0.001) * sample_rate.max(1.0) as f64;
        self.coeff = (1.0 - (-1.0 / samples).exp()).clamp(1.0e-9, 1.0);
    }

    #[inline(always)]
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target as f64;
        }
    }

    /// Jump immediately without smoothing (e.g., on voice initialization or reset).
    #[inline(always)]
    pub fn reset(&mut self, value: f32) {
        let v = if value.is_finite() { value as f64 } else { 0.0 };
        self.current = v;
        self.target = v;
    }

    #[inline(always)]
    pub fn current(&self) -> f32 {
        self.current as f32
    }

    #[inline(always)]
    pub fn target(&self) -> f32 {
        self.target as f32
    }

    #[inline(always)]
    pub fn is_settling(&self) -> bool {
        (self.target - self.current).abs() > 1.0e-6
    }

    #[inline(always)]
    pub fn next_sample(&mut self) -> f32 {
        let diff = self.target - self.current;
        if diff.abs() < 1.0e-6 {
            self.current = self.target;
        } else {
            let next = self.current + diff * self.coeff;
            self.current = if next.abs() < 1.0e-24 { 0.0 } else { next };
        }
        self.current as f32
    }
}

/// Triangular Probability Density Function (TPDF) dither for 16-bit and 24-bit export.
#[derive(Clone, Copy, Debug)]
pub struct TpdfDither {
    rng: XorShift32,
}

impl Default for TpdfDither {
    fn default() -> Self {
        Self::new(0xA5A5_5A5A)
    }
}

impl TpdfDither {
    pub const fn new(seed: u32) -> Self {
        Self {
            rng: XorShift32::new(seed),
        }
    }

    /// Returns a triangular-distributed value in `[-1.0, 1.0)` with zero mean.
    #[inline(always)]
    pub fn next_tpdf(&mut self) -> f32 {
        self.rng.next_unipolar() - self.rng.next_unipolar()
    }

    /// Quantize a normalized `[-1.0, 1.0]` sample to signed 16-bit PCM with TPDF dither.
    #[inline]
    pub fn quantize_i16(&mut self, sample: f32) -> i16 {
        let clamped = sanitize_sample(sample).clamp(-1.0, 1.0);
        let scaled = clamped * 32767.0 + self.next_tpdf();
        scaled.round().clamp(-32768.0, 32767.0) as i16
    }

    /// Quantize a normalized `[-1.0, 1.0]` sample to signed 24-bit PCM (stored in `i32`).
    #[inline]
    pub fn quantize_i24(&mut self, sample: f32) -> i32 {
        let clamped = sanitize_sample(sample).clamp(-1.0, 1.0);
        let scaled = clamped * 8_388_607.0 + self.next_tpdf();
        scaled.round().clamp(-8_388_608.0, 8_388_607.0) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_note_frequencies_accurate() {
        assert!((midi_to_hz(69.0) - 440.0).abs() < 1e-4);
        assert!((midi_to_hz(57.0) - 220.0).abs() < 1e-4);
        assert!((midi_to_hz(60.0) - 261.6256).abs() < 1e-3);
    }

    #[test]
    fn db_linear_roundtrip_and_floor() {
        assert_eq!(db_to_linear(-96.0), 0.0);
        assert_eq!(db_to_linear(-120.0), 0.0);
        assert_eq!(linear_to_db(0.0), DB_FLOOR);
        for db in [-48.0_f32, -12.0, -6.0, 0.0, 6.0] {
            let back = linear_to_db(db_to_linear(db));
            assert!((back - db).abs() < 1e-4, "db={db}, back={back}");
        }
    }

    #[test]
    fn equal_power_pan_conserves_energy() {
        for i in -10..=10 {
            let pan = i as f32 / 10.0;
            let (l, r) = equal_power_pan(pan);
            let energy = l * l + r * r;
            assert!((energy - 1.0).abs() < 1e-5);
        }
        let (lc, rc) = equal_power_pan(0.0);
        assert!((lc - rc).abs() < 1e-5);
    }

    #[test]
    fn denormal_and_tanh_bounds() {
        assert_eq!(flush_denormal(1.0e-35), 0.0);
        assert_eq!(flush_denormal(f32::NAN), 0.0);
        assert_eq!(flush_denormal(f32::INFINITY), 0.0);
        assert_ne!(flush_denormal(1.0e-10), 0.0);

        for i in -50..=50 {
            let x = i as f32 * 0.1;
            let y = soft_clip_tanh(x);
            assert!((-1.0..=1.0).contains(&y));
            if x.abs() <= 1.0 {
                assert!((y - x.tanh()).abs() < 0.02);
            }
        }
    }

    #[test]
    fn smoothed_param_converges_without_overshoot() {
        let mut s = SmoothedParam::new(0.0, 10.0, 48_000.0);
        s.set_target(1.0);
        let mut prev = 0.0;
        for _ in 0..7200 {
            let v = s.next_sample();
            assert!(v >= prev && v <= 1.0);
            prev = v;
        }
        assert!((s.current() - 1.0).abs() < 1e-5);
    }
}
