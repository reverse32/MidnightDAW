//! MidnightDAW PolySynth — 16-voice zero-allocation subtractive & SuperSaw synthesizer.

use crate::envelope::{AdsrCoeffs, AdsrEnvelope, AdsrParams};
use crate::filter::{FilterMode, ZdfSvf};
use crate::math::{
    db_to_linear, equal_power_pan, flush_denormal, midi_to_hz, sanitize_sample, soft_clip_tanh,
    SmoothedParam, XorShift32,
};
use crate::osc::{Oscillator, Waveform};

pub const MAX_POLY_VOICES: usize = 16;

/// Complete serializable patch parameters for MidnightDAW PolySynth.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PolySynthParams {
    pub osc_a_wave: Waveform,
    pub osc_a_level: f32,
    pub osc_a_octave: i8,
    pub osc_a_semitone: i8,
    pub osc_a_detune_cents: f32,
    pub osc_a_pw: f32,
    pub osc_a_unison: f32,

    pub osc_b_wave: Waveform,
    pub osc_b_level: f32,
    pub osc_b_octave: i8,
    pub osc_b_semitone: i8,
    pub osc_b_detune_cents: f32,
    pub osc_b_pw: f32,

    pub sub_level: f32,
    pub noise_level: f32,

    pub filter_mode: FilterMode,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub filter_drive: f32,
    pub filter_env_amount: f32,
    pub key_track: f32,

    pub amp_env: AdsrParams,
    pub filter_env: AdsrParams,

    pub lfo_rate_hz: f32,
    pub lfo_wave: Waveform,
    pub lfo_to_pitch_cents: f32,
    pub lfo_to_filter: f32,
    pub lfo_to_amp: f32,

    pub glide_s: f32,
    pub stereo_width: f32,
    pub master_gain_db: f32,
}

impl Default for PolySynthParams {
    fn default() -> Self {
        Self {
            osc_a_wave: Waveform::Saw,
            osc_a_level: 0.75,
            osc_a_octave: 0,
            osc_a_semitone: 0,
            osc_a_detune_cents: 0.0,
            osc_a_pw: 0.5,
            osc_a_unison: 0.35,

            osc_b_wave: Waveform::Saw,
            osc_b_level: 0.45,
            osc_b_octave: 0,
            osc_b_semitone: 0,
            osc_b_detune_cents: 7.0,
            osc_b_pw: 0.5,

            sub_level: 0.2,
            noise_level: 0.0,

            filter_mode: FilterMode::LowPass,
            cutoff_hz: 4500.0,
            resonance: 0.22,
            filter_drive: 0.15,
            filter_env_amount: 0.35,
            key_track: 0.35,

            amp_env: AdsrParams::new(0.005, 0.25, 0.75, 0.22),
            filter_env: AdsrParams::new(0.008, 0.35, 0.25, 0.25),

            lfo_rate_hz: 3.5,
            lfo_wave: Waveform::Sine,
            lfo_to_pitch_cents: 0.0,
            lfo_to_filter: 0.0,
            lfo_to_amp: 0.0,

            glide_s: 0.0,
            stereo_width: 1.0,
            master_gain_db: -6.0,
        }
    }
}

