//! MidnightDAW Acoustic Keys — 16-voice velocity-sensitive modal/harmonic keys synthesizer
//! covering Grand Piano, Felt Upright, Electric Tine, and Wood Mallet models with stereo tremolo & room diffuser.

use core::f32::consts::TAU;

use crate::filter::Biquad;
use crate::math::{
    db_to_linear, equal_power_pan, flush_denormal, midi_to_hz, sanitize_sample, soft_clip_tanh,
    SmoothedParam, XorShift32,
};

pub const MAX_KEYS_VOICES: usize = 16;
const ROOM_LEN_L: usize = 673;
const ROOM_LEN_R: usize = 811;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum KeysModel {
    #[default]
    GrandPiano,
    ElectricTine,
    FeltUpright,
    WoodMallet,
}

impl KeysModel {
    pub const ALL: [Self; 4] = [
        Self::GrandPiano,
        Self::ElectricTine,
        Self::FeltUpright,
        Self::WoodMallet,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::GrandPiano => "Grand Piano",
            Self::ElectricTine => "Electric Tine",
            Self::FeltUpright => "Felt Upright",
            Self::WoodMallet => "Wood Mallet",
        }
    }

    const fn partial_ratios(self) -> [f32; 5] {
        match self {
            Self::GrandPiano => [1.0, 2.0, 3.0, 4.0, 5.0],
            Self::ElectricTine => [1.0, 2.0, 3.0, 7.0, 11.0],
            Self::FeltUpright => [1.0, 2.0, 3.0, 4.0, 6.0],
            Self::WoodMallet => [1.0, 3.98, 9.2, 2.0, 5.4],
        }
    }

    const fn partial_weights(self) -> [f32; 5] {
        match self {
            Self::GrandPiano => [1.0, 0.56, 0.30, 0.16, 0.09],
            Self::ElectricTine => [1.0, 0.32, 0.14, 0.22, 0.08],
            Self::FeltUpright => [1.0, 0.38, 0.15, 0.06, 0.03],
            Self::WoodMallet => [1.0, 0.38, 0.12, 0.22, 0.09],
        }
    }
}

/// Complete serializable patch parameters for MidnightDAW Acoustic Keys.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AcousticKeysParams {
    pub model: KeysModel,
    pub brightness: f32,
    pub hammer_noise: f32,
    pub inharmonicity: f32,
    pub decay_s: f32,
    pub release_s: f32,
    pub tone_hz: f32,
    pub tremolo_rate_hz: f32,
    pub tremolo_depth: f32,
    pub room_mix: f32,
    pub master_gain_db: f32,
}

impl Default for AcousticKeysParams {
    fn default() -> Self {
        Self {
            model: KeysModel::GrandPiano,
            brightness: 0.65,
            hammer_noise: 0.22,
            inharmonicity: 0.18,
            decay_s: 1.85,
            release_s: 0.32,
            tone_hz: 7200.0,
            tremolo_rate_hz: 3.6,
            tremolo_depth: 0.0,
            room_mix: 0.24,
            master_gain_db: -4.5,
        }
    }
}

