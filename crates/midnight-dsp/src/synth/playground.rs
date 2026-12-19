//! Midnight Synth Lab polyphonic subtractive synthesizer.
//! Zero heap allocations on the audio thread; supports XY macro mappings, audio-rate LFO (up to 1000 Hz),
//! PWM square, detuned saw, white noise, multimode ZDF resonant filter (LP/BP/HP/Notch) with analog drive,
//! dual ADSRs, glide, onboard stereo chorus & ping-pong space delay, and 64-sample live oscilloscope telemetry.

use core::f32::consts::TAU;

use crate::envelope::{AdsrCoeffs, AdsrEnvelope, AdsrParams, AdsrStage};
use crate::filter::{FilterMode, ZdfSvf};
use crate::fx::{
    DelaySyncMode, PingPongDelay, PingPongDelayParams, StereoChorus, StereoChorusParams,
};
use crate::math::{flush_denormal, midi_to_hz, sanitize_sample, soft_clip_tanh, XorShift32};
use crate::osc::{Oscillator, Waveform};

pub const MAX_PLAYGROUND_VOICES: usize = 8;
pub const MAX_XY_MAPPINGS: usize = 8;
pub const PLAYGROUND_SCOPE_LEN: usize = 64;

/// LFO waveform shapes for Midnight Synth Lab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PlaygroundLfoShape {
    #[default]
    Sine,
    Sawtooth,
    Square,
    SampleAndHold,
}

impl PlaygroundLfoShape {
    pub const ALL: [Self; 4] = [
        Self::Sine,
        Self::Sawtooth,
        Self::Square,
        Self::SampleAndHold,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Sine => "Sine",
            Self::Sawtooth => "Sawtooth",
            Self::Square => "Square",
            Self::SampleAndHold => "Sample & Hold",
        }
    }
}

/// Perform XY pad axis for macro mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum XyAxis {
    #[default]
    X,
    Y,
}

/// Every continuous slider parameter in `PlaygroundSynthParams`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PlaygroundParamId {
    SquareAmp,
    SquareWidth,
    SquareLfoAmt,
    SquareEnvAmt,
    SawAmp,
    SawDetuneFine,
    SawDetuneCoarse,
    PitchOffset,
    PitchLfoAmt,
    PitchEnvAmt,
    Glide,
    NoiseAmp,
    FilterFreq,
    FilterLfoAmt,
    FilterEnvAmt,
    FilterResonance,
    FilterDrive,
    ChorusMix,
    DelayMix,
    DelayTimeMs,
    AmpLevel,
    AmpLfoAmt,
    AmpEnvAttack,
    AmpEnvDecay,
    AmpEnvSustain,
    AmpEnvRelease,
    LfoFreq,
    LfoEnvAmt,
    ModEnvAttack,
    ModEnvDecay,
    ModEnvSustain,
    ModEnvRelease,
}

impl PlaygroundParamId {
    pub const ALL: [Self; 32] = [
        Self::SquareAmp,
        Self::SquareWidth,
        Self::SquareLfoAmt,
        Self::SquareEnvAmt,
        Self::SawAmp,
        Self::SawDetuneFine,
        Self::SawDetuneCoarse,
        Self::PitchOffset,
        Self::PitchLfoAmt,
        Self::PitchEnvAmt,
        Self::Glide,
        Self::NoiseAmp,
        Self::FilterFreq,
        Self::FilterLfoAmt,
        Self::FilterEnvAmt,
        Self::FilterResonance,
        Self::FilterDrive,
        Self::ChorusMix,
        Self::DelayMix,
        Self::DelayTimeMs,
        Self::AmpLevel,
        Self::AmpLfoAmt,
        Self::AmpEnvAttack,
        Self::AmpEnvDecay,
        Self::AmpEnvSustain,
        Self::AmpEnvRelease,
        Self::LfoFreq,
        Self::LfoEnvAmt,
        Self::ModEnvAttack,
        Self::ModEnvDecay,
        Self::ModEnvSustain,
        Self::ModEnvRelease,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SquareAmp | Self::SawAmp | Self::NoiseAmp | Self::AmpLevel => "Amplitude",
            Self::SquareWidth => "Width",
            Self::SquareLfoAmt | Self::PitchLfoAmt | Self::FilterLfoAmt | Self::AmpLfoAmt => {
                "LFO Amount"
            }
            Self::SquareEnvAmt | Self::PitchEnvAmt | Self::FilterEnvAmt | Self::LfoEnvAmt => {
                "Envelope Amount"
            }
            Self::SawDetuneFine => "Detune Fine",
            Self::SawDetuneCoarse => "Detune Coarse",
            Self::PitchOffset => "Pitch Offset",
            Self::Glide => "Glide",
            Self::FilterFreq | Self::LfoFreq => "Frequency",
            Self::FilterResonance => "Resonance",
            Self::FilterDrive => "Drive",
            Self::ChorusMix => "Chorus",
            Self::DelayMix => "Delay Mix",
            Self::DelayTimeMs => "Delay Time",
            Self::AmpEnvAttack | Self::ModEnvAttack => "Attack",
            Self::AmpEnvDecay | Self::ModEnvDecay => "Decay",
            Self::AmpEnvSustain | Self::ModEnvSustain => "Sustain",
            Self::AmpEnvRelease | Self::ModEnvRelease => "Release",
        }
    }

    pub const fn is_bipolar(self) -> bool {
        matches!(
            self,
            Self::SquareWidth
                | Self::SquareLfoAmt
                | Self::SquareEnvAmt
                | Self::SawDetuneFine
                | Self::SawDetuneCoarse
                | Self::PitchOffset
                | Self::PitchLfoAmt
                | Self::PitchEnvAmt
                | Self::FilterLfoAmt
                | Self::FilterEnvAmt
                | Self::AmpLfoAmt
                | Self::LfoEnvAmt
        )
    }

    pub const fn default_norm(self) -> f32 {
        match self {
            Self::SquareAmp => 1.0,
            Self::SquareWidth
            | Self::SquareLfoAmt
            | Self::SquareEnvAmt
            | Self::SawDetuneFine
            | Self::SawDetuneCoarse
            | Self::PitchOffset
            | Self::PitchLfoAmt
            | Self::PitchEnvAmt
            | Self::FilterLfoAmt
            | Self::FilterEnvAmt
            | Self::AmpLfoAmt
            | Self::LfoEnvAmt => 0.5,
            Self::SawAmp | Self::Glide | Self::NoiseAmp | Self::ChorusMix | Self::DelayMix => 0.0,
            Self::FilterFreq => 0.725_367_2, // log(3000/20) / log(1000)
            Self::FilterResonance => 0.2,
            Self::FilterDrive => 0.18,
            Self::DelayTimeMs => 0.428_571_4, // (280 - 40) / 560
            Self::AmpLevel => 1.0,
            Self::AmpEnvAttack => 0.128_85, // (0.03 / 5.0)^(1/2.5)
            Self::AmpEnvDecay => 0.275_24,  // ((0.2 - 0.001) / 4.999)^(1/2.5)
            Self::AmpEnvSustain | Self::ModEnvSustain => 0.5,
            Self::AmpEnvRelease => 0.186_15, // ((0.3 - 0.001) / 19.999)^(1/2.5)
            Self::LfoFreq => 0.25,           // log10(1.0 / 0.1) / 4.0
            Self::ModEnvAttack => 0.208_78,  // (0.1 / 5.0)^(1/2.5)
            Self::ModEnvDecay => 0.397_63,   // ((0.5 - 0.001) / 4.999)^(1/2.5)
            Self::ModEnvRelease => 0.140_95, // ((0.15 - 0.001) / 19.999)^(1/2.5)
        }
    }
}

/// Macro binding from Perform XY Pad axis `X` or `Y` to a synth parameter range.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct XyMapping {
    pub param: PlaygroundParamId,
    pub axis: XyAxis,
    pub min_norm: f32,
    pub max_norm: f32,
}