impl PolySynthParams {
    /// 16 handcrafted, musical presets covering basses, pads, leads, plucks, and keys.
    pub fn presets() -> Vec<(&'static str, Self)> {
        vec![
            ("Init Saw", Self::default()),
            (
                "Neon Supersaw",
                Self {
                    osc_a_wave: Waveform::SuperSaw,
                    osc_a_level: 0.85,
                    osc_a_unison: 0.68,
                    osc_b_wave: Waveform::Saw,
                    osc_b_level: 0.45,
                    osc_b_octave: -1,
                    osc_b_detune_cents: -5.0,
                    sub_level: 0.35,
                    cutoff_hz: 6200.0,
                    resonance: 0.25,
                    filter_drive: 0.25,
                    filter_env_amount: 0.45,
                    amp_env: AdsrParams::new(0.006, 0.30, 0.85, 0.35),
                    filter_env: AdsrParams::new(0.01, 0.45, 0.4, 0.35),
                    stereo_width: 1.25,
                    master_gain_db: -7.0,
                    ..Self::default()
                },
            ),
            (
                "Warm Analog Pad",
                Self {
                    osc_a_wave: Waveform::SuperSaw,
                    osc_a_level: 0.65,
                    osc_a_unison: 0.50,
                    osc_b_wave: Waveform::Triangle,
                    osc_b_level: 0.55,
                    osc_b_detune_cents: 9.0,
                    sub_level: 0.25,
                    cutoff_hz: 1200.0,
                    resonance: 0.20,
                    filter_drive: 0.20,
                    filter_env_amount: 0.30,
                    key_track: 0.4,
                    amp_env: AdsrParams::new(0.45, 0.80, 0.85, 1.10),
                    filter_env: AdsrParams::new(0.60, 1.20, 0.50, 1.00),
                    lfo_rate_hz: 0.45,
                    lfo_to_pitch_cents: 8.0,
                    lfo_to_filter: 0.18,
                    stereo_width: 1.3,
                    master_gain_db: -8.0,
                    ..Self::default()
                },
            ),
            (
                "Acid 303 Bass",
                Self {
                    osc_a_wave: Waveform::Saw,
                    osc_a_level: 0.90,
                    osc_a_octave: -1,
                    osc_b_wave: Waveform::Square,
                    osc_b_level: 0.20,
                    osc_b_octave: -1,
                    osc_b_pw: 0.5,
                    sub_level: 0.0,
                    cutoff_hz: 280.0,
                    resonance: 0.78,
                    filter_drive: 0.65,
                    filter_env_amount: 0.82,
                    key_track: 0.25,
                    amp_env: AdsrParams::new(0.002, 0.28, 0.15, 0.08),
                    filter_env: AdsrParams::new(0.002, 0.22, 0.05, 0.08),
                    glide_s: 0.045,
                    stereo_width: 0.5,
                    master_gain_db: -6.0,
                    ..Self::default()
                },
            ),
            (
                "Deep 808 Sub",
                Self {
                    osc_a_wave: Waveform::Sine,
                    osc_a_level: 0.95,
                    osc_a_octave: -1,
                    osc_b_wave: Waveform::Triangle,
                    osc_b_level: 0.30,
                    osc_b_octave: -1,
                    sub_level: 0.45,
                    cutoff_hz: 650.0,
                    resonance: 0.10,
                    filter_drive: 0.30,
                    filter_env_amount: 0.18,
                    amp_env: AdsrParams::new(0.003, 0.65, 0.60, 0.35),
                    filter_env: AdsrParams::new(0.002, 0.12, 0.1, 0.2),
                    glide_s: 0.06,
                    stereo_width: 0.2,
                    master_gain_db: -5.0,
                    ..Self::default()
                },
            ),
            (
                "Pluck Synth Keys",
                Self {
                    osc_a_wave: Waveform::Saw,
                    osc_a_level: 0.70,
                    osc_b_wave: Waveform::Square,
                    osc_b_level: 0.50,
                    osc_b_pw: 0.30,
                    osc_b_detune_cents: 6.0,
                    sub_level: 0.20,
                    cutoff_hz: 420.0,
                    resonance: 0.30,
                    filter_drive: 0.15,
                    filter_env_amount: 0.75,
                    key_track: 0.5,
                    amp_env: AdsrParams::new(0.002, 0.38, 0.08, 0.28),
                    filter_env: AdsrParams::new(0.002, 0.24, 0.04, 0.22),
                    master_gain_db: -6.0,
                    ..Self::default()
                },
            ),
            (
                "Lo-Fi Dusty Keys",
                Self {
                    osc_a_wave: Waveform::Triangle,
                    osc_a_level: 0.75,
                    osc_b_wave: Waveform::Square,
                    osc_b_level: 0.28,
                    osc_b_pw: 0.22,
                    osc_b_detune_cents: -8.0,
                    noise_level: 0.04,
                    cutoff_hz: 1450.0,
                    resonance: 0.18,
                    filter_drive: 0.28,
                    filter_env_amount: 0.22,
                    amp_env: AdsrParams::new(0.012, 0.55, 0.45, 0.45),
                    filter_env: AdsrParams::new(0.01, 0.4, 0.2, 0.35),
                    lfo_rate_hz: 1.8,
                    lfo_to_pitch_cents: 14.0,
                    stereo_width: 0.85,
                    master_gain_db: -5.5,
                    ..Self::default()
                },
            ),
            (
                "Glass Bell Pad",
                Self {
                    osc_a_wave: Waveform::Sine,
                    osc_a_level: 0.70,
                    osc_a_octave: 1,
                    osc_b_wave: Waveform::Triangle,
                    osc_b_level: 0.45,
                    osc_b_semitone: 7,
                    osc_b_detune_cents: 4.0,
                    sub_level: 0.20,
                    cutoff_hz: 3800.0,
                    resonance: 0.32,
                    filter_env_amount: 0.40,
                    amp_env: AdsrParams::new(0.08, 1.10, 0.55, 1.25),
                    filter_env: AdsrParams::new(0.05, 0.90, 0.35, 1.00),
                    lfo_rate_hz: 4.2,
                    lfo_to_amp: 0.15,
                    stereo_width: 1.2,
                    master_gain_db: -7.0,
                    ..Self::default()
                },
            ),
            (
                "Brass Stab",
                Self {
                    osc_a_wave: Waveform::SuperSaw,
                    osc_a_level: 0.80,
                    osc_a_unison: 0.40,
                    osc_b_wave: Waveform::Saw,
                    osc_b_level: 0.60,
                    osc_b_detune_cents: 10.0,
                    cutoff_hz: 700.0,
                    resonance: 0.28,
                    filter_drive: 0.35,
                    filter_env_amount: 0.65,
                    amp_env: AdsrParams::new(0.025, 0.22, 0.72, 0.18),
                    filter_env: AdsrParams::new(0.045, 0.25, 0.45, 0.20),
                    stereo_width: 1.1,
                    master_gain_db: -7.5,
                    ..Self::default()
                },
            ),
            (
                "Dreamy Arp Lead",
                Self {
                    osc_a_wave: Waveform::Square,
                    osc_a_level: 0.65,
                    osc_a_pw: 0.38,
                    osc_b_wave: Waveform::Saw,
                    osc_b_level: 0.55,
                    osc_b_octave: 1,
                    osc_b_detune_cents: 5.0,
                    cutoff_hz: 2400.0,
                    resonance: 0.35,
                    filter_env_amount: 0.50,
                    amp_env: AdsrParams::new(0.004, 0.25, 0.50, 0.35),
                    filter_env: AdsrParams::new(0.004, 0.22, 0.20, 0.30),
                    lfo_rate_hz: 5.2,
                    lfo_to_pitch_cents: 6.0,
                    glide_s: 0.02,
                    master_gain_db: -7.0,
                    ..Self::default()
                },
            ),
            (
                "Reese Bass",
                Self {
                    osc_a_wave: Waveform::SuperSaw,
                    osc_a_level: 0.85,
                    osc_a_octave: -1,
                    osc_a_unison: 0.85,
                    osc_b_wave: Waveform::Saw,
                    osc_b_level: 0.70,
                    osc_b_octave: -1,
                    osc_b_detune_cents: -16.0,
                    sub_level: 0.50,
                    cutoff_hz: 950.0,
                    resonance: 0.38,
                    filter_drive: 0.55,
                    filter_env_amount: 0.25,
                    amp_env: AdsrParams::new(0.015, 0.30, 0.90, 0.22),
                    filter_env: AdsrParams::new(0.05, 0.50, 0.45, 0.30),
                    lfo_rate_hz: 0.65,
                    lfo_to_filter: 0.32,
                    glide_s: 0.055,
                    stereo_width: 0.9,
                    master_gain_db: -7.5,
                    ..Self::default()
                },
            ),
            (
                "Hollow Square Lead",
                Self {
                    osc_a_wave: Waveform::Square,
                    osc_a_level: 0.75,
                    osc_a_pw: 0.5,
                    osc_b_wave: Waveform::Square,
                    osc_b_level: 0.55,
                    osc_b_pw: 0.25,
                    osc_b_detune_cents: 8.0,
                    cutoff_hz: 2900.0,
                    resonance: 0.25,
                    filter_env_amount: 0.30,
                    amp_env: AdsrParams::new(0.008, 0.20, 0.80, 0.18),
                    lfo_rate_hz: 5.8,
                    lfo_to_pitch_cents: 10.0,
                    glide_s: 0.03,
                    master_gain_db: -6.5,
                    ..Self::default()
                },
            ),
            (
                "Chill Sine Rhodes",
                Self {
                    osc_a_wave: Waveform::Sine,
                    osc_a_level: 0.85,
                    osc_b_wave: Waveform::Triangle,
                    osc_b_level: 0.35,
                    osc_b_octave: 1,
                    cutoff_hz: 2200.0,
                    resonance: 0.12,
                    filter_drive: 0.18,
                    filter_env_amount: 0.35,
                    amp_env: AdsrParams::new(0.003, 0.90, 0.25, 0.45),
                    filter_env: AdsrParams::new(0.002, 0.28, 0.10, 0.30),
                    lfo_rate_hz: 3.2,
                    lfo_to_amp: 0.18,
                    master_gain_db: -5.0,
                    ..Self::default()
                },
            ),
            (
                "PWM Strings",
                Self {
                    osc_a_wave: Waveform::Square,
                    osc_a_level: 0.65,
                    osc_a_pw: 0.22,
                    osc_b_wave: Waveform::SuperSaw,
                    osc_b_level: 0.50,
                    osc_a_unison: 0.45,
                    osc_b_detune_cents: 7.0,
                    cutoff_hz: 2600.0,
                    resonance: 0.18,
                    filter_env_amount: 0.22,
                    amp_env: AdsrParams::new(0.32, 0.60, 0.88, 0.75),
                    filter_env: AdsrParams::new(0.40, 0.80, 0.55, 0.70),
                    lfo_rate_hz: 1.2,
                    lfo_to_pitch_cents: 6.0,
                    stereo_width: 1.25,
                    master_gain_db: -7.5,
                    ..Self::default()
                },
            ),
            (
                "Cyber Bass",
                Self {
                    osc_a_wave: Waveform::Saw,
                    osc_a_level: 0.85,
                    osc_a_octave: -1,
                    osc_b_wave: Waveform::Square,
                    osc_b_level: 0.65,
                    osc_b_octave: -1,
                    osc_b_semitone: 12,
                    osc_b_detune_cents: -9.0,
                    sub_level: 0.55,
                    cutoff_hz: 520.0,
                    resonance: 0.52,
                    filter_drive: 0.75,
                    filter_env_amount: 0.65,
                    amp_env: AdsrParams::new(0.002, 0.25, 0.70, 0.12),
                    filter_env: AdsrParams::new(0.002, 0.16, 0.25, 0.12),
                    master_gain_db: -7.5,
                    ..Self::default()
                },
            ),
            (
                "Soft Flute",
                Self {
                    osc_a_wave: Waveform::Triangle,
                    osc_a_level: 0.80,
                    osc_b_wave: Waveform::Sine,
                    osc_b_level: 0.35,
                    osc_b_octave: 1,
                    noise_level: 0.06,
                    cutoff_hz: 2800.0,
                    resonance: 0.15,
                    filter_env_amount: 0.18,
                    amp_env: AdsrParams::new(0.09, 0.25, 0.82, 0.25),
                    filter_env: AdsrParams::new(0.07, 0.25, 0.60, 0.20),
                    lfo_rate_hz: 5.0,
                    lfo_to_pitch_cents: 9.0,
                    lfo_to_amp: 0.08,
                    master_gain_db: -5.5,
                    ..Self::default()
                },
            ),
        ]
    }
}

