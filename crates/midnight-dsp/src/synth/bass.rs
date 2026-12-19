//! MidnightDAW Acid / Sub Bass — mono/legato resonant 24dB/oct ZDF bass synthesizer
//! with detuned Reese second oscillator, pure sub sine, slide glide, and drive.

use core::f32::consts::TAU;

use crate::envelope::{AdsrCoeffs, AdsrEnvelope, AdsrParams};
use crate::filter::{FilterMode, ZdfSvf};
use crate::math::{
    db_to_linear, flush_denormal, midi_to_hz, sanitize_sample, soft_clip_tanh, SmoothedParam,
    XorShift32,
};
use crate::osc::{Oscillator, Waveform};

const MAX_NOTE_STACK: usize = 16;

/// Complete serializable patch parameters for MidnightDAW Acid / Sub Bass.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AcidBassParams {
    pub osc_wave: Waveform,
    pub osc_level: f32,
    pub osc_octave: i8,
    pub pw: f32,
    pub osc2_detune_cents: f32,
    pub osc2_level: f32,
    pub sub_level: f32,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub env_depth: f32,
    pub filter_decay_s: f32,
    pub accent: f32,
    pub drive: f32,
    pub glide_s: f32,
    pub stereo_width: f32,
    pub amp_env: AdsrParams,
    pub master_gain_db: f32,
}

impl Default for AcidBassParams {
    fn default() -> Self {
        Self {
            osc_wave: Waveform::Saw,
            osc_level: 0.85,
            osc_octave: -1,
            pw: 0.5,
            osc2_detune_cents: 8.0,
            osc2_level: 0.25,
            sub_level: 0.55,
            cutoff_hz: 520.0,
            resonance: 0.58,
            env_depth: 0.72,
            filter_decay_s: 0.24,
            accent: 0.45,
            drive: 0.36,
            glide_s: 0.045,
            stereo_width: 0.35,
            amp_env: AdsrParams::new(0.002, 0.22, 0.55, 0.09),
            master_gain_db: -5.0,
        }
    }
}