/// Complete stack-allocated serializable patch for `PlaygroundSynth` (no heap allocations).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct PlaygroundSynthParams {
    // Square Oscillator
    pub square_amp: f32,
    pub square_width: f32,
    pub square_lfo_amt: f32,
    pub square_env_amt: f32,

    // Saw Oscillator
    pub saw_amp: f32,
    pub saw_detune_fine_cents: f32,
    pub saw_detune_coarse_st: f32,

    // Pitch
    pub pitch_offset_st: f32,
    pub pitch_lfo_amt_st: f32,
    pub pitch_env_amt_st: f32,
    pub glide_s: f32,

    // Noise
    pub noise_amp: f32,

    // Multimode ZDF Filter & Drive
    pub filter_mode: FilterMode,
    pub filter_freq_hz: f32,
    pub filter_lfo_amt: f32,
    pub filter_env_amt: f32,
    pub filter_resonance: f32,
    pub filter_drive: f32,

    // Onboard Space FX
    pub chorus_mix: f32,
    pub delay_mix: f32,
    pub delay_time_ms: f32,

    // Amplitude
    pub amp_level: f32,
    pub amp_lfo_amt: f32,

    // Amplitude Envelope
    pub amp_env: AdsrParams,

    // LFO
    pub lfo_shape: PlaygroundLfoShape,
    pub lfo_freq_hz: f32,
    pub lfo_env_amt: f32,

    // Modulation Envelope
    pub mod_env: AdsrParams,

    // Perform XY Pad state & macro bindings
    pub xy_x: f32,
    pub xy_y: f32,
    pub xy_mappings: [Option<XyMapping>; MAX_XY_MAPPINGS],
}

impl Default for PlaygroundSynthParams {
    fn default() -> Self {
        Self {
            square_amp: 1.0,
            square_width: 0.0,
            square_lfo_amt: 0.0,
            square_env_amt: 0.0,

            saw_amp: 0.0,
            saw_detune_fine_cents: 0.0,
            saw_detune_coarse_st: 0.0,

            pitch_offset_st: 0.0,
            pitch_lfo_amt_st: 0.0,
            pitch_env_amt_st: 0.0,
            glide_s: 0.0,

            noise_amp: 0.0,

            filter_mode: FilterMode::LowPass,
            filter_freq_hz: 3000.0,
            filter_lfo_amt: 0.0,
            filter_env_amt: 0.0,
            filter_resonance: 0.20,
            filter_drive: 0.18,

            chorus_mix: 0.0,
            delay_mix: 0.0,
            delay_time_ms: 280.0,

            amp_level: 1.0,
            amp_lfo_amt: 0.0,

            amp_env: AdsrParams::new(0.030, 0.200, 0.50, 0.300),

            lfo_shape: PlaygroundLfoShape::Sine,
            lfo_freq_hz: 1.0,
            lfo_env_amt: 0.0,

            mod_env: AdsrParams::new(0.100, 0.500, 0.50, 0.150),

            xy_x: 0.5,
            xy_y: 0.5,
            xy_mappings: [None; MAX_XY_MAPPINGS],
        }
    }
}

#[inline]
fn norm_to_time(norm: f32, min_s: f32, max_s: f32) -> f32 {
    let n = norm.clamp(0.0, 1.0);
    min_s + (max_s - min_s) * n.powf(2.5)
}

#[inline]
fn time_to_norm(val_s: f32, min_s: f32, max_s: f32) -> f32 {
    let span = (max_s - min_s).max(1e-6);
    ((val_s - min_s) / span).clamp(0.0, 1.0).powf(1.0 / 2.5)
}

#[inline]
pub fn format_seconds_ms(secs: f32) -> String {
    if secs < 1.0 {
        format!("{:.2} ms", (secs * 1000.0).max(0.0))
    } else {
        format!("{secs:.2} s")
    }
}

#[inline]
pub fn format_freq_hz(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{:.2} kHz", hz * 0.001)
    } else {
        format!("{hz:.2} Hz")
    }
}

