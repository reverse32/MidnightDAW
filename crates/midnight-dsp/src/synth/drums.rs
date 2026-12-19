//! MidnightDAW 8-Voice Drum Synthesizer (808/909-inspired analog modeling + hi-hat choke group).

use core::f32::consts::TAU;
use std::sync::Arc;

use crate::filter::{FilterMode, ZdfSvf};
use crate::math::{
    db_to_linear, equal_power_pan, flush_denormal, sanitize_sample, soft_clip_tanh, SmoothedParam,
    XorShift32,
};
use crate::resampler::read_cubic_slice;

pub const NUM_DRUM_PADS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DrumPadId {
    Kick = 0,
    Snare = 1,
    Clap = 2,
    ClosedHat = 3,
    OpenHat = 4,
    Tom = 5,
    Rimshot = 6,
    Perc = 7,
}

impl DrumPadId {
    pub const ALL: [Self; NUM_DRUM_PADS] = [
        Self::Kick,
        Self::Snare,
        Self::Clap,
        Self::ClosedHat,
        Self::OpenHat,
        Self::Tom,
        Self::Rimshot,
        Self::Perc,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Kick => "Kick",
            Self::Snare => "Snare",
            Self::Clap => "Clap",
            Self::ClosedHat => "Closed Hat",
            Self::OpenHat => "Open Hat",
            Self::Tom => "Tom",
            Self::Rimshot => "Rimshot",
            Self::Perc => "Perc",
        }
    }

    pub const fn default_midi_note(self) -> u8 {
        match self {
            Self::Kick => 36,
            Self::Snare => 38,
            Self::Clap => 39,
            Self::ClosedHat => 42,
            Self::OpenHat => 46,
            Self::Tom => 43,
            Self::Rimshot => 37,
            Self::Perc => 56,
        }
    }

    /// Map standard GM MIDI drum notes (35..=47, 56) to their exact pad, and wrap any
    /// other MIDI pitch across all 8 pads so melodic clips or upper-octave keyboard notes
    /// remain audible when switching a track to `DrumKit`.
    pub fn from_midi_note(note: u8) -> Option<Self> {
        match note {
            35 | 36 => Some(Self::Kick),
            37 => Some(Self::Rimshot),
            38 | 40 => Some(Self::Snare),
            39 => Some(Self::Clap),
            41 | 43 | 45 | 47 => Some(Self::Tom),
            42 | 44 => Some(Self::ClosedHat),
            46 => Some(Self::OpenHat),
            56 => Some(Self::Perc),
            n => Some(Self::ALL[(n as usize) % NUM_DRUM_PADS]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DrumPadParams {
    pub gain: f32,
    pub pan: f32,
    pub tune_semitones: f32,
    /// Decay factor `[0.05, 1.0]`.
    pub decay: f32,
    /// Tone/brightness `[0.0, 1.0]`.
    pub tone: f32,
    /// Analog saturation `[0.0, 1.0]`.
    pub drive: f32,
    pub mute: bool,
}

impl Default for DrumPadParams {
    fn default() -> Self {
        Self {
            gain: 0.9,
            pan: 0.0,
            tune_semitones: 0.0,
            decay: 0.5,
            tone: 0.55,
            drive: 0.2,
            mute: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DrumKitParams {
    pub pads: [DrumPadParams; NUM_DRUM_PADS],
    pub master_gain_db: f32,
}

impl Default for DrumKitParams {
    fn default() -> Self {
        Self::punch_808()
    }
}

impl DrumKitParams {
    pub fn punch_808() -> Self {
        Self {
            pads: [
                // Kick
                DrumPadParams {
                    gain: 1.0,
                    pan: 0.0,
                    tune_semitones: 0.0,
                    decay: 0.55,
                    tone: 0.50,
                    drive: 0.35,
                    mute: false,
                },
                // Snare
                DrumPadParams {
                    gain: 0.88,
                    pan: 0.0,
                    tune_semitones: 0.0,
                    decay: 0.45,
                    tone: 0.65,
                    drive: 0.20,
                    mute: false,
                },
                // Clap
                DrumPadParams {
                    gain: 0.80,
                    pan: -0.08,
                    tune_semitones: 0.0,
                    decay: 0.50,
                    tone: 0.60,
                    drive: 0.15,
                    mute: false,
                },
                // Closed Hat
                DrumPadParams {
                    gain: 0.68,
                    pan: 0.18,
                    tune_semitones: 0.0,
                    decay: 0.25,
                    tone: 0.72,
                    drive: 0.05,
                    mute: false,
                },
                // Open Hat
                DrumPadParams {
                    gain: 0.65,
                    pan: 0.22,
                    tune_semitones: 0.0,
                    decay: 0.62,
                    tone: 0.75,
                    drive: 0.05,
                    mute: false,
                },
                // Tom
                DrumPadParams {
                    gain: 0.82,
                    pan: -0.25,
                    tune_semitones: 0.0,
                    decay: 0.52,
                    tone: 0.45,
                    drive: 0.20,
                    mute: false,
                },
                // Rimshot
                DrumPadParams {
                    gain: 0.75,
                    pan: -0.15,
                    tune_semitones: 0.0,
                    decay: 0.22,
                    tone: 0.65,
                    drive: 0.15,
                    mute: false,
                },
                // Perc
                DrumPadParams {
                    gain: 0.70,
                    pan: 0.30,
                    tune_semitones: 0.0,
                    decay: 0.38,
                    tone: 0.60,
                    drive: 0.15,
                    mute: false,
                },
            ],
            master_gain_db: -3.0,
        }
    }

    /// 3 distinct drum kit presets.
    pub fn presets() -> Vec<(&'static str, Self)> {
        let mut lofi = Self::punch_808();
        lofi.pads[0].tune_semitones = -2.0;
        lofi.pads[0].tone = 0.28;
        lofi.pads[0].drive = 0.55;
        lofi.pads[1].tune_semitones = -3.0;
        lofi.pads[1].tone = 0.35;
        lofi.pads[3].tone = 0.42;
        lofi.pads[4].tone = 0.45;

        let mut synthwave = Self::punch_808();
        synthwave.pads[0].decay = 0.40;
        synthwave.pads[0].drive = 0.50;
        synthwave.pads[1].decay = 0.72;
        synthwave.pads[1].tone = 0.80;
        synthwave.pads[2].decay = 0.70;
        synthwave.pads[5].tune_semitones = 3.0;

        vec![
            ("808 Punch", Self::punch_808()),
            ("Lo-Fi Dusty Kit", lofi),
            ("Synthwave Linndrum", synthwave),
        ]
    }
}

/// 6 classic TR-808 inharmonic metallic square oscillator ratios (Hz at base tune).
const HAT_RATIOS: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

#[derive(Clone, Debug)]
struct DrumVoice {
    active: bool,
    velocity: f32,
    sample_idx: u32,
    amp_env: f32,
    pitch_env: f32,
    phase: f32,
    phase2: f32,
    metal_phases: [f32; 6],
    sample_pos: f64,
    choking: bool,
    filter: ZdfSvf,
}

impl Default for DrumVoice {
    fn default() -> Self {
        Self {
            active: false,
            velocity: 0.0,
            sample_idx: 0,
            amp_env: 0.0,
            pitch_env: 0.0,
            phase: 0.0,
            phase2: 0.0,
            metal_phases: [0.0; 6],
            sample_pos: 0.0,
            choking: false,
            filter: ZdfSvf::new(),
        }
    }
}

/// Zero-allocation 8-voice analog-modeled drum synthesizer with optional per-pad custom WAV samples.
#[derive(Clone, Debug)]
pub struct DrumKit {
    sample_rate: f32,
    params: DrumKitParams,
    voices: [DrumVoice; NUM_DRUM_PADS],
    pad_samples: [Option<Arc<Vec<f32>>>; NUM_DRUM_PADS],
    rng: XorShift32,
    gain_smooth: SmoothedParam,
}

impl DrumKit {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let params = DrumKitParams::default();
        let gain_lin = db_to_linear(params.master_gain_db);
        Self {
            sample_rate: sr,
            params,
            voices: core::array::from_fn(|_| DrumVoice::default()),
            pad_samples: core::array::from_fn(|_| None),
            rng: XorShift32::new(0xD808_9090),
            gain_smooth: SmoothedParam::new(gain_lin, 5.0, sr),
        }
    }

    /// Assign or clear a custom mono sample buffer for `pad` (called from command boundary, zero RT allocs).
    pub fn set_pad_sample(&mut self, pad: DrumPadId, samples: Option<Arc<Vec<f32>>>) {
        self.pad_samples[pad.index()] = samples;
    }

    pub fn has_pad_sample(&self, pad: DrumPadId) -> bool {
        self.pad_samples[pad.index()].is_some()
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.gain_smooth.set_time(5.0, self.sample_rate);
    }

    pub fn params(&self) -> &DrumKitParams {
        &self.params
    }

    pub fn set_params(&mut self, params: DrumKitParams) {
        self.gain_smooth
            .set_target(db_to_linear(params.master_gain_db));
        self.params = params;
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            *v = DrumVoice::default();
        }
        self.gain_smooth
            .reset(db_to_linear(self.params.master_gain_db));
    }

    pub fn is_pad_active(&self, pad: DrumPadId) -> bool {
        self.voices[pad.index()].active
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn trigger_pad(&mut self, pad: DrumPadId, velocity: f32) {
        let idx = pad.index();
        if self.params.pads[idx].mute {
            return;
        }
        // Hi-hat choke group: ClosedHat chokes OpenHat cleanly.
        if pad == DrumPadId::ClosedHat {
            let open = &mut self.voices[DrumPadId::OpenHat.index()];
            if open.active {
                open.choking = true;
            }
        }
        let v = &mut self.voices[idx];
        v.active = true;
        v.velocity = velocity.clamp(0.05, 1.0);
        v.sample_idx = 0;
        v.amp_env = 1.0;
        v.pitch_env = 1.0;
        v.phase = 0.0;
        v.phase2 = 0.0;
        v.metal_phases = [0.0; 6];
        v.sample_pos = 0.0;
        v.choking = false;
        v.filter.reset();
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if let Some(pad) = DrumPadId::from_midi_note(note) {
            self.trigger_pad(pad, velocity);
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                v.choking = true;
            }
        }
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        if len == 0 {
            return;
        }
        let sr = self.sample_rate;
        let choke_coeff = (-1.0 / (0.0025 * sr)).exp();

        // Precompute per-pad constants and filter coefficients outside the sample loop.
        let mut pad_tune = [1.0_f32; NUM_DRUM_PADS];
        let mut pad_tone = [0.5_f32; NUM_DRUM_PADS];
        let mut pad_amp_c = [0.999_f32; NUM_DRUM_PADS];
        let mut pad_pitch_c = [0.999_f32; NUM_DRUM_PADS];
        let mut pad_body_c = [0.999_f32; NUM_DRUM_PADS];
        let mut pad_pan_l = [0.707_f32; NUM_DRUM_PADS];
        let mut pad_pan_r = [0.707_f32; NUM_DRUM_PADS];

        for (pad_idx, pad_id) in DrumPadId::ALL.iter().enumerate() {
            let p = &self.params.pads[pad_idx];
            let v = &mut self.voices[pad_idx];
            if !v.active || p.mute {
                continue;
            }
            let decay_norm = p.decay.clamp(0.05, 1.0);
            let tone = p.tone.clamp(0.0, 1.0);
            pad_tune[pad_idx] = 2.0_f32.powf(p.tune_semitones.clamp(-24.0, 24.0) / 12.0);
            pad_tone[pad_idx] = tone;
            let (pl, pr) = equal_power_pan(p.pan);
            pad_pan_l[pad_idx] = pl;
            pad_pan_r[pad_idx] = pr;

            match pad_id {
                DrumPadId::Kick => {
                    let decay_s = 0.08 + decay_norm * 0.65;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.28)).exp();
                    pad_pitch_c[pad_idx] = (-1.0 / (0.028 * sr)).exp();
                }
                DrumPadId::Snare => {
                    let decay_s = 0.07 + decay_norm * 0.35;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.26)).exp();
                    pad_body_c[pad_idx] = (-1.0 / (0.065 * sr)).exp();
                    pad_pitch_c[pad_idx] = (-1.0 / (0.015 * sr)).exp();
                    v.filter
                        .set_params(FilterMode::HighPass, 1200.0 + tone * 2600.0, 0.25, sr);
                }
                DrumPadId::Clap => {
                    let decay_s = 0.12 + decay_norm * 0.38;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.25)).exp();
                    v.filter
                        .set_params(FilterMode::BandPass, 900.0 + tone * 1400.0, 0.42, sr);
                }
                DrumPadId::ClosedHat => {
                    let decay_s = 0.025 + decay_norm * 0.11;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.24)).exp();
                    v.filter
                        .set_params(FilterMode::HighPass, 4500.0 + tone * 4500.0, 0.35, sr);
                }
                DrumPadId::OpenHat => {
                    let decay_s = 0.18 + decay_norm * 0.75;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.24)).exp();
                    v.filter
                        .set_params(FilterMode::HighPass, 4500.0 + tone * 4500.0, 0.35, sr);
                }
                DrumPadId::Tom => {
                    let decay_s = 0.10 + decay_norm * 0.45;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.26)).exp();
                    pad_pitch_c[pad_idx] = (-1.0 / (0.045 * sr)).exp();
                }
                DrumPadId::Rimshot => {
                    let decay_s = 0.02 + decay_norm * 0.08;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.25)).exp();
                    v.filter
                        .set_params(FilterMode::BandPass, 900.0 + tone * 900.0, 0.5, sr);
                }
                DrumPadId::Perc => {
                    let decay_s = 0.05 + decay_norm * 0.28;
                    pad_amp_c[pad_idx] = (-1.0 / (decay_s * sr * 0.25)).exp();
                    v.filter
                        .set_params(FilterMode::BandPass, 750.0 + tone * 1100.0, 0.45, sr);
                }
            }
        }

        for i in 0..len {
            let master_gain = self.gain_smooth.next_sample();
            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;

            for (pad_idx, pad_id) in DrumPadId::ALL.iter().enumerate() {
                let p = &self.params.pads[pad_idx];
                let v = &mut self.voices[pad_idx];
                if !v.active || p.mute {
                    continue;
                }

                let tune_mult = pad_tune[pad_idx];
                let tone = pad_tone[pad_idx];
                let amp_c = pad_amp_c[pad_idx];
                let pitch_c = pad_pitch_c[pad_idx];

                if v.choking {
                    v.amp_env *= choke_coeff;
                    if v.amp_env < 1.0e-4 {
                        v.active = false;
                        continue;
                    }
                }

                let sample = if let Some(custom_buf) = &self.pad_samples[pad_idx] {
                    let s = read_cubic_slice(custom_buf, v.sample_pos);
                    v.sample_pos += tune_mult as f64;
                    if v.sample_pos >= custom_buf.len() as f64 {
                        v.active = false;
                    }
                    let env_decay = pad_amp_c[pad_idx];
                    let out = s * v.amp_env;
                    v.amp_env = flush_denormal(v.amp_env * env_decay);
                    if v.amp_env < 1.0e-4 {
                        v.active = false;
                    }
                    out
                } else {
                    match pad_id {
                        DrumPadId::Kick => {
                            let freq = (46.0 + 135.0 * v.pitch_env) * tune_mult;
                            let body = (v.phase * TAU).sin();
                            v.phase = (v.phase + freq / sr).fract();

                            let t_s = v.sample_idx as f32 / sr;
                            let click = if t_s < 0.004 {
                                (1.0 - t_s / 0.004)
                                    * tone
                                    * 0.55
                                    * (1.0 + self.rng.next_bipolar() * 0.3)
                            } else {
                                0.0
                            };

                            let sig = (body + click) * v.amp_env;
                            v.amp_env = flush_denormal(v.amp_env * amp_c);
                            v.pitch_env = flush_denormal(v.pitch_env * pitch_c);
                            if v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                        DrumPadId::Snare => {
                            let body_freq = (175.0 + 110.0 * v.pitch_env) * tune_mult;
                            let body = (v.phase * TAU).sin()
                                * v.pitch_env.max(0.15)
                                * pad_body_c[pad_idx].powf(v.sample_idx as f32 * 0.05);
                            v.phase = (v.phase + body_freq / sr).fract();

                            let snappy = v.filter.process(self.rng.next_bipolar());
                            let sig = (body * (1.0 - tone * 0.45) + snappy * (0.45 + tone * 0.65))
                                * v.amp_env;

                            v.amp_env = flush_denormal(v.amp_env * amp_c);
                            v.pitch_env = flush_denormal(v.pitch_env * pitch_c);
                            if v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                        DrumPadId::Clap => {
                            let t_ms = (v.sample_idx as f32 / sr) * 1000.0;
                            let burst_env = if t_ms < 10.0 {
                                1.0 - (t_ms / 10.0)
                            } else if t_ms < 20.0 {
                                1.0 - ((t_ms - 10.0) / 10.0)
                            } else if t_ms < 30.0 {
                                1.0 - ((t_ms - 20.0) / 10.0)
                            } else {
                                v.amp_env
                            };
                            if t_ms >= 30.0 {
                                v.amp_env = flush_denormal(v.amp_env * amp_c);
                            }
                            let sig = v.filter.process(self.rng.next_bipolar()) * burst_env * 1.35;
                            if t_ms >= 30.0 && v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                        DrumPadId::ClosedHat | DrumPadId::OpenHat => {
                            let mut metal = 0.0_f32;
                            for (m, &base_f) in HAT_RATIOS.iter().enumerate() {
                                let f = base_f * tune_mult * 2.0;
                                let ph = v.metal_phases[m];
                                metal += if ph < 0.5 { 1.0 } else { -1.0 };
                                v.metal_phases[m] = (ph + f / sr).fract();
                            }
                            metal = (metal / 6.0) * 0.65 + self.rng.next_bipolar() * 0.35;
                            let sig = v.filter.process(metal) * v.amp_env;
                            v.amp_env = flush_denormal(v.amp_env * amp_c);
                            if v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                        DrumPadId::Tom => {
                            let freq = (88.0 + 95.0 * v.pitch_env) * tune_mult;
                            let sig = (v.phase * TAU).sin() * v.amp_env;
                            v.phase = (v.phase + freq / sr).fract();
                            v.amp_env = flush_denormal(v.amp_env * amp_c);
                            v.pitch_env = flush_denormal(v.pitch_env * pitch_c);
                            if v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                        DrumPadId::Rimshot => {
                            let f1 = 440.0 * tune_mult;
                            let f2 = 1650.0 * tune_mult;
                            let raw = (v.phase * TAU).sin() * 0.6 + (v.phase2 * TAU).sin() * 0.4;
                            v.phase = (v.phase + f1 / sr).fract();
                            v.phase2 = (v.phase2 + f2 / sr).fract();
                            let sig = v.filter.process(raw) * v.amp_env * 1.4;
                            v.amp_env = flush_denormal(v.amp_env * amp_c);
                            if v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                        DrumPadId::Perc => {
                            let f1 = 540.0 * tune_mult;
                            let f2 = 805.0 * tune_mult;
                            let sq1 = if v.phase < 0.5 { 1.0 } else { -1.0 };
                            let sq2 = if v.phase2 < 0.5 { 1.0 } else { -1.0 };
                            v.phase = (v.phase + f1 / sr).fract();
                            v.phase2 = (v.phase2 + f2 / sr).fract();
                            let sig = v.filter.process((sq1 + sq2) * 0.5) * v.amp_env;
                            v.amp_env = flush_denormal(v.amp_env * amp_c);
                            if v.amp_env < 1.0e-4 {
                                v.active = false;
                            }
                            sig
                        }
                    }
                };

                v.sample_idx = v.sample_idx.saturating_add(1);
                let driven = if p.drive > 0.01 {
                    soft_clip_tanh(sample * (1.0 + p.drive * 3.0))
                } else {
                    sample
                };
                let g = driven * v.velocity * p.gain;
                sum_l += g * pad_pan_l[pad_idx];
                sum_r += g * pad_pan_r[pad_idx];
            }

            let out_l = soft_clip_tanh(flush_denormal(sum_l * master_gain));
            let out_r = soft_clip_tanh(flush_denormal(sum_r * master_gain));
            left[i] = sanitize_sample(left[i] + out_l);
            right[i] = sanitize_sample(right[i] + out_r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_8_pads_produce_finite_audio_and_choke_works() {
        let mut kit = DrumKit::new(48_000.0);
        for pad in DrumPadId::ALL {
            kit.reset();
            kit.trigger_pad(pad, 0.9);
            let mut l = vec![0.0_f32; 2400];
            let mut r = vec![0.0_f32; 2400];
            kit.render_add(&mut l, &mut r);
            let energy: f32 = l.iter().zip(r.iter()).map(|(a, b)| a * a + b * b).sum();
            assert!(
                l.iter().chain(r.iter()).all(|s| s.is_finite()),
                "NaN on pad {:?}",
                pad
            );
            assert!(energy > 0.005, "pad {:?} silent: {energy}", pad);
        }

        // Test OpenHat choked by ClosedHat within ~10ms
        kit.reset();
        kit.trigger_pad(DrumPadId::OpenHat, 1.0);
        assert!(kit.is_pad_active(DrumPadId::OpenHat));
        kit.trigger_pad(DrumPadId::ClosedHat, 1.0);
        let mut l = vec![0.0_f32; 1200]; // 25ms
        let mut r = vec![0.0_f32; 1200];
        kit.render_add(&mut l, &mut r);
        assert!(!kit.is_pad_active(DrumPadId::OpenHat));

        // Test custom sample pad playback
        let sample = Arc::new(vec![0.8_f32; 2000]);
        kit.set_pad_sample(DrumPadId::Kick, Some(sample));
        assert!(kit.has_pad_sample(DrumPadId::Kick));
        kit.trigger_pad(DrumPadId::Kick, 1.0);
        l.fill(0.0);
        r.fill(0.0);
        kit.render_add(&mut l, &mut r);
        assert!(l.iter().any(|&s| s.abs() > 0.1));
    }
}
