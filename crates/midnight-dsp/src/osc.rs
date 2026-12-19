//! Anti-aliased PolyBLEP oscillators, 5-voice stereo SuperSaw, and deterministic noise.

use core::f32::consts::TAU;

use crate::math::XorShift32;

/// Supported oscillator waveforms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Waveform {
    Sine,
    Triangle,
    #[default]
    Saw,
    Square,
    SuperSaw,
    Noise,
}

impl Waveform {
    pub const ALL: [Self; 6] = [
        Self::Sine,
        Self::Triangle,
        Self::Saw,
        Self::Square,
        Self::SuperSaw,
        Self::Noise,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Sine => "Sine",
            Self::Triangle => "Triangle",
            Self::Saw => "Saw",
            Self::Square => "Square",
            Self::SuperSaw => "SuperSaw",
            Self::Noise => "Noise",
        }
    }
}

/// Polynomial Band-Limited Step (PolyBLEP) residual to suppress aliasing
/// around waveform discontinuities at `t == 0` and `t == 1`.
#[inline(always)]
pub fn poly_blep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 || dt >= 0.5 {
        return 0.0;
    }
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Fixed-size unison offsets and pre-multiplied equal-power stereo gains for the 5-voice SuperSaw.
const SUPERSAW_DETUNE: [f32; 5] = [-1.0, -0.45, 0.0, 0.45, 1.0];
const SUPERSAW_GAIN_L: [f32; 5] = [
    0.357_504_7,
    0.377_171_6,
    0.367_695_5,
    0.184_774_5,
    0.042_313_5,
];
const SUPERSAW_GAIN_R: [f32; 5] = [
    0.042_313_5,
    0.184_774_5,
    0.367_695_5,
    0.377_171_6,
    0.357_504_7,
];

/// Zero-allocation oscillator supporting PolyBLEP waveforms and 5-voice stereo SuperSaw.
#[derive(Clone, Debug)]
pub struct Oscillator {
    phases: [f32; 5],
    last_unison: f32,
    unison_ratios: [f32; 5],
}

impl Default for Oscillator {
    fn default() -> Self {
        Self::new()
    }
}

impl Oscillator {
    pub const fn new() -> Self {
        Self {
            phases: [0.0; 5],
            last_unison: -1.0,
            unison_ratios: [1.0; 5],
        }
    }

    /// Reset phases; `spread_seed` staggers unison voices so note-on lacks phase-cancellation thump.
    pub fn reset(&mut self, spread_phase: bool) {
        if spread_phase {
            self.phases = [0.13, 0.37, 0.0, 0.61, 0.83];
        } else {
            self.phases = [0.0; 5];
        }
    }

    /// Generate the next stereo `(left, right)` sample pair.
    ///
    /// - `freq_hz`: Fundamental frequency in Hz (clamped safely below Nyquist).
    /// - `pulse_width`: Duty cycle for `Square` in `[0.05, 0.95]`.
    /// - `unison_detune`: Max detune spread in `[0.0, 1.0]` (up to ±45 cents) for `SuperSaw`.
    #[inline]
    pub fn next_stereo(
        &mut self,
        freq_hz: f32,
        sample_rate: f32,
        waveform: Waveform,
        pulse_width: f32,
        unison_detune: f32,
        rng: &mut XorShift32,
    ) -> (f32, f32) {
        let sr = sample_rate.max(8_000.0);
        let safe_freq = freq_hz.clamp(1.0, sr * 0.45);
        let dt = safe_freq / sr;

        match waveform {
            Waveform::Sine => {
                let p = self.phases[0];
                let out = (p * TAU).sin();
                let mut np = p + dt;
                if np >= 1.0 {
                    np -= 1.0;
                }
                self.phases[0] = np;
                (out, out)
            }
            Waveform::Triangle => {
                let p = self.phases[0];
                let out = 1.0 - 4.0 * (p - 0.5).abs();
                let mut np = p + dt;
                if np >= 1.0 {
                    np -= 1.0;
                }
                self.phases[0] = np;
                (out, out)
            }
            Waveform::Saw => {
                let p = self.phases[0];
                let mut out = 2.0 * p - 1.0;
                out -= poly_blep(p, dt);
                let mut np = p + dt;
                if np >= 1.0 {
                    np -= 1.0;
                }
                self.phases[0] = np;
                (out, out)
            }
            Waveform::Square => {
                let p = self.phases[0];
                let pw = pulse_width.clamp(0.05, 0.95);
                let mut out = if p < pw { 1.0 } else { -1.0 };
                out += poly_blep(p, dt);
                let mut p_fall = p - pw;
                if p_fall < 0.0 {
                    p_fall += 1.0;
                }
                out -= poly_blep(p_fall, dt);
                // DC compensation for asymmetric pulse widths so filter doesn't shift.
                out -= 2.0 * pw - 1.0;
                let mut np = p + dt;
                if np >= 1.0 {
                    np -= 1.0;
                }
                self.phases[0] = np;
                (out, out)
            }
            Waveform::SuperSaw => {
                if (unison_detune - self.last_unison).abs() > 1.0e-4 {
                    self.last_unison = unison_detune;
                    let detune_cents = unison_detune.clamp(0.0, 1.0) * 45.0;
                    for i in 0..5 {
                        let cents = SUPERSAW_DETUNE[i] * detune_cents;
                        self.unison_ratios[i] = 2.0_f32.powf(cents / 1200.0);
                    }
                }
                let mut left = 0.0_f32;
                let mut right = 0.0_f32;
                for i in 0..5 {
                    let voice_dt = (dt * self.unison_ratios[i]).clamp(0.0, 0.45);
                    let p = self.phases[i];
                    let saw = (2.0 * p - 1.0) - poly_blep(p, voice_dt);
                    let mut np = p + voice_dt;
                    if np >= 1.0 {
                        np -= 1.0;
                    }
                    self.phases[i] = np;
                    left += saw * SUPERSAW_GAIN_L[i];
                    right += saw * SUPERSAW_GAIN_R[i];
                }
                (left, right)
            }
            Waveform::Noise => {
                let l = rng.next_bipolar();
                let r = rng.next_bipolar();
                (l, r)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_waveforms_bounded_and_finite() {
        let mut rng = XorShift32::new(12345);
        for wf in Waveform::ALL {
            let mut osc = Oscillator::new();
            osc.reset(true);
            let mut max_abs = 0.0_f32;
            let mut energy = 0.0_f32;
            for _ in 0..4800 {
                let (l, r) = osc.next_stereo(440.0, 48_000.0, wf, 0.35, 0.5, &mut rng);
                assert!(l.is_finite() && r.is_finite());
                max_abs = max_abs.max(l.abs()).max(r.abs());
                energy += l * l + r * r;
            }
            assert!(
                max_abs <= 1.6,
                "waveform {:?} exceeded bound: {max_abs}",
                wf
            );
            assert!(energy > 10.0, "waveform {:?} produced near silence", wf);
        }
    }
}