impl PlaygroundSynthParams {
    /// Read any parameter normalized in `[0.0, 1.0]`.
    pub fn get_norm(&self, id: PlaygroundParamId) -> f32 {
        match id {
            PlaygroundParamId::SquareAmp => self.square_amp.clamp(0.0, 1.0),
            PlaygroundParamId::SquareWidth => (self.square_width * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::SquareLfoAmt => (self.square_lfo_amt * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::SquareEnvAmt => (self.square_env_amt * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::SawAmp => self.saw_amp.clamp(0.0, 1.0),
            PlaygroundParamId::SawDetuneFine => {
                (self.saw_detune_fine_cents / 200.0 + 0.5).clamp(0.0, 1.0)
            }
            PlaygroundParamId::SawDetuneCoarse => {
                (self.saw_detune_coarse_st / 96.0 + 0.5).clamp(0.0, 1.0)
            }
            PlaygroundParamId::PitchOffset => (self.pitch_offset_st / 96.0 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::PitchLfoAmt => (self.pitch_lfo_amt_st / 96.0 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::PitchEnvAmt => (self.pitch_env_amt_st / 96.0 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::Glide => time_to_norm(self.glide_s, 0.0, 5.0),
            PlaygroundParamId::NoiseAmp => self.noise_amp.clamp(0.0, 1.0),
            PlaygroundParamId::FilterFreq => {
                ((self.filter_freq_hz.clamp(20.0, 20_000.0) / 20.0).ln() / 1000.0_f32.ln())
                    .clamp(0.0, 1.0)
            }
            PlaygroundParamId::FilterLfoAmt => (self.filter_lfo_amt * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::FilterEnvAmt => (self.filter_env_amt * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::FilterResonance => self.filter_resonance.clamp(0.0, 1.0),
            PlaygroundParamId::FilterDrive => self.filter_drive.clamp(0.0, 1.0),
            PlaygroundParamId::ChorusMix => self.chorus_mix.clamp(0.0, 1.0),
            PlaygroundParamId::DelayMix => self.delay_mix.clamp(0.0, 1.0),
            PlaygroundParamId::DelayTimeMs => {
                ((self.delay_time_ms.clamp(40.0, 600.0) - 40.0) / 560.0).clamp(0.0, 1.0)
            }
            PlaygroundParamId::AmpLevel => self.amp_level.clamp(0.0, 1.0),
            PlaygroundParamId::AmpLfoAmt => (self.amp_lfo_amt * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::AmpEnvAttack => time_to_norm(self.amp_env.attack_s, 0.0, 5.0),
            PlaygroundParamId::AmpEnvDecay => time_to_norm(self.amp_env.decay_s, 0.001, 5.0),
            PlaygroundParamId::AmpEnvSustain => self.amp_env.sustain.clamp(0.0, 1.0),
            PlaygroundParamId::AmpEnvRelease => time_to_norm(self.amp_env.release_s, 0.001, 20.0),
            PlaygroundParamId::LfoFreq => ((self.lfo_freq_hz.clamp(0.10, 1000.0) / 0.10).ln()
                / 10_000.0_f32.ln())
            .clamp(0.0, 1.0),
            PlaygroundParamId::LfoEnvAmt => (self.lfo_env_amt * 0.5 + 0.5).clamp(0.0, 1.0),
            PlaygroundParamId::ModEnvAttack => time_to_norm(self.mod_env.attack_s, 0.0, 5.0),
            PlaygroundParamId::ModEnvDecay => time_to_norm(self.mod_env.decay_s, 0.001, 5.0),
            PlaygroundParamId::ModEnvSustain => self.mod_env.sustain.clamp(0.0, 1.0),
            PlaygroundParamId::ModEnvRelease => time_to_norm(self.mod_env.release_s, 0.001, 20.0),
        }
    }

    /// Set any parameter from normalized `[0.0, 1.0]`.
    pub fn set_norm(&mut self, id: PlaygroundParamId, norm: f32) {
        let n = norm.clamp(0.0, 1.0);
        match id {
            PlaygroundParamId::SquareAmp => self.square_amp = n,
            PlaygroundParamId::SquareWidth => self.square_width = n * 2.0 - 1.0,
            PlaygroundParamId::SquareLfoAmt => self.square_lfo_amt = n * 2.0 - 1.0,
            PlaygroundParamId::SquareEnvAmt => self.square_env_amt = n * 2.0 - 1.0,
            PlaygroundParamId::SawAmp => self.saw_amp = n,
            PlaygroundParamId::SawDetuneFine => {
                self.saw_detune_fine_cents = (n * 2.0 - 1.0) * 100.0
            }
            PlaygroundParamId::SawDetuneCoarse => {
                self.saw_detune_coarse_st = (n * 2.0 - 1.0) * 48.0
            }
            PlaygroundParamId::PitchOffset => self.pitch_offset_st = (n * 2.0 - 1.0) * 48.0,
            PlaygroundParamId::PitchLfoAmt => self.pitch_lfo_amt_st = (n * 2.0 - 1.0) * 48.0,
            PlaygroundParamId::PitchEnvAmt => self.pitch_env_amt_st = (n * 2.0 - 1.0) * 48.0,
            PlaygroundParamId::Glide => self.glide_s = norm_to_time(n, 0.0, 5.0),
            PlaygroundParamId::NoiseAmp => self.noise_amp = n,
            PlaygroundParamId::FilterFreq => {
                self.filter_freq_hz = (20.0 * 1000.0_f32.powf(n)).clamp(20.0, 20_000.0);
            }
            PlaygroundParamId::FilterLfoAmt => self.filter_lfo_amt = n * 2.0 - 1.0,
            PlaygroundParamId::FilterEnvAmt => self.filter_env_amt = n * 2.0 - 1.0,
            PlaygroundParamId::FilterResonance => self.filter_resonance = n,
            PlaygroundParamId::FilterDrive => self.filter_drive = n,
            PlaygroundParamId::ChorusMix => self.chorus_mix = n,
            PlaygroundParamId::DelayMix => self.delay_mix = n,
            PlaygroundParamId::DelayTimeMs => self.delay_time_ms = 40.0 + n * 560.0,
            PlaygroundParamId::AmpLevel => self.amp_level = n,
            PlaygroundParamId::AmpLfoAmt => self.amp_lfo_amt = n * 2.0 - 1.0,
            PlaygroundParamId::AmpEnvAttack => self.amp_env.attack_s = norm_to_time(n, 0.0, 5.0),
            PlaygroundParamId::AmpEnvDecay => self.amp_env.decay_s = norm_to_time(n, 0.001, 5.0),
            PlaygroundParamId::AmpEnvSustain => self.amp_env.sustain = n,
            PlaygroundParamId::AmpEnvRelease => {
                self.amp_env.release_s = norm_to_time(n, 0.001, 20.0);
            }
            PlaygroundParamId::LfoFreq => {
                self.lfo_freq_hz = (0.10 * 10_000.0_f32.powf(n)).clamp(0.10, 1000.0);
            }
            PlaygroundParamId::LfoEnvAmt => self.lfo_env_amt = n * 2.0 - 1.0,
            PlaygroundParamId::ModEnvAttack => self.mod_env.attack_s = norm_to_time(n, 0.0, 5.0),
            PlaygroundParamId::ModEnvDecay => self.mod_env.decay_s = norm_to_time(n, 0.001, 5.0),
            PlaygroundParamId::ModEnvSustain => self.mod_env.sustain = n,
            PlaygroundParamId::ModEnvRelease => {
                self.mod_env.release_s = norm_to_time(n, 0.001, 20.0);
            }
        }
    }

    /// Format a parameter's current value for Midnight Synth Lab readouts.
    pub fn format_value(&self, id: PlaygroundParamId) -> String {
        match id {
            PlaygroundParamId::SquareAmp
            | PlaygroundParamId::SawAmp
            | PlaygroundParamId::NoiseAmp
            | PlaygroundParamId::FilterResonance
            | PlaygroundParamId::AmpLevel
            | PlaygroundParamId::AmpEnvSustain
            | PlaygroundParamId::ModEnvSustain => {
                format!("{:.1}%", self.get_norm(id) * 100.0)
            }
            PlaygroundParamId::FilterDrive
            | PlaygroundParamId::ChorusMix
            | PlaygroundParamId::DelayMix => {
                format!("{:.0}%", self.get_norm(id) * 100.0)
            }
            PlaygroundParamId::DelayTimeMs => format!("{:.0} ms", self.delay_time_ms),
            PlaygroundParamId::SquareWidth => format!("{:.1}%", self.square_width * 100.0),
            PlaygroundParamId::SquareLfoAmt => format!("{:.1}%", self.square_lfo_amt * 100.0),
            PlaygroundParamId::SquareEnvAmt => format!("{:.1}%", self.square_env_amt * 100.0),
            PlaygroundParamId::SawDetuneFine => format!("{:.2} ct", self.saw_detune_fine_cents),
            PlaygroundParamId::SawDetuneCoarse => format!("{:.2} st", self.saw_detune_coarse_st),
            PlaygroundParamId::PitchOffset => format!("{:.2} st", self.pitch_offset_st),
            PlaygroundParamId::PitchLfoAmt => format!("{:.2} st", self.pitch_lfo_amt_st),
            PlaygroundParamId::PitchEnvAmt => format!("{:.2} st", self.pitch_env_amt_st),
            PlaygroundParamId::Glide => format_seconds_ms(self.glide_s),
            PlaygroundParamId::FilterFreq => format_freq_hz(self.filter_freq_hz),
            PlaygroundParamId::FilterLfoAmt => format!("{:.1}%", self.filter_lfo_amt * 100.0),
            PlaygroundParamId::FilterEnvAmt => format!("{:.1}%", self.filter_env_amt * 100.0),
            PlaygroundParamId::AmpLfoAmt => format!("{:.1}%", self.amp_lfo_amt * 100.0),
            PlaygroundParamId::AmpEnvAttack => format_seconds_ms(self.amp_env.attack_s),
            PlaygroundParamId::AmpEnvDecay => format_seconds_ms(self.amp_env.decay_s),
            PlaygroundParamId::AmpEnvRelease => format_seconds_ms(self.amp_env.release_s),
            PlaygroundParamId::LfoFreq => format!("{:.2} Hz", self.lfo_freq_hz),
            PlaygroundParamId::LfoEnvAmt => format!("{:.1}%", self.lfo_env_amt * 100.0),
            PlaygroundParamId::ModEnvAttack => format_seconds_ms(self.mod_env.attack_s),
            PlaygroundParamId::ModEnvDecay => format_seconds_ms(self.mod_env.decay_s),
            PlaygroundParamId::ModEnvRelease => format_seconds_ms(self.mod_env.release_s),
        }
    }

    pub fn find_xy_mapping(&self, param: PlaygroundParamId) -> Option<(usize, XyMapping)> {
        self.xy_mappings
            .iter()
            .enumerate()
            .find_map(|(idx, slot)| slot.filter(|m| m.param == param).map(|m| (idx, m)))
    }

    pub fn has_any_xy_mapping(&self) -> bool {
        self.xy_mappings.iter().any(|m| m.is_some())
    }

    pub fn set_xy_mapping(&mut self, mapping: XyMapping) -> bool {
        if let Some((idx, _)) = self.find_xy_mapping(mapping.param) {
            self.xy_mappings[idx] = Some(mapping);
            return true;
        }
        if let Some(slot) = self.xy_mappings.iter_mut().find(|s| s.is_none()) {
            *slot = Some(mapping);
            return true;
        }
        false
    }

    pub fn remove_xy_mapping(&mut self, param: PlaygroundParamId) -> bool {
        let mut removed = false;
        for slot in &mut self.xy_mappings {
            if slot.is_some_and(|m| m.param == param) {
                *slot = None;
                removed = true;
            }
        }
        removed
    }

    pub fn clear_xy_mappings(&mut self) {
        self.xy_mappings = [None; MAX_XY_MAPPINGS];
    }

    /// Return effective parameters with all active Perform XY macro mappings applied.
    #[inline]
    pub fn resolved_with_xy(&self) -> Self {
        let mut out = *self;
        let x = self.xy_x.clamp(0.0, 1.0);
        let y = self.xy_y.clamp(0.0, 1.0);
        for m in self.xy_mappings.iter().flatten() {
            let axis_val = match m.axis {
                XyAxis::X => x,
                XyAxis::Y => y,
            };
            let min_n = m.min_norm.clamp(0.0, 1.0);
            let max_n = m.max_norm.clamp(0.0, 1.0);
            let mapped = (min_n + (max_n - min_n) * axis_val).clamp(0.0, 1.0);
            out.set_norm(m.param, mapped);
        }
        out
    }

    /// 16 original MidnightDAW Synth Lab presets.
    pub fn presets() -> Vec<(&'static str, Self)> {
        let mut cosmic_sweep = Self {
            square_amp: 0.55,
            square_width: 0.22,
            square_lfo_amt: 0.25,
            saw_amp: 0.70,
            saw_detune_fine_cents: 11.0,
            filter_mode: FilterMode::LowPass,
            filter_freq_hz: 680.0,
            filter_env_amt: 0.35,
            filter_resonance: 0.42,
            filter_drive: 0.32,
            chorus_mix: 0.28,
            delay_mix: 0.22,
            delay_time_ms: 310.0,
            amp_env: AdsrParams::new(0.04, 0.35, 0.78, 0.55),
            lfo_shape: PlaygroundLfoShape::Sine,
            lfo_freq_hz: 1.4,
            mod_env: AdsrParams::new(0.03, 0.45, 0.30, 0.30),
            ..Self::default()
        };
        cosmic_sweep.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::FilterFreq,
            axis: XyAxis::X,
            min_norm: 0.25,
            max_norm: 0.92,
        });
        cosmic_sweep.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::FilterDrive,
            axis: XyAxis::X,
            min_norm: 0.15,
            max_norm: 0.75,
        });
        cosmic_sweep.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::FilterResonance,
            axis: XyAxis::Y,
            min_norm: 0.18,
            max_norm: 0.72,
        });
        cosmic_sweep.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::DelayMix,
            axis: XyAxis::Y,
            min_norm: 0.05,
            max_norm: 0.48,
        });

        let mut dual_morph = Self {
            square_amp: 1.0,
            square_width: 0.0,
            saw_amp: 0.0,
            saw_detune_fine_cents: 9.0,
            saw_detune_coarse_st: 12.0,
            filter_mode: FilterMode::LowPass,
            filter_freq_hz: 980.0,
            filter_env_amt: 0.35,
            filter_resonance: 0.32,
            filter_drive: 0.25,
            chorus_mix: 0.20,
            delay_mix: 0.15,
            delay_time_ms: 260.0,
            amp_env: AdsrParams::new(0.012, 0.28, 0.68, 0.32),
            mod_env: AdsrParams::new(0.020, 0.45, 0.25, 0.20),
            ..Self::default()
        };
        dual_morph.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::SquareAmp,
            axis: XyAxis::X,
            min_norm: 1.0,
            max_norm: 0.0,
        });
        dual_morph.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::SawAmp,
            axis: XyAxis::X,
            min_norm: 0.0,
            max_norm: 1.0,
        });
        dual_morph.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::FilterFreq,
            axis: XyAxis::Y,
            min_norm: 0.28,
            max_norm: 0.90,
        });
        dual_morph.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::ChorusMix,
            axis: XyAxis::Y,
            min_norm: 0.05,
            max_norm: 0.55,
        });

        vec![
            ("Init Clean", Self::default()),
            (
                "Midnight Pluck",
                Self {
                    square_amp: 0.65,
                    square_width: 0.12,
                    square_env_amt: 0.35,
                    saw_amp: 0.55,
                    saw_detune_coarse_st: 12.0,
                    filter_freq_hz: 620.0,
                    filter_env_amt: 0.52,
                    filter_resonance: 0.34,
                    filter_drive: 0.22,
                    delay_mix: 0.28,
                    delay_time_ms: 320.0,
                    amp_env: AdsrParams::new(0.003, 0.28, 0.18, 0.45),
                    mod_env: AdsrParams::new(0.002, 0.24, 0.10, 0.35),
                    ..Self::default()
                },
            ),
            (
                "Velvet Analog Pad",
                Self {
                    square_amp: 0.45,
                    square_width: 0.05,
                    square_lfo_amt: 0.40,
                    saw_amp: 0.80,
                    saw_detune_fine_cents: 14.0,
                    filter_freq_hz: 1850.0,
                    filter_env_amt: 0.20,
                    filter_resonance: 0.22,
                    filter_drive: 0.20,
                    chorus_mix: 0.48,
                    delay_mix: 0.20,
                    delay_time_ms: 380.0,
                    amp_env: AdsrParams::new(0.42, 0.65, 0.85, 1.15),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 1.8,
                    pitch_lfo_amt_st: 0.18,
                    mod_env: AdsrParams::new(0.40, 0.90, 0.50, 0.80),
                    ..Self::default()
                },
            ),
            (
                "Acid Resonator",
                Self {
                    square_amp: 0.40,
                    square_width: -0.25,
                    saw_amp: 0.85,
                    saw_detune_fine_cents: 4.0,
                    pitch_offset_st: -12.0,
                    filter_freq_hz: 260.0,
                    filter_env_amt: 0.68,
                    filter_resonance: 0.72,
                    filter_drive: 0.58,
                    amp_env: AdsrParams::new(0.003, 0.26, 0.35, 0.14),
                    mod_env: AdsrParams::new(0.002, 0.22, 0.08, 0.12),
                    ..Self::default()
                },
            ),
            (
                "Submarine Bass",
                Self {
                    square_amp: 1.0,
                    square_width: 0.0,
                    saw_amp: 0.15,
                    pitch_offset_st: -24.0,
                    glide_s: 0.045,
                    filter_freq_hz: 190.0,
                    filter_env_amt: 0.18,
                    filter_resonance: 0.16,
                    filter_drive: 0.34,
                    amp_env: AdsrParams::new(0.005, 0.22, 0.88, 0.18),
                    mod_env: AdsrParams::new(0.004, 0.18, 0.15, 0.10),
                    ..Self::default()
                },
            ),
            (
                "Glass Shimmer",
                Self {
                    square_amp: 0.35,
                    square_width: 0.30,
                    saw_amp: 0.70,
                    saw_detune_coarse_st: 12.0,
                    saw_detune_fine_cents: 16.0,
                    filter_mode: FilterMode::BandPass,
                    filter_freq_hz: 2800.0,
                    filter_lfo_amt: 0.28,
                    filter_resonance: 0.42,
                    chorus_mix: 0.45,
                    delay_mix: 0.34,
                    delay_time_ms: 360.0,
                    amp_env: AdsrParams::new(0.06, 0.48, 0.62, 0.90),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 3.4,
                    ..Self::default()
                },
            ),
            (
                "Tape Brass",
                Self {
                    square_amp: 0.55,
                    square_width: -0.15,
                    saw_amp: 0.78,
                    saw_detune_fine_cents: 10.0,
                    filter_freq_hz: 1100.0,
                    filter_env_amt: 0.38,
                    filter_resonance: 0.26,
                    filter_drive: 0.42,
                    chorus_mix: 0.30,
                    amp_env: AdsrParams::new(0.055, 0.30, 0.82, 0.26),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 4.8,
                    pitch_lfo_amt_st: 0.22,
                    mod_env: AdsrParams::new(0.065, 0.35, 0.45, 0.20),
                    ..Self::default()
                },
            ),
            (
                "Cyber Arp",
                Self {
                    square_amp: 0.82,
                    square_width: -0.32,
                    square_lfo_amt: 0.35,
                    saw_amp: 0.35,
                    saw_detune_fine_cents: 7.0,
                    filter_freq_hz: 2400.0,
                    filter_env_amt: 0.44,
                    filter_resonance: 0.36,
                    filter_drive: 0.28,
                    delay_mix: 0.32,
                    delay_time_ms: 210.0,
                    amp_env: AdsrParams::new(0.002, 0.19, 0.30, 0.18),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 2.6,
                    mod_env: AdsrParams::new(0.002, 0.16, 0.12, 0.14),
                    ..Self::default()
                },
            ),
            (
                "Noir Strings",
                Self {
                    square_amp: 0.42,
                    square_width: 0.0,
                    square_lfo_amt: 0.45,
                    saw_amp: 0.78,
                    saw_detune_fine_cents: 13.0,
                    filter_freq_hz: 2100.0,
                    filter_env_amt: 0.24,
                    filter_resonance: 0.20,
                    chorus_mix: 0.52,
                    amp_env: AdsrParams::new(0.48, 0.60, 0.84, 0.95),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 3.9,
                    pitch_lfo_amt_st: 0.20,
                    mod_env: AdsrParams::new(0.42, 0.85, 0.55, 0.75),
                    ..Self::default()
                },
            ),
            (
                "Dusty Pulse Keys",
                Self {
                    square_amp: 0.72,
                    square_width: 0.28,
                    saw_amp: 0.30,
                    saw_detune_fine_cents: 8.0,
                    filter_freq_hz: 1550.0,
                    filter_env_amt: 0.32,
                    filter_resonance: 0.25,
                    filter_drive: 0.36,
                    chorus_mix: 0.24,
                    delay_mix: 0.22,
                    delay_time_ms: 295.0,
                    amp_env: AdsrParams::new(0.008, 0.42, 0.46, 0.34),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 5.0,
                    pitch_lfo_amt_st: 0.16,
                    mod_env: AdsrParams::new(0.006, 0.32, 0.18, 0.22),
                    ..Self::default()
                },
            ),
            ("Cosmic Sweep (XY)", cosmic_sweep),
            ("Dual Morph Lead (XY)", dual_morph),
            (
                "Percussive Zap",
                Self {
                    square_amp: 0.80,
                    square_width: 0.0,
                    saw_amp: 0.40,
                    pitch_offset_st: -12.0,
                    pitch_env_amt_st: 34.0,
                    filter_freq_hz: 450.0,
                    filter_env_amt: 0.58,
                    filter_resonance: 0.50,
                    filter_drive: 0.45,
                    amp_env: AdsrParams::new(0.001, 0.18, 0.0, 0.09),
                    mod_env: AdsrParams::new(0.001, 0.13, 0.0, 0.06),
                    ..Self::default()
                },
            ),
            (
                "Hollow Bandpass",
                Self {
                    square_amp: 0.70,
                    square_width: -0.18,
                    saw_amp: 0.55,
                    saw_detune_fine_cents: 10.0,
                    filter_mode: FilterMode::BandPass,
                    filter_freq_hz: 1250.0,
                    filter_lfo_amt: 0.42,
                    filter_resonance: 0.56,
                    filter_drive: 0.30,
                    chorus_mix: 0.38,
                    delay_mix: 0.26,
                    delay_time_ms: 340.0,
                    amp_env: AdsrParams::new(0.025, 0.35, 0.75, 0.42),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 0.85,
                    ..Self::default()
                },
            ),
            (
                "Crisp Hat Burst",
                Self {
                    square_amp: 0.22,
                    square_width: 0.42,
                    square_lfo_amt: 0.52,
                    saw_amp: 0.0,
                    noise_amp: 0.95,
                    filter_mode: FilterMode::HighPass,
                    filter_freq_hz: 6200.0,
                    filter_env_amt: 0.22,
                    filter_resonance: 0.38,
                    amp_env: AdsrParams::new(0.001, 0.08, 0.0, 0.055),
                    lfo_shape: PlaygroundLfoShape::Square,
                    lfo_freq_hz: 360.0,
                    mod_env: AdsrParams::new(0.001, 0.06, 0.0, 0.05),
                    ..Self::default()
                },
            ),
            (
                "Deep Horizon",
                Self {
                    square_amp: 0.65,
                    square_width: 0.15,
                    saw_amp: 0.65,
                    saw_detune_fine_cents: 15.0,
                    pitch_offset_st: -12.0,
                    glide_s: 0.06,
                    filter_freq_hz: 480.0,
                    filter_lfo_amt: 0.24,
                    filter_env_amt: 0.30,
                    filter_resonance: 0.38,
                    filter_drive: 0.28,
                    chorus_mix: 0.42,
                    delay_mix: 0.30,
                    delay_time_ms: 420.0,
                    amp_env: AdsrParams::new(0.22, 0.55, 0.82, 0.90),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 0.45,
                    mod_env: AdsrParams::new(0.18, 0.70, 0.40, 0.65),
                    ..Self::default()
                },
            ),
            (
                "Psychedelic Lo-Fi Keys",
                Self {
                    square_amp: 0.68,
                    square_width: 0.22,
                    saw_amp: 0.42,
                    saw_detune_fine_cents: 9.0,
                    filter_freq_hz: 1450.0,
                    filter_env_amt: 0.34,
                    filter_resonance: 0.28,
                    filter_drive: 0.38,
                    chorus_mix: 0.42,
                    delay_mix: 0.34,
                    delay_time_ms: 320.0,
                    amp_env: AdsrParams::new(0.006, 0.58, 0.36, 0.52),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 0.55,
                    pitch_lfo_amt_st: 0.14,
                    mod_env: AdsrParams::new(0.005, 0.38, 0.14, 0.28),
                    ..Self::default()
                },
            ),
            (
                "Dreamy Tape Piano",
                Self {
                    square_amp: 0.54,
                    square_width: 0.12,
                    saw_amp: 0.48,
                    saw_detune_fine_cents: 7.5,
                    filter_freq_hz: 1150.0,
                    filter_env_amt: 0.28,
                    filter_resonance: 0.18,
                    filter_drive: 0.32,
                    chorus_mix: 0.30,
                    delay_mix: 0.36,
                    delay_time_ms: 375.0,
                    amp_env: AdsrParams::new(0.012, 0.82, 0.24, 0.72),
                    lfo_shape: PlaygroundLfoShape::Sine,
                    lfo_freq_hz: 0.42,
                    pitch_lfo_amt_st: 0.11,
                    mod_env: AdsrParams::new(0.010, 0.46, 0.10, 0.34),
                    ..Self::default()
                },
            ),
        ]
    }
}