impl AcidBassParams {
    /// 8 handcrafted acid, sub, Reese, and analog mono bass presets.
    pub fn presets() -> Vec<(&'static str, Self)> {
        vec![
            ("Acid 303 Squelch", Self::default()),
            (
                "Deep 808 Sub Glide",
                Self {
                    osc_wave: Waveform::Sine,
                    osc_level: 0.65,
                    osc_octave: -1,
                    pw: 0.5,
                    osc2_detune_cents: 0.0,
                    osc2_level: 0.0,
                    sub_level: 0.90,
                    cutoff_hz: 240.0,
                    resonance: 0.15,
                    env_depth: 0.28,
                    filter_decay_s: 0.18,
                    accent: 0.25,
                    drive: 0.22,
                    glide_s: 0.085,
                    stereo_width: 0.0,
                    amp_env: AdsrParams::new(0.003, 0.45, 0.38, 0.32),
                    master_gain_db: -4.0,
                },
            ),
            (
                "Neuro Reese Bass",
                Self {
                    osc_wave: Waveform::Saw,
                    osc_level: 0.78,
                    osc_octave: -1,
                    pw: 0.5,
                    osc2_detune_cents: 26.0,
                    osc2_level: 0.78,
                    sub_level: 0.62,
                    cutoff_hz: 680.0,
                    resonance: 0.35,
                    env_depth: 0.52,
                    filter_decay_s: 0.55,
                    accent: 0.35,
                    drive: 0.52,
                    glide_s: 0.065,
                    stereo_width: 0.95,
                    amp_env: AdsrParams::new(0.010, 0.30, 0.85, 0.18),
                    master_gain_db: -6.0,
                },
            ),
            (
                "Funky Moog Slap",
                Self {
                    osc_wave: Waveform::Square,
                    osc_level: 0.80,
                    osc_octave: -1,
                    pw: 0.42,
                    osc2_detune_cents: 5.0,
                    osc2_level: 0.40,
                    sub_level: 0.50,
                    cutoff_hz: 380.0,
                    resonance: 0.42,
                    env_depth: 0.82,
                    filter_decay_s: 0.16,
                    accent: 0.62,
                    drive: 0.28,
                    glide_s: 0.015,
                    stereo_width: 0.25,
                    amp_env: AdsrParams::new(0.001, 0.18, 0.25, 0.07),
                    master_gain_db: -5.0,
                },
            ),
            (
                "Synthwave Driving Bass",
                Self {
                    osc_wave: Waveform::Saw,
                    osc_level: 0.85,
                    osc_octave: -1,
                    pw: 0.5,
                    osc2_detune_cents: 12.0,
                    osc2_level: 0.58,
                    sub_level: 0.48,
                    cutoff_hz: 820.0,
                    resonance: 0.28,
                    env_depth: 0.58,
                    filter_decay_s: 0.19,
                    accent: 0.30,
                    drive: 0.32,
                    glide_s: 0.020,
                    stereo_width: 0.60,
                    amp_env: AdsrParams::new(0.002, 0.20, 0.65, 0.10),
                    master_gain_db: -5.5,
                },
            ),
            (
                "Dark Garage Donk",
                Self {
                    osc_wave: Waveform::Triangle,
                    osc_level: 0.72,
                    osc_octave: -1,
                    pw: 0.5,
                    osc2_detune_cents: 11.0,
                    osc2_level: 0.65,
                    sub_level: 0.75,
                    cutoff_hz: 310.0,
                    resonance: 0.48,
                    env_depth: 0.76,
                    filter_decay_s: 0.13,
                    accent: 0.50,
                    drive: 0.40,
                    glide_s: 0.030,
                    stereo_width: 0.45,
                    amp_env: AdsrParams::new(0.001, 0.16, 0.20, 0.08),
                    master_gain_db: -4.5,
                },
            ),
            (
                "Warm Upright Sub",
                Self {
                    osc_wave: Waveform::Triangle,
                    osc_level: 0.78,
                    osc_octave: -1,
                    pw: 0.5,
                    osc2_detune_cents: 3.0,
                    osc2_level: 0.18,
                    sub_level: 0.70,
                    cutoff_hz: 460.0,
                    resonance: 0.12,
                    env_depth: 0.30,
                    filter_decay_s: 0.28,
                    accent: 0.15,
                    drive: 0.16,
                    glide_s: 0.025,
                    stereo_width: 0.10,
                    amp_env: AdsrParams::new(0.008, 0.32, 0.22, 0.18),
                    master_gain_db: -4.5,
                },
            ),
            (
                "Distorted Cyber Bass",
                Self {
                    osc_wave: Waveform::Square,
                    osc_level: 0.88,
                    osc_octave: -1,
                    pw: 0.32,
                    osc2_detune_cents: 17.0,
                    osc2_level: 0.72,
                    sub_level: 0.58,
                    cutoff_hz: 620.0,
                    resonance: 0.68,
                    env_depth: 0.80,
                    filter_decay_s: 0.26,
                    accent: 0.70,
                    drive: 0.82,
                    glide_s: 0.055,
                    stereo_width: 0.72,
                    amp_env: AdsrParams::new(0.001, 0.24, 0.70, 0.09),
                    master_gain_db: -6.5,
                },
            ),
        ]
    }
}

#[derive(Clone, Debug)]
pub struct AcidBass {
    sample_rate: f32,
    params: AcidBassParams,
    osc1_l: Oscillator,
    osc1_r: Oscillator,
    osc2_l: Oscillator,
    osc2_r: Oscillator,
    sub_phase: f32,
    amp_env: AdsrEnvelope,
    amp_coeffs: AdsrCoeffs,
    filt_env: f32,
    filt_l1: ZdfSvf,
    filt_l2: ZdfSvf,
    filt_r1: ZdfSvf,
    filt_r2: ZdfSvf,
    note_stack: [u8; MAX_NOTE_STACK],
    stack_len: usize,
    current_midi: f32,
    target_midi: f32,
    velocity: f32,
    gain_smooth: SmoothedParam,
    cutoff_smooth: SmoothedParam,
    rng: XorShift32,
}

impl AcidBass {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let params = AcidBassParams::default();
        let amp_coeffs = AdsrCoeffs::from_params(&params.amp_env, sr);
        Self {
            sample_rate: sr,
            gain_smooth: SmoothedParam::new(db_to_linear(params.master_gain_db), 8.0, sr),
            cutoff_smooth: SmoothedParam::new(params.cutoff_hz, 8.0, sr),
            params,
            osc1_l: Oscillator::new(),
            osc1_r: Oscillator::new(),
            osc2_l: Oscillator::new(),
            osc2_r: Oscillator::new(),
            sub_phase: 0.0,
            amp_env: AdsrEnvelope::new(),
            amp_coeffs,
            filt_env: 0.0,
            filt_l1: ZdfSvf::new(),
            filt_l2: ZdfSvf::new(),
            filt_r1: ZdfSvf::new(),
            filt_r2: ZdfSvf::new(),
            note_stack: [0; MAX_NOTE_STACK],
            stack_len: 0,
            current_midi: 36.0,
            target_midi: 36.0,
            velocity: 0.85,
            rng: XorShift32::new(0xBA55_0303),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        self.sample_rate = sr;
        self.osc1_l.reset(false);
        self.osc1_r.reset(false);
        self.osc2_l.reset(false);
        self.osc2_r.reset(false);
        self.filt_l1.reset();
        self.filt_l2.reset();
        self.filt_r1.reset();
        self.filt_r2.reset();
        self.gain_smooth.set_time(8.0, sr);
        self.cutoff_smooth.set_time(8.0, sr);
        self.amp_coeffs = AdsrCoeffs::from_params(&self.params.amp_env, sr);
    }