#[derive(Clone, Debug)]
struct PolyVoice {
    active: bool,
    note: u8,
    velocity: f32,
    note_seq: u64,
    current_hz: f32,
    target_hz: f32,
    osc_a: Oscillator,
    osc_b: Oscillator,
    sub_osc: Oscillator,
    amp_env: AdsrEnvelope,
    filter_env: AdsrEnvelope,
    filter_l: ZdfSvf,
    filter_r: ZdfSvf,
}

impl Default for PolyVoice {
    fn default() -> Self {
        Self {
            active: false,
            note: 0,
            velocity: 0.0,
            note_seq: 0,
            current_hz: 440.0,
            target_hz: 440.0,
            osc_a: Oscillator::new(),
            osc_b: Oscillator::new(),
            sub_osc: Oscillator::new(),
            amp_env: AdsrEnvelope::new(),
            filter_env: AdsrEnvelope::new(),
            filter_l: ZdfSvf::new(),
            filter_r: ZdfSvf::new(),
        }
    }
}

/// 16-voice zero-allocation PolySynth engine.
#[derive(Clone, Debug)]
pub struct PolySynth {
    sample_rate: f32,
    params: PolySynthParams,
    voices: [PolyVoice; MAX_POLY_VOICES],
    lfo_osc: Oscillator,
    rng: XorShift32,
    note_counter: u64,
    last_note_hz: f32,
    has_played_note: bool,
    gain_smooth: SmoothedParam,
    cutoff_smooth: SmoothedParam,
}