/// Real-time UI telemetry snapshot emitted from `PlaygroundSynth` (no allocations).
#[derive(Clone, Copy, Debug)]
pub struct PlaygroundTelemetry {
    pub amp_env_stage: u8,
    pub amp_env_level: f32,
    pub mod_env_stage: u8,
    pub mod_env_level: f32,
    pub lfo_value: f32,
    pub lfo_phase: f32,
    pub mod_width_norm: f32,
    pub mod_pitch_norm: f32,
    pub mod_filter_norm: f32,
    pub mod_amp_norm: f32,
    pub mod_lfo_freq_norm: f32,
    pub active_note: i16,
    pub active_voices: u8,
    pub seq_playing: bool,
    pub seq_progress: f32,
    pub peak_l: f32,
    pub peak_r: f32,
    pub preview_playing: bool,
    pub preview_progress: f32,
    pub scope: [f32; PLAYGROUND_SCOPE_LEN],
}

impl Default for PlaygroundTelemetry {
    fn default() -> Self {
        Self {
            amp_env_stage: 0,
            amp_env_level: 0.0,
            mod_env_stage: 0,
            mod_env_level: 0.0,
            lfo_value: 0.0,
            lfo_phase: 0.0,
            mod_width_norm: 0.5,
            mod_pitch_norm: 0.5,
            mod_filter_norm: 0.5,
            mod_amp_norm: 1.0,
            mod_lfo_freq_norm: 0.25,
            active_note: -1,
            active_voices: 0,
            seq_playing: false,
            seq_progress: 0.0,
            peak_l: 0.0,
            peak_r: 0.0,
            preview_playing: false,
            preview_progress: 0.0,
            scope: [0.0; PLAYGROUND_SCOPE_LEN],
        }
    }
}