    pub fn set_params(&mut self, params: AcidBassParams) {
        self.gain_smooth
            .set_target(db_to_linear(params.master_gain_db));
        self.cutoff_smooth
            .set_target(params.cutoff_hz.clamp(40.0, 12_000.0));
        self.amp_coeffs = AdsrCoeffs::from_params(&params.amp_env, self.sample_rate);
        self.params = params;
    }

    /// Lightweight cutoff update for track `FilterCutoff` automation.
    pub fn set_cutoff_hz(&mut self, hz: f32) {
        let c = hz.clamp(40.0, 12_000.0);
        self.params.cutoff_hz = c;
        self.cutoff_smooth.set_target(c);
    }

    pub fn active_voice_count(&self) -> usize {
        if self.amp_env.is_active() {
            1
        } else {
            0
        }
    }

    pub fn has_active_audio(&self) -> bool {
        self.amp_env.is_active()
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let was_held = self.stack_len > 0;
        // Move/append note to top of last-note stack
        if let Some(pos) = self.note_stack[..self.stack_len]
            .iter()
            .position(|&n| n == note)
        {
            for i in pos..self.stack_len - 1 {
                self.note_stack[i] = self.note_stack[i + 1];
            }
            self.note_stack[self.stack_len - 1] = note;
        } else if self.stack_len < MAX_NOTE_STACK {
            self.note_stack[self.stack_len] = note;
            self.stack_len += 1;
        } else {
            self.note_stack[MAX_NOTE_STACK - 1] = note;
        }

        self.target_midi = note as f32;
        self.velocity = velocity.clamp(0.05, 1.0);
        if !was_held || self.params.glide_s < 0.004 {
            self.current_midi = self.target_midi;
            if !was_held {
                self.amp_env.note_on();
            }
            self.filt_env = 1.0;
        } else {
            // Legato glide: retrigger filter envelope gently on accent
            self.filt_env = self.filt_env.max(0.65 + 0.35 * self.params.accent);
        }
    }

    pub fn note_off(&mut self, note: u8) {
        if let Some(pos) = self.note_stack[..self.stack_len]
            .iter()
            .position(|&n| n == note)
        {
            for i in pos..self.stack_len - 1 {
                self.note_stack[i] = self.note_stack[i + 1];
            }
            self.stack_len -= 1;
        }
        if self.stack_len == 0 {
            self.amp_env.note_off();
        } else {
            self.target_midi = self.note_stack[self.stack_len - 1] as f32;
        }
    }