impl AcousticKeysParams {
    /// 8 handcrafted acoustic piano, electric tine, felt upright, and mallet presets.
    pub fn presets() -> Vec<(&'static str, Self)> {
        vec![
            ("Concert Grand Piano", Self::default()),
            (
                "Midnight Felt Piano",
                Self {
                    model: KeysModel::FeltUpright,
                    brightness: 0.28,
                    hammer_noise: 0.34,
                    inharmonicity: 0.12,
                    decay_s: 2.20,
                    release_s: 0.55,
                    tone_hz: 2400.0,
                    tremolo_rate_hz: 1.8,
                    tremolo_depth: 0.0,
                    room_mix: 0.42,
                    master_gain_db: -4.0,
                },
            ),
            (
                "Suitcase Rhodes 73",
                Self {
                    model: KeysModel::ElectricTine,
                    brightness: 0.58,
                    hammer_noise: 0.16,
                    inharmonicity: 0.04,
                    decay_s: 2.40,
                    release_s: 0.36,
                    tone_hz: 4800.0,
                    tremolo_rate_hz: 4.2,
                    tremolo_depth: 0.55,
                    room_mix: 0.26,
                    master_gain_db: -4.5,
                },
            ),
            (
                "Wurlitzer 200A Bark",
                Self {
                    model: KeysModel::ElectricTine,
                    brightness: 0.78,
                    hammer_noise: 0.28,
                    inharmonicity: 0.16,
                    decay_s: 1.45,
                    release_s: 0.22,
                    tone_hz: 5200.0,
                    tremolo_rate_hz: 5.8,
                    tremolo_depth: 0.42,
                    room_mix: 0.16,
                    master_gain_db: -4.5,
                },
            ),
            (
                "Celesta Music Box",
                Self {
                    model: KeysModel::WoodMallet,
                    brightness: 0.90,
                    hammer_noise: 0.14,
                    inharmonicity: 0.08,
                    decay_s: 1.65,
                    release_s: 0.45,
                    tone_hz: 10_500.0,
                    tremolo_rate_hz: 3.2,
                    tremolo_depth: 0.15,
                    room_mix: 0.48,
                    master_gain_db: -6.0,
                },
            ),
            (
                "Warm Marimba",
                Self {
                    model: KeysModel::WoodMallet,
                    brightness: 0.46,
                    hammer_noise: 0.38,
                    inharmonicity: 0.05,
                    decay_s: 0.62,
                    release_s: 0.18,
                    tone_hz: 3800.0,
                    tremolo_rate_hz: 2.0,
                    tremolo_depth: 0.0,
                    room_mix: 0.22,
                    master_gain_db: -4.0,
                },
            ),
            (
                "Lo-Fi Cassette Keys",
                Self {
                    model: KeysModel::FeltUpright,
                    brightness: 0.34,
                    hammer_noise: 0.40,
                    inharmonicity: 0.32,
                    decay_s: 1.75,
                    release_s: 0.48,
                    tone_hz: 2100.0,
                    tremolo_rate_hz: 2.8,
                    tremolo_depth: 0.32,
                    room_mix: 0.45,
                    master_gain_db: -4.5,
                },
            ),
            (
                "Dreamy Vibraphone",
                Self {
                    model: KeysModel::WoodMallet,
                    brightness: 0.64,
                    hammer_noise: 0.12,
                    inharmonicity: 0.03,
                    decay_s: 2.80,
                    release_s: 0.72,
                    tone_hz: 6800.0,
                    tremolo_rate_hz: 5.4,
                    tremolo_depth: 0.68,
                    room_mix: 0.52,
                    master_gain_db: -5.5,
                },
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug)]
struct KeysVoice {
    active: bool,
    held: bool,
    note: u8,
    velocity: f32,
    age: u64,
    base_hz: f32,
    pan_l: f32,
    pan_r: f32,
    phases: [f32; 5],
    envs: [f32; 5],
    hammer_env: f32,
}

impl Default for KeysVoice {
    fn default() -> Self {
        Self {
            active: false,
            held: false,
            note: 60,
            velocity: 0.0,
            age: 0,
            base_hz: 261.63,
            pan_l: 0.707,
            pan_r: 0.707,
            phases: [0.0; 5],
            envs: [0.0; 5],
            hammer_env: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AcousticKeys {
    sample_rate: f32,
    params: AcousticKeysParams,
    voices: [KeysVoice; MAX_KEYS_VOICES],
    age_counter: u64,
    rng: XorShift32,
    trem_phase: f32,
    tone_l: Biquad,
    tone_r: Biquad,
    room_l: Vec<f32>,
    room_r: Vec<f32>,
    room_pos_l: usize,
    room_pos_r: usize,
    gain_smooth: SmoothedParam,
    tail_energy: f32,
}

impl AcousticKeys {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let params = AcousticKeysParams::default();
        let mut tone_l = Biquad::default();
        let mut tone_r = Biquad::default();
        tone_l.set_low_pass(params.tone_hz, 0.707, sr);
        tone_r.set_low_pass(params.tone_hz, 0.707, sr);
        Self {
            sample_rate: sr,
            gain_smooth: SmoothedParam::new(db_to_linear(params.master_gain_db), 10.0, sr),
            params,
            voices: [KeysVoice::default(); MAX_KEYS_VOICES],
            age_counter: 0,
            rng: XorShift32::new(0x4B45_5953),
            trem_phase: 0.0,
            tone_l,
            tone_r,
            room_l: vec![0.0; ROOM_LEN_L],
            room_r: vec![0.0; ROOM_LEN_R],
            room_pos_l: 0,
            room_pos_r: 0,
            tail_energy: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        self.sample_rate = sr;
        self.gain_smooth.set_time(10.0, sr);
        self.tone_l.set_low_pass(self.params.tone_hz, 0.707, sr);
        self.tone_r.set_low_pass(self.params.tone_hz, 0.707, sr);
        self.room_l.fill(0.0);
        self.room_r.fill(0.0);
        self.room_pos_l = 0;
        self.room_pos_r = 0;
        self.tail_energy = 0.0;
    }

    pub fn set_params(&mut self, params: AcousticKeysParams) {
        self.gain_smooth
            .set_target(db_to_linear(params.master_gain_db));
        if (params.tone_hz - self.params.tone_hz).abs() > 1.0 {
            let hz = params.tone_hz.clamp(400.0, 16_000.0);
            self.tone_l.set_low_pass(hz, 0.707, self.sample_rate);
            self.tone_r.set_low_pass(hz, 0.707, self.sample_rate);
        }
        self.params = params;
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn has_active_audio(&self) -> bool {
        self.active_voice_count() > 0 || self.tail_energy > 1.0e-5
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.04, 1.0);
        self.age_counter += 1;

        let idx = self
            .voices
            .iter()
            .position(|v| !v.active)
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.held)
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
            })
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);

        // Stereo piano-key panning: low notes slightly left, high notes slightly right
        let pan = ((note as f32 - 60.0) / 36.0).clamp(-0.65, 0.65);
        let (pl, pr) = equal_power_pan(pan);

        let v = &mut self.voices[idx];
        v.active = true;
        v.held = true;
        v.note = note;
        v.velocity = vel;
        v.age = self.age_counter;
        v.base_hz = midi_to_hz(note as f32);
        v.pan_l = pl;
        v.pan_r = pr;
        v.phases = [0.0; 5];
        v.envs = [1.0, 0.9 + 0.2 * vel, 0.8 + 0.3 * vel, vel, vel * vel];
        v.hammer_env = 1.0;
        self.tail_energy = 1.0;
    }

    pub fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.note == note {
                v.held = false;
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
        }
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        if frames == 0 || !self.has_active_audio() {
            return;
        }

        let sr = self.sample_rate;
        let inv_sr = 1.0 / sr;
        let nyquist = sr * 0.45;
        let ratios = self.params.model.partial_ratios();
        let base_weights = self.params.model.partial_weights();
        let bright = self.params.brightness.clamp(0.0, 1.0);
        let inharm = self.params.inharmonicity.clamp(0.0, 1.0) * 0.0028;
        let decay_s = self.params.decay_s.max(0.08);
        let release_s = self.params.release_s.max(0.03);
        let hammer_amt = self.params.hammer_noise.clamp(0.0, 1.0);
        let hammer_decay = (-1.0 / (0.011 * sr)).exp();
        let trem_inc = self.params.tremolo_rate_hz.clamp(0.2, 12.0) * inv_sr;
        let trem_depth = self.params.tremolo_depth.clamp(0.0, 1.0) * 0.65;
        let room_mix = self.params.room_mix.clamp(0.0, 0.85);
        let rel_mult = (-3.5 / (release_s * sr)).exp();

        let mut peak_block = 0.0_f32;
        for i in 0..frames {
            self.trem_phase += trem_inc;
            if self.trem_phase >= 1.0 {
                self.trem_phase -= 1.0;
            }
            let trem_l = 1.0 - trem_depth * (0.5 + 0.5 * (self.trem_phase * TAU).sin());
            let trem_r = 1.0 - trem_depth * (0.5 - 0.5 * (self.trem_phase * TAU).sin());

            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;

            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                let pitch_scale = (60.0 / v.note.max(24) as f32).clamp(0.35, 1.75);
                let mut vsig = 0.0_f32;

                for k in 0..5 {
                    if v.envs[k] < 1.0e-4 {
                        continue;
                    }
                    let fk = ratios[k];
                    let stretch = (1.0 + inharm * fk * fk).sqrt();
                    let freq = v.base_hz * fk * stretch;
                    if freq >= nyquist {
                        v.envs[k] = 0.0;
                        continue;
                    }
                    let mut ph = v.phases[k] + freq * inv_sr;
                    if ph >= 1.0 {
                        ph -= 1.0;
                    }
                    v.phases[k] = ph;

                    let bright_mul = if k == 0 {
                        1.0
                    } else {
                        0.30 + bright * (0.55 + 0.45 * v.velocity)
                    };
                    vsig += (ph * TAU).sin() * base_weights[k] * bright_mul * v.envs[k];

                    let dec = if v.held {
                        let p_decay = (decay_s * pitch_scale / (1.0 + k as f32 * 0.72)).max(0.05);
                        (-2.4 / (p_decay * sr)).exp()
                    } else {
                        rel_mult
                    };
                    v.envs[k] = flush_denormal(v.envs[k] * dec);
                }

                if hammer_amt > 0.002 && v.hammer_env > 1.0e-4 {
                    vsig += self.rng.next_bipolar() * v.hammer_env * hammer_amt * 0.14;
                    v.hammer_env = flush_denormal(v.hammer_env * hammer_decay);
                }

                if v.envs[0] < 1.0e-4 && v.envs[1] < 1.0e-4 && v.hammer_env < 1.0e-4 {
                    v.active = false;
                    continue;
                }

                let scaled = vsig * 0.34 * (0.35 + 0.65 * v.velocity);
                sum_l += scaled * v.pan_l;
                sum_r += scaled * v.pan_r;
            }

            // Warm body tone filter + stereo tremolo
            let tl = self.tone_l.process(soft_clip_tanh(sum_l * 1.15)) * trem_l;
            let tr = self.tone_r.process(soft_clip_tanh(sum_r * 1.15)) * trem_r;

            // Lightweight cross-coupled stereo room diffuser
            let rl = self.room_l[self.room_pos_l];
            let rr = self.room_r[self.room_pos_r];
            self.room_l[self.room_pos_l] = flush_denormal(tl * 0.65 + rr * 0.38);
            self.room_r[self.room_pos_r] = flush_denormal(tr * 0.65 + rl * 0.38);
            self.room_pos_l = (self.room_pos_l + 1) % ROOM_LEN_L;
            self.room_pos_r = (self.room_pos_r + 1) % ROOM_LEN_R;

            let g = self.gain_smooth.next_sample();
            let out_l = sanitize_sample((tl * (1.0 - room_mix) + rl * room_mix) * g);
            let out_r = sanitize_sample((tr * (1.0 - room_mix) + rr * room_mix) * g);
            peak_block = peak_block.max(out_l.abs()).max(out_r.abs());

            left[i] += out_l;
            right[i] += out_r;
        }

        if self.active_voice_count() > 0 {
            self.tail_energy = 1.0;
        } else {
            self.tail_energy = flush_denormal((self.tail_energy * 0.85).max(peak_block));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acoustic_keys_renders_all_presets_and_decays() {
        let mut keys = AcousticKeys::new(48_000.0);
        for (_, preset) in AcousticKeysParams::presets() {
            keys.set_params(preset);
            keys.note_on(60, 0.85);
            keys.note_on(67, 0.78);
            let mut l = [0.0_f32; 256];
            let mut r = [0.0_f32; 256];
            let mut energy = 0.0_f32;
            for _ in 0..8 {
                l.fill(0.0);
                r.fill(0.0);
                keys.render_add(&mut l, &mut r);
                for (&sl, &sr) in l.iter().zip(r.iter()) {
                    assert!(sl.is_finite() && sr.is_finite());
                    energy += sl * sl + sr * sr;
                }
            }
            assert!(energy > 0.02, "keys preset produced silence");
            keys.all_notes_off();
            for _ in 0..450 {
                l.fill(0.0);
                r.fill(0.0);
                keys.render_add(&mut l, &mut r);
            }
        }
        assert_eq!(keys.active_voice_count(), 0);
    }
}