#[derive(Clone, Debug)]
struct PlaygroundVoice {
    active: bool,
    note: u8,
    velocity: f32,
    age: u64,
    current_hz: f32,
    target_hz: f32,
    sq_osc: Oscillator,
    saw_osc: Oscillator,
    filter: ZdfSvf,
    amp_env: AdsrEnvelope,
    mod_env: AdsrEnvelope,
    lfo_phase: f32,
    lfo_sh_val: f32,
}

impl Default for PlaygroundVoice {
    fn default() -> Self {
        Self {
            active: false,
            note: 60,
            velocity: 0.0,
            age: 0,
            current_hz: 261.6256,
            target_hz: 261.6256,
            sq_osc: Oscillator::new(),
            saw_osc: Oscillator::new(),
            filter: ZdfSvf::new(),
            amp_env: AdsrEnvelope::new(),
            mod_env: AdsrEnvelope::new(),
            lfo_phase: 0.0,
            lfo_sh_val: 0.0,
        }
    }
}

#[inline]
fn eval_lfo_shape(shape: PlaygroundLfoShape, phase: f32, sh_val: f32) -> f32 {
    match shape {
        PlaygroundLfoShape::Sine => (phase * TAU).sin(),
        PlaygroundLfoShape::Sawtooth => 1.0 - 2.0 * phase,
        PlaygroundLfoShape::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        PlaygroundLfoShape::SampleAndHold => sh_val,
    }
}