impl PolySynth {
    pub fn new(sample_rate: f32) -> Self {
        let params = PolySynthParams::default();
        let gain_lin = db_to_linear(params.master_gain_db);
        let cutoff = params.cutoff_hz;
        Self {
            sample_rate: sample_rate.max(8_000.0),
            params,
            voices: core::array::from_fn(|_| PolyVoice::default()),
            lfo_osc: Oscillator::new(),
            rng: XorShift32::new(0x517C_C1B7),
            note_counter: 0,
            last_note_hz: 261.6256,
            has_played_note: false,
            gain_smooth: SmoothedParam::new(gain_lin, 8.0, sample_rate),
            cutoff_smooth: SmoothedParam::new(cutoff, 12.0, sample_rate),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.gain_smooth.set_time(8.0, self.sample_rate);
        self.cutoff_smooth.set_time(12.0, self.sample_rate);
    }

    pub fn params(&self) -> &PolySynthParams {
        &self.params
    }

    pub fn set_params(&mut self, params: PolySynthParams) {
        self.gain_smooth
            .set_target(db_to_linear(params.master_gain_db));
        self.cutoff_smooth
            .set_target(params.cutoff_hz.clamp(20.0, 20_000.0));
        self.params = params;
    }

    /// Fast zero-clone cutoff update for real-time automation lanes.
    #[inline]
    pub fn set_cutoff_hz(&mut self, cutoff_hz: f32) {
        let clamped = cutoff_hz.clamp(20.0, 20_000.0);
        self.params.cutoff_hz = clamped;
        self.cutoff_smooth.set_target(clamped);
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            *v = PolyVoice::default();
        }
        self.lfo_osc.reset(false);
        self.has_played_note = false;
        self.gain_smooth
            .reset(db_to_linear(self.params.master_gain_db));
        self.cutoff_smooth.reset(self.params.cutoff_hz);
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.01, 1.0);
        self.note_counter = self.note_counter.wrapping_add(1);
        let seq = self.note_counter;
        let target_hz = midi_to_hz(note as f32);

