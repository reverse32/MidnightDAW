//! Analog Tape Warmth, Tube Drive, and Lo-Fi Bitcrusher Saturator.

use crate::filter::Biquad;
use crate::math::{db_to_linear, flush_denormal, sanitize_sample, soft_clip_tanh};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SaturationMode {
    #[default]
    WarmTape,
    TubeDrive,
    BitCrush,
}

impl SaturationMode {
    pub const ALL: [Self; 3] = [Self::WarmTape, Self::TubeDrive, Self::BitCrush];

    pub const fn name(self) -> &'static str {
        match self {
            Self::WarmTape => "Warm Tape",
            Self::TubeDrive => "Tube Drive",
            Self::BitCrush => "Lo-Fi Crush",
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SaturatorParams {
    pub mode: SaturationMode,
    /// Drive amount `[1.0, 16.0]`.
    pub drive: f32,
    /// High-frequency warmth/rolloff `[0.1, 1.0]` (1.0 = bright).
    pub tone: f32,
    /// Bit depth for BitCrush `[4.0, 24.0]`.
    pub bit_depth: f32,
    /// Sample-hold downsampling factor for BitCrush `[1, 16]`.
    pub downsample: u8,
    pub output_gain_db: f32,
    pub mix: f32,
    /// 2x oversampling with anti-aliasing filter for WarmTape and TubeDrive.
    #[cfg_attr(feature = "serde", serde(default = "default_true"))]
    pub oversample_2x: bool,
}

impl Default for SaturatorParams {
    fn default() -> Self {
        Self {
            mode: SaturationMode::WarmTape,
            drive: 2.2,
            tone: 0.72,
            bit_depth: 10.0,
            downsample: 4,
            output_gain_db: 0.0,
            mix: 0.55,
            oversample_2x: true,
        }
    }
}

/// Zero-allocation analog saturator & lo-fi bitcrusher.
#[derive(Clone, Debug)]
pub struct Saturator {
    sample_rate: f32,
    params: SaturatorParams,
    tone_l: Biquad,
    tone_r: Biquad,
    aa_l: Biquad,
    aa_r: Biquad,
    prev_l: f32,
    prev_r: f32,
    hold_l: f32,
    hold_r: f32,
    hold_counter: u8,
}

impl Saturator {
    pub fn new(sample_rate: f32) -> Self {
        let mut s = Self {
            sample_rate: sample_rate.max(8_000.0),
            params: SaturatorParams::default(),
            tone_l: Biquad::bypass(),
            tone_r: Biquad::bypass(),
            aa_l: Biquad::bypass(),
            aa_r: Biquad::bypass(),
            prev_l: 0.0,
            prev_r: 0.0,
            hold_l: 0.0,
            hold_r: 0.0,
            hold_counter: 0,
        };
        s.update_filter();
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.update_filter();
    }

    pub fn params(&self) -> &SaturatorParams {
        &self.params
    }

    pub fn set_params(&mut self, params: SaturatorParams) {
        self.params = params;
        self.update_filter();
    }

    pub fn reset(&mut self) {
        self.tone_l.reset();
        self.tone_r.reset();
        self.aa_l.reset();
        self.aa_r.reset();
        self.prev_l = 0.0;
        self.prev_r = 0.0;
        self.hold_l = 0.0;
        self.hold_r = 0.0;
        self.hold_counter = 0;
    }

    fn update_filter(&mut self) {
        let sr = self.sample_rate;
        let cutoff = 1800.0 + self.params.tone.clamp(0.0, 1.0) * (sr * 0.40 - 1800.0);
        self.tone_l.set_low_pass(cutoff, 0.707, sr);
        self.tone_r.set_low_pass(cutoff, 0.707, sr);
        let aa_cutoff = (sr * 0.42).min(20_000.0);
        self.aa_l.set_low_pass(aa_cutoff, 0.707, sr * 2.0);
        self.aa_r.set_low_pass(aa_cutoff, 0.707, sr * 2.0);
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let drive = self.params.drive.clamp(1.0, 20.0);
        let out_gain = db_to_linear(self.params.output_gain_db.clamp(-24.0, 12.0));
        let mix = self.params.mix.clamp(0.0, 1.0);
        let downsample = self.params.downsample.clamp(1, 24);
        let levels = 2.0_f32.powf(self.params.bit_depth.clamp(3.0, 24.0) - 1.0);
        let os2x = self.params.oversample_2x;
        let tube_norm = 1.0 / (1.0 + drive * 0.25);

        for i in 0..len {
            let dry_l = left[i];
            let dry_r = right[i];

            let (wet_l, wet_r) = match self.params.mode {
                SaturationMode::WarmTape | SaturationMode::TubeDrive => {
                    let is_tape = self.params.mode == SaturationMode::WarmTape;
                    let shape = |x: f32| -> f32 {
                        if is_tape {
                            soft_clip_tanh(x * drive + 0.08) - 0.08 / (1.0 + 0.08)
                        } else {
                            soft_clip_tanh(x * drive) * (1.0 + tube_norm * 0.2)
                        }
                    };
                    if os2x {
                        let mid_l = 0.5 * (self.prev_l + dry_l);
                        let mid_r = 0.5 * (self.prev_r + dry_r);
                        self.prev_l = dry_l;
                        self.prev_r = dry_r;
                        let _ = self.aa_l.process(shape(mid_l));
                        let _ = self.aa_r.process(shape(mid_r));
                        let sl = self.aa_l.process(shape(dry_l));
                        let sr_s = self.aa_r.process(shape(dry_r));
                        (self.tone_l.process(sl), self.tone_r.process(sr_s))
                    } else {
                        self.prev_l = dry_l;
                        self.prev_r = dry_r;
                        (
                            self.tone_l.process(shape(dry_l)),
                            self.tone_r.process(shape(dry_r)),
                        )
                    }
                }
                SaturationMode::BitCrush => {
                    self.prev_l = dry_l;
                    self.prev_r = dry_r;
                    if self.hold_counter == 0 {
                        let ql = ((dry_l * drive).clamp(-1.0, 1.0) * levels).round() / levels;
                        let qr = ((dry_r * drive).clamp(-1.0, 1.0) * levels).round() / levels;
                        self.hold_l = ql;
                        self.hold_r = qr;
                    }
                    self.hold_counter = (self.hold_counter + 1) % downsample;
                    (
                        self.tone_l.process(self.hold_l),
                        self.tone_r.process(self.hold_r),
                    )
                }
            };

            left[i] = sanitize_sample(flush_denormal(dry_l * (1.0 - mix) + wet_l * out_gain * mix));
            right[i] =
                sanitize_sample(flush_denormal(dry_r * (1.0 - mix) + wet_r * out_gain * mix));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturator_all_modes_stay_bounded() {
        for os in [true, false] {
            for mode in SaturationMode::ALL {
                let mut sat = Saturator::new(48_000.0);
                sat.set_params(SaturatorParams {
                    mode,
                    drive: 8.0,
                    oversample_2x: os,
                    ..SaturatorParams::default()
                });
                let mut l = vec![0.8_f32; 512];
                let mut r = vec![-0.8_f32; 512];
                sat.process_block(&mut l, &mut r);
                assert!(l
                    .iter()
                    .chain(r.iter())
                    .all(|s| s.is_finite() && s.abs() <= 1.5));
            }
        }
    }
}