    pub fn all_notes_off(&mut self) {
        self.stack_len = 0;
        self.amp_env.note_off();
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        if frames == 0 || !self.amp_env.is_active() {
            return;
        }

        let sr = self.sample_rate;
        let inv_sr = 1.0 / sr;
        let oct_shift = (self.params.osc_octave.clamp(-2, 2) * 12) as f32;
        let glide_coeff = if self.params.glide_s > 0.002 {
            1.0 - (-1.0 / (self.params.glide_s * sr)).exp()
        } else {
            1.0
        };
        let filt_decay = (-1.0 / (self.params.filter_decay_s.max(0.02) * sr)).exp();
        let detune_ratio = 2.0_f32.powf(self.params.osc2_detune_cents.clamp(-50.0, 50.0) / 1200.0);
        let width = self.params.stereo_width.clamp(0.0, 1.0);
        let drive_gain = 1.0 + self.params.drive.clamp(0.0, 1.0) * 4.2;
        let res_base = (self.params.resonance.clamp(0.0, 0.96) * 0.88).min(0.90);
        let accent_amt = self.params.accent.clamp(0.0, 1.0) * self.velocity;
        let wave = self.params.osc_wave;
        let pw = self.params.pw.clamp(0.1, 0.9);
        let osc1_lvl = self.params.osc_level.clamp(0.0, 1.0);
        let osc2_lvl = self.params.osc2_level.clamp(0.0, 1.0);
        let sub_lvl = self.params.sub_level.clamp(0.0, 1.0);

        for i in 0..frames {
            let amp = self.amp_env.next_cached(&self.amp_coeffs);
            if !self.amp_env.is_active() {
                break;
            }
            self.current_midi += (self.target_midi - self.current_midi) * glide_coeff;
            let main_hz = midi_to_hz(self.current_midi + oct_shift);
            let sub_hz = main_hz * 0.5;

            self.sub_phase += sub_hz * inv_sr;
            if self.sub_phase >= 1.0 {
                self.sub_phase -= 1.0;
            }
            let sub_sig = (self.sub_phase * TAU).sin() * sub_lvl * 0.65;

            let s1_l = self
                .osc1_l
                .next_stereo(main_hz, sr, wave, pw, 0.35, &mut self.rng)
                .0
                * osc1_lvl;
            let s2_l = if osc2_lvl > 0.002 {
                self.osc2_l
                    .next_stereo(main_hz * detune_ratio, sr, wave, pw, 0.35, &mut self.rng)
                    .0
                    * osc2_lvl
            } else {
                0.0
            };
            let s1_r = if width > 0.01 && osc2_lvl > 0.002 {
                self.osc1_r
                    .next_stereo(main_hz, sr, wave, pw, 0.35, &mut self.rng)
                    .1
                    * osc1_lvl
            } else {
                s1_l
            };
            let s2_r = if width > 0.01 && osc2_lvl > 0.002 {
                self.osc2_r
                    .next_stereo(main_hz / detune_ratio, sr, wave, pw, 0.35, &mut self.rng)
                    .1
                    * osc2_lvl
            } else {
                s2_l
            };

            let raw_l = soft_clip_tanh((s1_l + s2_l + sub_sig) * 0.55 * drive_gain);
            let raw_r = soft_clip_tanh((s1_r + s2_r + sub_sig) * 0.55 * drive_gain);

            // Control-rate update every 8 samples keeps ZDF dual-cascade crisp and fast
            let base_cut = self.cutoff_smooth.next_sample();
            if i & 7 == 0 {
                let env_mod = self.filt_env * self.params.env_depth * (1.0 + accent_amt * 0.55);
                let cut = (base_cut * 2.0_f32.powf(env_mod * 5.2)).clamp(40.0, 14_000.0);
                let res = (res_base + accent_amt * 0.08 * self.filt_env).clamp(0.0, 0.94);
                self.filt_l1.set_params(FilterMode::LowPass, cut, res, sr);
                self.filt_l2.copy_coeffs_from(&self.filt_l1);
                self.filt_r1.copy_coeffs_from(&self.filt_l1);
                self.filt_r2.copy_coeffs_from(&self.filt_l1);
            }
            self.filt_env = flush_denormal(self.filt_env * filt_decay);

            let fl = self.filt_l2.process(self.filt_l1.process(raw_l));
            let fr = self.filt_r2.process(self.filt_r1.process(raw_r));
            let mid = 0.5 * (fl + fr);
            let side = 0.5 * (fl - fr) * width;
            let g = self.gain_smooth.next_sample() * amp * (0.65 + 0.35 * self.velocity);
            left[i] += sanitize_sample((mid + side) * g);
            right[i] += sanitize_sample((mid - side) * g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acid_bass_renders_all_presets_with_legato_and_silence() {
        let mut bass = AcidBass::new(48_000.0);
        for (_, preset) in AcidBassParams::presets() {
            bass.set_params(preset);
            bass.note_on(36, 0.9);
            let mut l = [0.0_f32; 256];
            let mut r = [0.0_f32; 256];
            let mut energy = 0.0_f32;
            for b in 0..10 {
                if b == 4 {
                    bass.note_on(43, 0.95); // legato slide
                }
                l.fill(0.0);
                r.fill(0.0);
                bass.render_add(&mut l, &mut r);
                for (&sl, &sr) in l.iter().zip(r.iter()) {
                    assert!(sl.is_finite() && sr.is_finite());
                    energy += sl * sl + sr * sr;
                }
            }
            assert!(energy > 0.05, "acid bass preset produced silence");
            bass.all_notes_off();
            for _ in 0..120 {
                l.fill(0.0);
                r.fill(0.0);
                bass.render_add(&mut l, &mut r);
            }
        }
        assert_eq!(bass.active_voice_count(), 0);
    }
}