#[inline]
fn stage_to_u8(stage: AdsrStage) -> u8 {
    match stage {
        AdsrStage::Idle => 0,
        AdsrStage::Attack => 1,
        AdsrStage::Decay => 2,
        AdsrStage::Sustain => 3,
        AdsrStage::Release | AdsrStage::ForceRelease => 4,
    }
}

/// 8-voice zero-allocation Midnight Synth Lab synthesizer with multimode ZDF filter,
/// analog drive, onboard stereo chorus & ping-pong space delay, and 64-sample live oscilloscope.
#[derive(Clone, Debug)]
pub struct PlaygroundSynth {
    sample_rate: f32,
    params: PlaygroundSynthParams,
    voices: [PlaygroundVoice; MAX_PLAYGROUND_VOICES],
    last_note_hz: f32,
    age_counter: u64,
    idle_lfo_phase: f32,
    idle_lfo_sh_val: f32,
    rng: XorShift32,
    chorus: StereoChorus,
    delay: PingPongDelay,
    last_chorus_mix: f32,
    last_delay_mix: f32,
    last_delay_time_ms: f32,
    fx_tail_blocks: u16,
    voice_buf_l: [f32; crate::MAX_BLOCK_SIZE],
    voice_buf_r: [f32; crate::MAX_BLOCK_SIZE],
    telemetry: PlaygroundTelemetry,
}

impl PlaygroundSynth {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut chorus = StereoChorus::new(sr);
        chorus.set_params(StereoChorusParams {
            rate_hz: 0.75,
            depth_ms: 4.5,
            feedback: 0.14,
            mix: 0.0,
        });
        let mut delay = PingPongDelay::new(sr);
        delay.set_params(PingPongDelayParams {
            sync: DelaySyncMode::FreeMs,
            delay_ms: 280.0,
            feedback: 0.38,
            ping_pong: true,
            tone_lp_hz: 4400.0,
            tone_hp_hz: 160.0,
            mix: 0.0,
        });
        Self {
            sample_rate: sr,
            params: PlaygroundSynthParams::default(),
            voices: core::array::from_fn(|_| PlaygroundVoice::default()),
            last_note_hz: 261.6256,
            age_counter: 0,
            idle_lfo_phase: 0.0,
            idle_lfo_sh_val: 0.0,
            rng: XorShift32::new(0x517C_C1B7),
            chorus,
            delay,
            last_chorus_mix: 0.0,
            last_delay_mix: 0.0,
            last_delay_time_ms: 280.0,
            fx_tail_blocks: 0,
            voice_buf_l: [0.0; crate::MAX_BLOCK_SIZE],
            voice_buf_r: [0.0; crate::MAX_BLOCK_SIZE],
            telemetry: PlaygroundTelemetry::default(),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.chorus.set_sample_rate(self.sample_rate);
        self.delay.set_sample_rate(self.sample_rate);
    }

    pub fn has_active_audio(&self) -> bool {
        self.active_voice_count() > 0 || self.fx_tail_blocks > 0
    }

    pub fn params(&self) -> &PlaygroundSynthParams {
        &self.params
    }

    pub fn set_params(&mut self, params: PlaygroundSynthParams) {
        self.params = params;
    }

    pub fn set_xy(&mut self, x: f32, y: f32) {
        self.params.xy_x = x.clamp(0.0, 1.0);
        self.params.xy_y = y.clamp(0.0, 1.0);
    }

    pub fn set_cutoff_hz(&mut self, cutoff_hz: f32) {
        self.params.filter_freq_hz = cutoff_hz.clamp(20.0, 20_000.0);
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn telemetry(&self) -> PlaygroundTelemetry {
        self.telemetry
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.05, 1.0);
        let target_hz = midi_to_hz(note as f32);
        self.age_counter = self.age_counter.wrapping_add(1);

        // Reuse same-note voice, or idle voice, or steal oldest releasing/active voice.
        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.note == note)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| {
                        let release_bonus = if matches!(
                            v.amp_env.stage(),
                            AdsrStage::Release | AdsrStage::ForceRelease
                        ) {
                            0_u64
                        } else {
                            1_u64 << 60
                        };
                        release_bonus + v.age
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        let start_hz = if self.params.glide_s > 0.0005 {
            self.last_note_hz
        } else {
            target_hz
        };
        self.last_note_hz = target_hz;

        let v = &mut self.voices[idx];
        let retrigger = v.active && v.note == note;
        v.active = true;
        v.note = note;
        v.velocity = vel;
        v.age = self.age_counter;
        v.target_hz = target_hz;
        v.current_hz = start_hz;
        if !retrigger {
            v.sq_osc.reset(false);
            v.saw_osc.reset(false);
            v.filter.reset();
            v.lfo_phase = 0.0;
            v.lfo_sh_val = self.rng.next_bipolar();
        }
        v.amp_env.note_on();
        v.mod_env.note_on();
    }