        // 1) Reuse matching active note smoothly.
        let mut chosen = self.voices.iter().position(|v| v.active && v.note == note);

        // 2) Else take first idle voice.
        if chosen.is_none() {
            chosen = self.voices.iter().position(|v| !v.active);
        }

        // 3) Else steal oldest releasing voice.
        if chosen.is_none() {
            chosen = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| {
                    matches!(
                        v.amp_env.stage(),
                        crate::envelope::AdsrStage::Release
                            | crate::envelope::AdsrStage::ForceRelease
                    )
                })
                .min_by_key(|(_, v)| v.note_seq)
                .map(|(idx, _)| idx);
        }

        // 4) Else steal quietest active voice.
        if chosen.is_none() {
            chosen = self
                .voices
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.amp_env
                        .level()
                        .partial_cmp(&b.amp_env.level())
                        .unwrap_or(core::cmp::Ordering::Equal)
                })
                .map(|(idx, _)| idx);
        }

        let idx = chosen.unwrap_or(0);
        let start_hz = if self.params.glide_s > 0.001 && self.has_played_note {
            self.last_note_hz
        } else {
            target_hz
        };
        self.last_note_hz = target_hz;
        self.has_played_note = true;

        let was_active = self.voices[idx].active;
        let v = &mut self.voices[idx];
        v.active = true;
        v.note = note;
        v.velocity = vel;
        v.note_seq = seq;
        v.target_hz = target_hz;
        v.current_hz = start_hz;
        if !was_active {
            v.osc_a.reset(true);
            v.osc_b.reset(true);
            v.sub_osc.reset(false);
            v.filter_l.reset();
            v.filter_r.reset();
        }
        v.amp_env.note_on();
        v.filter_env.note_on();
    }

    pub fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.note == note {
                v.amp_env.note_off();
                v.filter_env.note_off();
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                v.amp_env.force_release();
                v.filter_env.force_release();
            }
        }
    }

    /// Render active voices additively into `left` and `right` slices (zero heap allocation).
    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        if len == 0 {
            return;
        }
        let sr = self.sample_rate;
        let glide_coeff = if self.params.glide_s > 0.001 {
            1.0 - (-1.0 / (self.params.glide_s * sr)).exp()
        } else {
            1.0
        };

        let a_pitch_mult = 2.0_f32.powf(
            (self.params.osc_a_octave as f32 * 12.0
                + self.params.osc_a_semitone as f32
                + self.params.osc_a_detune_cents * 0.01)
                / 12.0,
        );
        let b_pitch_mult = 2.0_f32.powf(
            (self.params.osc_b_octave as f32 * 12.0
                + self.params.osc_b_semitone as f32
                + self.params.osc_b_detune_cents * 0.01)
                / 12.0,
        );

        let lfo_rate = self.params.lfo_rate_hz.clamp(0.05, 30.0);
        let lfo_wave = self.params.lfo_wave;
        let width = self.params.stereo_width.clamp(0.0, 2.0);
        let res = self.params.resonance.clamp(0.0, 0.96);
        let drive = self.params.filter_drive.clamp(0.0, 1.0);
        let f_mode = self.params.filter_mode;
        let key_track = self.params.key_track.clamp(0.0, 1.0);
        let env_amt = self.params.filter_env_amount.clamp(-1.0, 1.0);
        let use_osc_b = self.params.osc_b_level > 0.001;
        let use_sub = self.params.sub_level > 0.001;
        let use_noise = self.params.noise_level > 0.001;
        let stereo_signal = self.params.osc_a_wave == Waveform::SuperSaw
            || (use_osc_b && self.params.osc_b_wave == Waveform::SuperSaw)
            || use_noise;

        let mut key_mults = [1.0_f32; MAX_POLY_VOICES];
        for (vi, v) in self.voices.iter().enumerate() {
            if v.active {
                key_mults[vi] = 2.0_f32.powf(((v.note as f32 - 60.0) / 12.0) * key_track);
            }
        }
        let amp_coeffs = AdsrCoeffs::from_params(&self.params.amp_env, sr);
        let filter_coeffs = AdsrCoeffs::from_params(&self.params.filter_env, sr);

        for i in 0..len {
            let master_gain = self.gain_smooth.next_sample();
            let base_cutoff = self.cutoff_smooth.next_sample();
            let (lfo_val, _) =
                self.lfo_osc
                    .next_stereo(lfo_rate, sr, lfo_wave, 0.5, 0.0, &mut self.rng);

            let lfo_pitch_mult = if self.params.lfo_to_pitch_cents.abs() > 0.01 {
                // ln(2) / 1200 = 0.00057762265: exact within <0.01c for vibrato ranges.
                1.0 + lfo_val * self.params.lfo_to_pitch_cents * 0.000_577_622_7
            } else {
                1.0
            };
            let lfo_amp_mod = (1.0
                - self.params.lfo_to_amp.clamp(0.0, 0.9) * 0.5 * (1.0 - lfo_val))
                .clamp(0.0, 1.0);
            let update_filter = (i & 15) == 0;

            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;

            for (vi, v) in self.voices.iter_mut().enumerate() {
                if !v.active {
                    continue;
                }
                let amp = v.amp_env.next_cached(&amp_coeffs);
                if !v.amp_env.is_active() {
                    v.active = false;
                    continue;
                }
                let fenv = v.filter_env.next_cached(&filter_coeffs);

                if glide_coeff >= 1.0 {
                    v.current_hz = v.target_hz;
                } else {
                    v.current_hz += (v.target_hz - v.current_hz) * glide_coeff;
                }
                let freq = v.current_hz * lfo_pitch_mult;

                let (al, ar) = v.osc_a.next_stereo(
                    freq * a_pitch_mult,
                    sr,
                    self.params.osc_a_wave,
                    self.params.osc_a_pw,
                    self.params.osc_a_unison,
                    &mut self.rng,
                );
                let (bl, br) = if use_osc_b {
                    v.osc_b.next_stereo(
                        freq * b_pitch_mult,
                        sr,
                        self.params.osc_b_wave,
                        self.params.osc_b_pw,
                        0.0,
                        &mut self.rng,
                    )
                } else {
                    (0.0, 0.0)
                };
                let sub = if use_sub {
                    v.sub_osc
                        .next_stereo(freq * 0.5, sr, Waveform::Sine, 0.5, 0.0, &mut self.rng)
                        .0
                } else {
                    0.0
                };
                let noise = if use_noise {
                    self.rng.next_bipolar() * self.params.noise_level
                } else {
                    0.0
                };

                if update_filter {
                    let mod_octaves =
                        env_amt * fenv * 5.0 + self.params.lfo_to_filter * lfo_val * 2.5;
                    let cutoff = (base_cutoff * key_mults[vi] * 2.0_f32.powf(mod_octaves))
                        .clamp(25.0, sr * 0.44);
                    v.filter_l.set_params(f_mode, cutoff, res, sr);
                    if stereo_signal {
                        v.filter_r.copy_coeffs_from(&v.filter_l);
                    }
                }

                let voice_gain = amp * v.velocity * lfo_amp_mod;
                if stereo_signal {
                    let raw_l = al * self.params.osc_a_level
                        + bl * self.params.osc_b_level
                        + sub * self.params.sub_level
                        + noise;
                    let raw_r = ar * self.params.osc_a_level
                        + br * self.params.osc_b_level
                        + sub * self.params.sub_level
                        + noise;
                    let fl = v.filter_l.process_with_drive(raw_l, drive);
                    let fr = v.filter_r.process_with_drive(raw_r, drive);
                    sum_l += fl * voice_gain;
                    sum_r += fr * voice_gain;
                } else {
                    let raw = al * self.params.osc_a_level
                        + bl * self.params.osc_b_level
                        + sub * self.params.sub_level;
                    let fl = v.filter_l.process_with_drive(raw, drive) * voice_gain;
                    sum_l += fl;
                    sum_r += fl;
                }
            }

            // Mid/Side stereo width processing + soft protective headroom.
            let mid = 0.5 * (sum_l + sum_r);
            let side = 0.5 * (sum_l - sum_r) * width;
            let out_l = soft_clip_tanh(flush_denormal((mid + side) * master_gain));
            let out_r = soft_clip_tanh(flush_denormal((mid - side) * master_gain));

            left[i] = sanitize_sample(left[i] + out_l);
            right[i] = sanitize_sample(right[i] + out_r);
        }
    }

    /// Pan helper reserved for per-channel stereo balance tests.
    pub fn stereo_pan_gains(pan: f32) -> (f32, f32) {
        equal_power_pan(pan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_16_presets_render_finite_and_decay_to_silence() {
        let presets = PolySynthParams::presets();
        assert!(presets.len() >= 16);

        for (name, params) in presets {
            let mut synth = PolySynth::new(48_000.0);
            synth.set_params(params);
            synth.note_on(60, 0.85);

            let mut l = vec![0.0_f32; 4800];
            let mut r = vec![0.0_f32; 4800];
            synth.render_add(&mut l, &mut r);

            let mut energy = 0.0_f32;
            for (&sl, &sr) in l.iter().zip(r.iter()) {
                assert!(sl.is_finite() && sr.is_finite(), "NaN in preset {name}");
                energy += sl * sl + sr * sr;
            }
            assert!(energy > 0.01, "preset {name} produced silence: {energy}");

            synth.note_off(60);
            // Render enough release time (up to 3s) for pads to decay cleanly
            for _ in 0..35 {
                l.fill(0.0);
                r.fill(0.0);
                synth.render_add(&mut l, &mut r);
            }
            assert_eq!(
                synth.active_voice_count(),
                0,
                "preset {name} voices did not finish releasing"
            );
        }
    }

    #[test]
    fn voice_stealing_handles_24_notes_without_panic() {
        let mut synth = PolySynth::new(48_000.0);
        for n in 40..64 {
            synth.note_on(n, 0.8);
        }
        assert_eq!(synth.active_voice_count(), MAX_POLY_VOICES);
        let mut l = [0.0_f32; 256];
        let mut r = [0.0_f32; 256];
        synth.render_add(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|s| s.is_finite()));
    }
}
