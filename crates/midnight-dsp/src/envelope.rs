//! Analog-feeling exponential ADSR envelope with click-free retriggering and voice-steal release.

use crate::math::flush_denormal;

/// Serializable ADSR envelope parameters (times in seconds, sustain in `[0.0, 1.0]`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AdsrParams {
    pub attack_s: f32,
    pub decay_s: f32,
    pub sustain: f32,
    pub release_s: f32,
}

impl Default for AdsrParams {
    fn default() -> Self {
        Self {
            attack_s: 0.005,
            decay_s: 0.25,
            sustain: 0.7,
            release_s: 0.20,
        }
    }
}

impl AdsrParams {
    pub const fn new(attack_s: f32, decay_s: f32, sustain: f32, release_s: f32) -> Self {
        Self {
            attack_s,
            decay_s,
            sustain,
            release_s,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdsrStage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
    ForceRelease,
}

/// Precomputed per-block exponential ADSR coefficients (avoids per-sample `expf()` calls).
#[derive(Clone, Copy, Debug)]
pub struct AdsrCoeffs {
    pub attack_coeff: f32,
    pub decay_retain: f32,
    pub release_retain: f32,
    pub force_release_retain: f32,
    pub sustain: f32,
}

impl AdsrCoeffs {
    #[inline]
    pub fn from_params(params: &AdsrParams, sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let attack_tau = (params.attack_s.max(0.0005) * sr) / 1.61;
        let decay_tau = (params.decay_s.max(0.001) * sr) / 8.6;
        let release_tau = (params.release_s.max(0.001) * sr) / 6.9;
        let force_tau = (0.004 * sr) / 6.9;
        Self {
            attack_coeff: 1.0 - (-1.0 / attack_tau.max(1.0)).exp(),
            decay_retain: (-1.0 / decay_tau.max(1.0)).exp(),
            release_retain: (-1.0 / release_tau.max(1.0)).exp(),
            force_release_retain: (-1.0 / force_tau.max(1.0)).exp(),
            sustain: params.sustain.clamp(0.0, 1.0),
        }
    }
}

/// Per-voice ADSR envelope generator.
#[derive(Clone, Debug, Default)]
pub struct AdsrEnvelope {
    stage: AdsrStage,
    level: f32,
}

impl AdsrEnvelope {
    pub const fn new() -> Self {
        Self {
            stage: AdsrStage::Idle,
            level: 0.0,
        }
    }

    /// Trigger attack from current `level` (no click on retrigger).
    #[inline]
    pub fn note_on(&mut self) {
        self.stage = AdsrStage::Attack;
    }

    /// Enter normal release stage if active.
    #[inline]
    pub fn note_off(&mut self) {
        if self.stage != AdsrStage::Idle && self.stage != AdsrStage::ForceRelease {
            self.stage = AdsrStage::Release;
        }
    }

    /// Fast ~5 ms release for voice stealing / hi-hat choke groups.
    #[inline]
    pub fn force_release(&mut self) {
        if self.stage != AdsrStage::Idle {
            self.stage = AdsrStage::ForceRelease;
        }
    }

    pub fn reset(&mut self) {
        self.stage = AdsrStage::Idle;
        self.level = 0.0;
    }

    #[inline(always)]
    pub fn is_active(&self) -> bool {
        self.stage != AdsrStage::Idle
    }

    #[inline(always)]
    pub fn stage(&self) -> AdsrStage {
        self.stage
    }

    #[inline(always)]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Advance the envelope by one sample using precomputed block coefficients.
    #[inline]
    pub fn next_cached(&mut self, c: &AdsrCoeffs) -> f32 {
        match self.stage {
            AdsrStage::Idle => {
                self.level = 0.0;
            }
            AdsrStage::Attack => {
                self.level += (1.25 - self.level) * c.attack_coeff;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = AdsrStage::Decay;
                }
            }
            AdsrStage::Decay => {
                self.level = flush_denormal(c.sustain + (self.level - c.sustain) * c.decay_retain);
                if (self.level - c.sustain).abs() < 2.0e-4 {
                    self.level = c.sustain;
                    self.stage = AdsrStage::Sustain;
                }
            }
            AdsrStage::Sustain => {
                self.level = c.sustain;
            }
            AdsrStage::Release => {
                self.level = flush_denormal(self.level * c.release_retain);
                if self.level < 1.0e-4 {
                    self.level = 0.0;
                    self.stage = AdsrStage::Idle;
                }
            }
            AdsrStage::ForceRelease => {
                self.level = flush_denormal(self.level * c.force_release_retain);
                if self.level < 1.0e-4 {
                    self.level = 0.0;
                    self.stage = AdsrStage::Idle;
                }
            }
        }
        self.level
    }

    /// Advance the envelope by one sample and return its value in `[0.0, 1.0]`.
    #[inline]
    pub fn next(&mut self, params: &AdsrParams, sample_rate: f32) -> f32 {
        let c = AdsrCoeffs::from_params(params, sample_rate);
        self.next_cached(&c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adsr_lifecycle_reaches_peak_sustain_and_idle() {
        let params = AdsrParams::new(0.01, 0.05, 0.5, 0.05);
        let mut env = AdsrEnvelope::new();
        env.note_on();

        let mut peaked = false;
        for _ in 0..4800 {
            let v = env.next(&params, 48_000.0);
            assert!((0.0..=1.0).contains(&v));
            if v >= 0.999 {
                peaked = true;
            }
        }
        assert!(peaked);
        assert_eq!(env.stage(), AdsrStage::Sustain);
        assert!((env.level() - 0.5).abs() < 1e-3);

        env.note_off();
        for _ in 0..4800 {
            env.next(&params, 48_000.0);
        }
        assert!(!env.is_active());
        assert_eq!(env.level(), 0.0);
    }
}