    pub fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.note == note {
                v.amp_env.note_off();
                v.mod_env.note_off();
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                v.amp_env.force_release();
                v.mod_env.force_release();
            }
        }
    }

    /// Lightweight idle LFO tick so UI modulation dots animate even when no voices are active.
    pub fn advance_idle_lfo(&mut self, frames: usize) {
        let eff = self.params.resolved_with_xy();
        let lfo_hz = eff.lfo_freq_hz.clamp(0.10, 1000.0);
        let inc = (lfo_hz * frames as f32) / self.sample_rate;
        let next_phase = self.idle_lfo_phase + inc;
        if next_phase >= 1.0 {
            self.idle_lfo_sh_val = self.rng.next_bipolar();
        }
        self.idle_lfo_phase = next_phase.fract();
        let lfo_val = eval_lfo_shape(eff.lfo_shape, self.idle_lfo_phase, self.idle_lfo_sh_val);

        self.telemetry =
            Self::build_telemetry(&eff, lfo_val, self.idle_lfo_phase, 0, 0.0, 0, 0.0, -1, 0);
        self.telemetry.scope = [0.0; PLAYGROUND_SCOPE_LEN];
    }

    #[allow(clippy::too_many_arguments)]
    fn build_telemetry(
        eff: &PlaygroundSynthParams,
        lfo_val: f32,
        lfo_phase: f32,
        amp_stage: u8,
        amp_level: f32,
        mod_stage: u8,
        mod_level: f32,
        active_note: i16,
        active_voices: u8,
    ) -> PlaygroundTelemetry {
        let mod_width =
            (eff.square_width + lfo_val * eff.square_lfo_amt + mod_level * eff.square_env_amt)
                .clamp(-1.0, 1.0);
        let mod_pitch_st = (eff.pitch_offset_st
            + lfo_val * eff.pitch_lfo_amt_st
            + mod_level * eff.pitch_env_amt_st)
            .clamp(-48.0, 48.0);
        let mod_filter_hz = (eff.filter_freq_hz
            * 2.0_f32.powf((lfo_val * eff.filter_lfo_amt + mod_level * eff.filter_env_amt) * 6.0))
        .clamp(20.0, 20_000.0);
        let mod_amp = (eff.amp_level * (1.0 + lfo_val * eff.amp_lfo_amt)).clamp(0.0, 1.0);
        let mod_lfo_hz =
            (eff.lfo_freq_hz * 2.0_f32.powf(mod_level * eff.lfo_env_amt * 5.0)).clamp(0.10, 1000.0);

        PlaygroundTelemetry {
            amp_env_stage: amp_stage,
            amp_env_level: amp_level,
            mod_env_stage: mod_stage,
            mod_env_level: mod_level,
            lfo_value: lfo_val,
            lfo_phase,
            mod_width_norm: (mod_width * 0.5 + 0.5).clamp(0.0, 1.0),
            mod_pitch_norm: (mod_pitch_st / 96.0 + 0.5).clamp(0.0, 1.0),
            mod_filter_norm: ((mod_filter_hz / 20.0).ln() / 1000.0_f32.ln()).clamp(0.0, 1.0),
            mod_amp_norm: mod_amp,
            mod_lfo_freq_norm: ((mod_lfo_hz / 0.10).ln() / 10_000.0_f32.ln()).clamp(0.0, 1.0),
            active_note,
            active_voices,
            seq_playing: false,
            seq_progress: 0.0,
            peak_l: 0.0,
            peak_r: 0.0,
            preview_playing: false,
            preview_progress: 0.0,
            scope: [0.0; PLAYGROUND_SCOPE_LEN],
        }
    }

    /// Render active voices and onboard Space FX into `left` / `right` with ZERO heap allocations.
    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len()).min(crate::MAX_BLOCK_SIZE);
        if frames == 0 || !self.has_active_audio() {
            return;
        }

        let active_count = self.active_voice_count();
        self.voice_buf_l[..frames].fill(0.0);
        self.voice_buf_r[..frames].fill(0.0);

        let sr = self.sample_rate;
        let max_cutoff = (sr * 0.45).min(20_000.0);
        let eff = self.params.resolved_with_xy();
        let amp_coeffs = AdsrCoeffs::from_params(&eff.amp_env, sr);
        let mod_coeffs = AdsrCoeffs::from_params(&eff.mod_env, sr);
        let glide_coeff = if eff.glide_s > 0.0005 {
            let samples = (eff.glide_s * sr * 0.25).max(1.0);
            1.0 - (-1.0 / samples).exp()
        } else {
            1.0
        };
        let res = (eff.filter_resonance * 0.94).clamp(0.0, 0.94);
        let drive = 0.05 + eff.filter_drive.clamp(0.0, 1.0) * 0.95;
        let saw_semi_ratio =
            2.0_f32.powf((eff.saw_detune_coarse_st + eff.saw_detune_fine_cents * 0.01) / 12.0);
        let audio_rate_lfo = eff.lfo_freq_hz > 25.0 || eff.lfo_env_amt.abs() > 0.01;
        let spread = if active_count > 1 { 0.18 } else { 0.0 };

        let mut newest_age = 0_u64;
        let mut tel_lfo_val = 0.0_f32;
        let mut tel_lfo_phase = self.idle_lfo_phase;
        let mut tel_amp_stage = 0_u8;
        let mut tel_amp_level = 0.0_f32;
        let mut tel_mod_stage = 0_u8;
        let mut tel_mod_level = 0.0_f32;
        let mut tel_note = -1_i16;

        for (v_idx, v) in self.voices.iter_mut().enumerate() {
            if !v.active {
                continue;
            }
            let pan_offset =
                ((v_idx as f32 / (MAX_PLAYGROUND_VOICES - 1) as f32) * 2.0 - 1.0) * spread;
            let gain_l = (1.0 - pan_offset * 0.5).clamp(0.5, 1.3);
            let gain_r = (1.0 + pan_offset * 0.5).clamp(0.5, 1.3);
            let mut last_lfo = 0.0_f32;

            for i in 0..frames {
                if !v.amp_env.is_active() {
                    v.active = false;
                    break;
                }

                if (v.target_hz - v.current_hz).abs() > 0.01 {
                    v.current_hz += (v.target_hz - v.current_hz) * glide_coeff;
                } else {
                    v.current_hz = v.target_hz;
                }

                let amp_env_val = v.amp_env.next_cached(&amp_coeffs);
                let mod_env_val = v.mod_env.next_cached(&mod_coeffs);

                let lfo_hz = (eff.lfo_freq_hz * 2.0_f32.powf(mod_env_val * eff.lfo_env_amt * 5.0))
                    .clamp(0.10, 1000.0);
                let mut np = v.lfo_phase + lfo_hz / sr;
                if np >= 1.0 {
                    np -= np.floor();
                    v.lfo_sh_val = self.rng.next_bipolar();
                }
                v.lfo_phase = np;
                let lfo_val = eval_lfo_shape(eff.lfo_shape, v.lfo_phase, v.lfo_sh_val);
                last_lfo = lfo_val;

                let pitch_st = eff.pitch_offset_st
                    + lfo_val * eff.pitch_lfo_amt_st
                    + mod_env_val * eff.pitch_env_amt_st;
                let base_hz = (v.current_hz * 2.0_f32.powf(pitch_st / 12.0)).clamp(8.0, sr * 0.44);

                let mut mix = 0.0_f32;
                if eff.square_amp > 0.0005 {
                    let mod_w = (eff.square_width
                        + lfo_val * eff.square_lfo_amt
                        + mod_env_val * eff.square_env_amt)
                        .clamp(-1.0, 1.0);
                    let pw = (0.5 + mod_w * 0.45).clamp(0.05, 0.95);
                    let (sq, _) =
                        v.sq_osc
                            .next_stereo(base_hz, sr, Waveform::Square, pw, 0.0, &mut self.rng);
                    mix += sq * eff.square_amp;
                }
                if eff.saw_amp > 0.0005 {
                    let saw_hz = (base_hz * saw_semi_ratio).clamp(8.0, sr * 0.44);
                    let (saw, _) =
                        v.saw_osc
                            .next_stereo(saw_hz, sr, Waveform::Saw, 0.5, 0.0, &mut self.rng);
                    mix += saw * eff.saw_amp;
                }
                if eff.noise_amp > 0.0005 {
                    mix += self.rng.next_bipolar() * eff.noise_amp;
                }

                mix *= 0.55;

                if audio_rate_lfo || (i & 3) == 0 {
                    let cutoff = (eff.filter_freq_hz
                        * 2.0_f32.powf(
                            (lfo_val * eff.filter_lfo_amt + mod_env_val * eff.filter_env_amt) * 6.0,
                        ))
                    .clamp(20.0, max_cutoff);
                    v.filter.set_params(eff.filter_mode, cutoff, res, sr);
                }

                let filtered = v.filter.process_with_drive(mix, drive);
                let amp_mod = (eff.amp_level * (1.0 + lfo_val * eff.amp_lfo_amt)).clamp(0.0, 1.5);
                let out = sanitize_sample(soft_clip_tanh(
                    filtered * amp_mod * amp_env_val * v.velocity,
                ));
                let out = flush_denormal(out);

                self.voice_buf_l[i] += out * gain_l;
                self.voice_buf_r[i] += out * gain_r;
            }

            if !v.amp_env.is_active() {
                v.active = false;
            }

            if v.active && v.age >= newest_age {
                newest_age = v.age;
                tel_lfo_val = last_lfo;
                tel_lfo_phase = v.lfo_phase;
                tel_amp_stage = stage_to_u8(v.amp_env.stage());
                tel_amp_level = v.amp_env.level();
                tel_mod_stage = stage_to_u8(v.mod_env.stage());
                tel_mod_level = v.mod_env.level();
                tel_note = v.note as i16;
            }
        }

        let chorus_mix = eff.chorus_mix.clamp(0.0, 1.0);
        if (chorus_mix - self.last_chorus_mix).abs() > 1.0e-4 {
            self.chorus.set_params(StereoChorusParams {
                rate_hz: 0.75,
                depth_ms: 4.5,
                feedback: 0.14,
                mix: chorus_mix,
            });
            self.last_chorus_mix = chorus_mix;
        }
        if chorus_mix > 0.002 || self.fx_tail_blocks > 0 {
            self.chorus.process_block(
                &mut self.voice_buf_l[..frames],
                &mut self.voice_buf_r[..frames],
            );
        }

        let delay_mix = eff.delay_mix.clamp(0.0, 1.0);
        let delay_ms = eff.delay_time_ms.clamp(40.0, 600.0);
        if (delay_mix - self.last_delay_mix).abs() > 1.0e-4
            || (delay_ms - self.last_delay_time_ms).abs() > 0.1
        {
            self.delay.set_params(PingPongDelayParams {
                sync: DelaySyncMode::FreeMs,
                delay_ms,
                feedback: 0.38,
                ping_pong: true,
                tone_lp_hz: 4400.0,
                tone_hp_hz: 160.0,
                mix: delay_mix,
            });
            self.last_delay_mix = delay_mix;
            self.last_delay_time_ms = delay_ms;
        }
        if delay_mix > 0.002 || self.fx_tail_blocks > 0 {
            self.delay.process_block(
                &mut self.voice_buf_l[..frames],
                &mut self.voice_buf_r[..frames],
            );
        }

        let mut peak = 0.0_f32;
        for i in 0..frames {
            let l_s = sanitize_sample(self.voice_buf_l[i]);
            let r_s = sanitize_sample(self.voice_buf_r[i]);
            peak = peak.max(l_s.abs()).max(r_s.abs());
            left[i] += l_s;
            right[i] += r_s;
        }

        let rem_voices = self.active_voice_count().min(255) as u8;
        if rem_voices > 0 || peak >= 1.0e-5 {
            self.fx_tail_blocks = if delay_mix > 0.002 || chorus_mix > 0.002 {
                160
            } else {
                0
            };
        } else {
            self.fx_tail_blocks = self.fx_tail_blocks.saturating_sub(1);
        }

        if rem_voices == 0 {
            let lfo_hz = eff.lfo_freq_hz.clamp(0.10, 1000.0);
            let next_phase = self.idle_lfo_phase + (lfo_hz * frames as f32) / sr;
            if next_phase >= 1.0 {
                self.idle_lfo_sh_val = self.rng.next_bipolar();
            }
            tel_lfo_phase = next_phase.fract();
            tel_lfo_val = eval_lfo_shape(eff.lfo_shape, tel_lfo_phase, self.idle_lfo_sh_val);
        }
        self.idle_lfo_phase = tel_lfo_phase;

        let mut scope = [0.0_f32; PLAYGROUND_SCOPE_LEN];
        for (idx, slot) in scope.iter_mut().enumerate() {
            let src_i = (idx * frames) / PLAYGROUND_SCOPE_LEN;
            *slot = (0.5 * (self.voice_buf_l[src_i] + self.voice_buf_r[src_i])).clamp(-1.0, 1.0);
        }

        let mut tel = Self::build_telemetry(
            &eff,
            tel_lfo_val,
            tel_lfo_phase,
            tel_amp_stage,
            tel_amp_level,
            tel_mod_stage,
            tel_mod_level,
            tel_note,
            rem_voices,
        );
        tel.scope = scope;
        self.telemetry = tel;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_16_presets_render_finite_bounded_audible_audio() {
        let presets = PlaygroundSynthParams::presets();
        assert_eq!(presets.len(), 18);
        for (name, params) in presets {
            let mut synth = PlaygroundSynth::new(48_000.0);
            synth.set_params(params);
            synth.note_on(60, 0.9);
            let mut l = [0.0_f32; 512];
            let mut r = [0.0_f32; 512];
            let mut energy = 0.0_f32;
            let mut max_scope = 0.0_f32;
            for b in 0..8 {
                l.fill(0.0);
                r.fill(0.0);
                if b == 4 {
                    synth.note_off(60);
                }
                synth.render_add(&mut l, &mut r);
                for (&sl, &sr) in l.iter().zip(r.iter()) {
                    assert!(sl.is_finite() && sr.is_finite(), "non-finite in {name}");
                    assert!(sl.abs() <= 2.0 && sr.abs() <= 2.0, "overflow in {name}");
                    energy += sl * sl + sr * sr;
                }
                for &s in &synth.telemetry().scope {
                    max_scope = max_scope.max(s.abs());
                }
            }
            assert!(energy > 0.01, "preset '{name}' produced silence");
            assert!(max_scope > 0.001, "preset '{name}' scope stayed zero");
        }
    }

    #[test]
    fn audio_rate_1000hz_lfo_multimode_fx_and_xy_mapping_work() {
        let mut p = PlaygroundSynthParams::default();
        p.set_norm(PlaygroundParamId::LfoFreq, 1.0);
        assert!((p.lfo_freq_hz - 1000.0).abs() < 1e-2);
        p.filter_mode = FilterMode::BandPass;
        p.filter_drive = 0.65;
        p.chorus_mix = 0.35;
        p.delay_mix = 0.30;
        p.delay_time_ms = 120.0;
        p.filter_lfo_amt = 1.0;
        p.pitch_lfo_amt_st = 24.0;

        // Inverted X mapping: SquareAmp goes 1 -> 0 as X goes 0 -> 1
        p.set_xy_mapping(XyMapping {
            param: PlaygroundParamId::SquareAmp,
            axis: XyAxis::X,
            min_norm: 1.0,
            max_norm: 0.0,
        });
        p.xy_x = 0.75;
        let resolved = p.resolved_with_xy();
        assert!((resolved.square_amp - 0.25).abs() < 1e-4);

        let mut synth = PlaygroundSynth::new(48_000.0);
        synth.set_params(p);
        synth.note_on(48, 0.8);
        let mut l = [0.0_f32; 512];
        let mut r = [0.0_f32; 512];
        synth.render_add(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(r.iter().all(|x| x.is_finite()));
        assert!(synth.has_active_audio());

        synth.note_off(48);
        for _ in 0..400 {
            l.fill(0.0);
            r.fill(0.0);
            synth.render_add(&mut l, &mut r);
        }
        assert!(!synth.has_active_audio(), "FX tail did not auto-sleep");
    }
}
