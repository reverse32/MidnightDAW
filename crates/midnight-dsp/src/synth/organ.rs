//! MidnightDAW Tonewheel Organ — 12-voice additive 9-drawbar Hammond-style organ
//! with key-click, harmonic percussion, tube overdrive, scanner vibrato, and stereo Leslie rotary speaker.

use core::f32::consts::TAU;

use crate::filter::Biquad;
use crate::math::{
    db_to_linear, flush_denormal, midi_to_hz, sanitize_sample, soft_clip_tanh, SmoothedParam,
    XorShift32,
};

pub const MAX_ORGAN_VOICES: usize = 12;
const ROTARY_DELAY_LEN: usize = 1024;
const DRAWBAR_RATIOS: [f32; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
const DRAWBAR_LABELS: [&str; 9] = ["16'", "5⅓'", "8'", "4'", "2⅔'", "2'", "1⅗'", "1⅓'", "1'"];

/// Complete serializable patch parameters for MidnightDAW Tonewheel Organ.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DrawbarOrganParams {
    /// 9 drawbar levels `[0.0, 1.0]` corresponding to `16', 5⅓', 8', 4', 2⅔', 2', 1⅗', 1⅓', 1'`.
    pub drawbars: [f32; 9],
    /// Key-click transient amount `[0.0, 1.0]`.
    pub key_click: f32,
    /// Harmonic percussion level `[0.0, 1.0]`.
    pub percussion_level: f32,
    /// `true` = 3rd harmonic percussion, `false` = 2nd harmonic.
    pub percussion_third: bool,
    /// `true` = fast decay percussion, `false` = slow decay.
    pub percussion_fast: bool,
    /// Tube amp overdrive `[0.0, 1.0]`.
    pub drive: f32,
    /// Scanner vibrato/chorus depth `[0.0, 1.0]`.
    pub vibrato_depth: f32,
    /// Stereo Leslie rotary speaker mix `[0.0, 1.0]`.
    pub rotary_mix: f32,
    /// `true` = fast tremolo (~6.4 Hz), `false` = slow chorale (~0.8 Hz).
    pub rotary_fast: bool,
    /// Tone low-pass cutoff `[400.0, 12000.0]` Hz.
    pub tone_hz: f32,
    /// Master output gain `[-24.0, 6.0]` dB.
    pub master_gain_db: f32,
}

impl Default for DrawbarOrganParams {
    fn default() -> Self {
        Self {
            drawbars: [0.85, 0.0, 0.90, 0.70, 0.0, 0.35, 0.0, 0.0, 0.0],
            key_click: 0.32,
            percussion_level: 0.35,
            percussion_third: true,
            percussion_fast: true,
            drive: 0.22,
            vibrato_depth: 0.20,
            rotary_mix: 0.55,
            rotary_fast: false,
            tone_hz: 6200.0,
            master_gain_db: -6.0,
        }
    }
}

impl DrawbarOrganParams {
    pub const fn drawbar_label(idx: usize) -> &'static str {
        if idx < DRAWBAR_LABELS.len() {
            DRAWBAR_LABELS[idx]
        } else {
            ""
        }
    }

    /// 8 handcrafted tonewheel organ presets.
    pub fn presets() -> Vec<(&'static str, Self)> {
        vec![
            ("Jazz B3 Classic", Self::default()),
            (
                "Gospel Full Drawbars",
                Self {
                    drawbars: [1.0, 0.75, 1.0, 0.85, 0.65, 0.70, 0.45, 0.50, 0.60],
                    key_click: 0.42,
                    percussion_level: 0.25,
                    percussion_third: false,
                    percussion_fast: true,
                    drive: 0.38,
                    vibrato_depth: 0.32,
                    rotary_mix: 0.75,
                    rotary_fast: true,
                    tone_hz: 7800.0,
                    master_gain_db: -8.0,
                },
            ),
            (
                "Soul Percussion",
                Self {
                    drawbars: [0.80, 0.20, 0.95, 0.55, 0.0, 0.20, 0.0, 0.0, 0.0],
                    key_click: 0.48,
                    percussion_level: 0.78,
                    percussion_third: true,
                    percussion_fast: true,
                    drive: 0.26,
                    vibrato_depth: 0.28,
                    rotary_mix: 0.60,
                    rotary_fast: false,
                    tone_hz: 5800.0,
                    master_gain_db: -6.0,
                },
            ),
            (
                "Rock Overdrive Organ",
                Self {
                    drawbars: [0.95, 0.90, 0.95, 0.85, 0.75, 0.65, 0.35, 0.30, 0.25],
                    key_click: 0.55,
                    percussion_level: 0.15,
                    percussion_third: true,
                    percussion_fast: true,
                    drive: 0.72,
                    vibrato_depth: 0.18,
                    rotary_mix: 0.65,
                    rotary_fast: true,
                    tone_hz: 5200.0,
                    master_gain_db: -8.5,
                },
            ),
            (
                "Cathedral Pipe Organ",
                Self {
                    drawbars: [1.0, 0.40, 0.90, 0.85, 0.55, 0.75, 0.40, 0.55, 0.80],
                    key_click: 0.08,
                    percussion_level: 0.0,
                    percussion_third: false,
                    percussion_fast: false,
                    drive: 0.05,
                    vibrato_depth: 0.12,
                    rotary_mix: 0.30,
                    rotary_fast: false,
                    tone_hz: 9000.0,
                    master_gain_db: -7.5,
                },
            ),
            (
                "Lo-Fi Transistor Vox",
                Self {
                    drawbars: [0.25, 0.0, 0.80, 0.95, 0.30, 0.85, 0.20, 0.65, 0.75],
                    key_click: 0.60,
                    percussion_level: 0.30,
                    percussion_third: true,
                    percussion_fast: true,
                    drive: 0.45,
                    vibrato_depth: 0.65,
                    rotary_mix: 0.25,
                    rotary_fast: false,
                    tone_hz: 4200.0,
                    master_gain_db: -6.5,
                },
            ),
            (
                "Soft Warm Drawbars",
                Self {
                    drawbars: [0.75, 0.0, 0.85, 0.45, 0.0, 0.15, 0.0, 0.0, 0.0],
                    key_click: 0.14,
                    percussion_level: 0.12,
                    percussion_third: false,
                    percussion_fast: false,
                    drive: 0.08,
                    vibrato_depth: 0.35,
                    rotary_mix: 0.50,
                    rotary_fast: false,
                    tone_hz: 3600.0,
                    master_gain_db: -5.5,
                },
            ),
            (
                "Rotary Swell Pad",
                Self {
                    drawbars: [0.90, 0.50, 0.75, 0.65, 0.35, 0.45, 0.20, 0.25, 0.30],
                    key_click: 0.06,
                    percussion_level: 0.0,
                    percussion_third: true,
                    percussion_fast: false,
                    drive: 0.18,
                    vibrato_depth: 0.42,
                    rotary_mix: 0.92,
                    rotary_fast: true,
                    tone_hz: 4800.0,
                    master_gain_db: -6.5,
                },
            ),
        ]
    }
}

#[derive(Clone, Copy, Debug)]
struct OrganVoice {
    active: bool,
    held: bool,
    note: u8,
    velocity: f32,
    age: u64,
    base_hz: f32,
    phases: [f32; 9],
    perc_phase: f32,
    perc_env: f32,
    click_env: f32,
    amp_env: f32,
}

impl Default for OrganVoice {
    fn default() -> Self {
        Self {
            active: false,
            held: false,
            note: 60,
            velocity: 0.0,
            age: 0,
            base_hz: 261.63,
            phases: [0.0; 9],
            perc_phase: 0.0,
            perc_env: 0.0,
            click_env: 0.0,
            amp_env: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DrawbarOrgan {
    sample_rate: f32,
    params: DrawbarOrganParams,
    voices: [OrganVoice; MAX_ORGAN_VOICES],
    age_counter: u64,
    rng: XorShift32,
    vibrato_phase: f32,
    rotary_phase: f32,
    rotary_rate_hz: f32,
    rotary_buf: Vec<f32>,
    rotary_write: usize,
    tone_l: Biquad,
    tone_r: Biquad,
    gain_smooth: SmoothedParam,
    tail_energy: f32,
}

impl DrawbarOrgan {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let params = DrawbarOrganParams::default();
        let mut tone_l = Biquad::default();
        let mut tone_r = Biquad::default();
        tone_l.set_low_pass(params.tone_hz, 0.707, sr);
        tone_r.set_low_pass(params.tone_hz, 0.707, sr);
        Self {
            sample_rate: sr,
            gain_smooth: SmoothedParam::new(db_to_linear(params.master_gain_db), 10.0, sr),
            params,
            voices: [OrganVoice::default(); MAX_ORGAN_VOICES],
            age_counter: 0,
            rng: XorShift32::new(0xB300_7A22),
            vibrato_phase: 0.0,
            rotary_phase: 0.0,
            rotary_rate_hz: 0.85,
            rotary_buf: vec![0.0; ROTARY_DELAY_LEN],
            rotary_write: 0,
            tone_l,
            tone_r,
            tail_energy: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        self.sample_rate = sr;
        self.gain_smooth.set_time(10.0, sr);
        self.tone_l.set_low_pass(self.params.tone_hz, 0.707, sr);
        self.tone_r.set_low_pass(self.params.tone_hz, 0.707, sr);
        self.rotary_buf.fill(0.0);
        self.rotary_write = 0;
        self.tail_energy = 0.0;
    }

    pub fn set_params(&mut self, params: DrawbarOrganParams) {
        self.gain_smooth
            .set_target(db_to_linear(params.master_gain_db));
        if (params.tone_hz - self.params.tone_hz).abs() > 1.0 {
            let hz = params.tone_hz.clamp(400.0, 14_000.0);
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
        let vel = velocity.clamp(0.02, 1.0);
        self.age_counter += 1;

        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.note == note)
            .or_else(|| self.voices.iter().position(|v| !v.active))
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

        let v = &mut self.voices[idx];
        let retrigger = v.active && v.note == note;
        v.active = true;
        v.held = true;
        v.note = note;
        v.velocity = vel;
        v.age = self.age_counter;
        v.base_hz = midi_to_hz(note as f32);
        if !retrigger {
            // Slight random phase seed avoids harsh digital phase alignment on chords
            let seed = self.rng.next_bipolar() * 0.5 + 0.5;
            for (k, ph) in v.phases.iter_mut().enumerate() {
                *ph = (seed + k as f32 * 0.137).fract();
            }
            v.perc_phase = 0.0;
        }
        v.perc_env = 1.0;
        v.click_env = 1.0;
        v.amp_env = v.amp_env.max(0.05);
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
        let drawbars = self.params.drawbars;
        let mut drawbar_sum = 0.0_f32;
        for &d in &drawbars {
            drawbar_sum += d.max(0.0);
        }
        let norm_scale = 0.34 / drawbar_sum.max(1.2);

        let perc_ratio = if self.params.percussion_third {
            3.0
        } else {
            2.0
        };
        let perc_decay = (-1.0
            / (if self.params.percussion_fast {
                0.14
            } else {
                0.36
            } * sr))
            .exp();
        let click_decay = (-1.0 / (0.004 * sr)).exp();
        let atk_coeff = 1.0 - (-1.0 / (0.003 * sr)).exp();
        let rel_coeff = 1.0 - (-1.0 / (0.018 * sr)).exp();
        let vib_inc = 6.2 * inv_sr;
        let vib_depth = self.params.vibrato_depth.clamp(0.0, 1.0) * 0.0065;
        let drive_amt = 1.0 + self.params.drive.clamp(0.0, 1.0) * 3.8;
        let drive_norm = 1.0 / (1.0 + self.params.drive.clamp(0.0, 1.0) * 1.15);
        let rotary_mix = self.params.rotary_mix.clamp(0.0, 1.0);
        let target_rot_rate = if self.params.rotary_fast { 6.3 } else { 0.85 };
        let rot_ramp = 1.0 - (-1.0 / (0.55 * sr)).exp();
        let buf_mask = ROTARY_DELAY_LEN - 1;
        let mut peak_block = 0.0_f32;

        for i in 0..frames {
            self.vibrato_phase += vib_inc;
            if self.vibrato_phase >= 1.0 {
                self.vibrato_phase -= 1.0;
            }
            let vib_mul = 1.0 + (self.vibrato_phase * TAU).sin() * vib_depth;

            let mut mono = 0.0_f32;
            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                let target_env = if v.held { 1.0 } else { 0.0 };
                let coeff = if v.held { atk_coeff } else { rel_coeff };
                v.amp_env += (target_env - v.amp_env) * coeff;
                if !v.held && v.amp_env < 1.0e-4 {
                    v.active = false;
                    v.amp_env = 0.0;
                    continue;
                }

                let f0 = v.base_hz * vib_mul;
                let mut sum = 0.0_f32;
                for (k, &lvl) in drawbars.iter().enumerate() {
                    if lvl <= 0.002 {
                        continue;
                    }
                    let freq = f0 * DRAWBAR_RATIOS[k];
                    if freq >= nyquist {
                        continue;
                    }
                    let mut ph = v.phases[k] + freq * inv_sr;
                    if ph >= 1.0 {
                        ph -= 1.0;
                    }
                    v.phases[k] = ph;
                    sum += (ph * TAU).sin() * lvl;
                }

                let mut voice_sig = sum * norm_scale;

                if self.params.percussion_level > 0.002 && v.perc_env > 1.0e-4 {
                    let pf = f0 * perc_ratio;
                    if pf < nyquist {
                        v.perc_phase += pf * inv_sr;
                        if v.perc_phase >= 1.0 {
                            v.perc_phase -= 1.0;
                        }
                        voice_sig += (v.perc_phase * TAU).sin()
                            * v.perc_env
                            * self.params.percussion_level
                            * 0.16;
                    }
                    v.perc_env = flush_denormal(v.perc_env * perc_decay);
                }

                if self.params.key_click > 0.002 && v.click_env > 1.0e-4 {
                    voice_sig +=
                        self.rng.next_bipolar() * v.click_env * self.params.key_click * 0.11;
                    v.click_env = flush_denormal(v.click_env * click_decay);
                }

                mono += voice_sig * v.amp_env * (0.55 + 0.45 * v.velocity);
            }

            // Tube overdrive
            let driven = soft_clip_tanh(mono * drive_amt) * drive_norm;

            // Stereo Leslie-style rotary speaker with doppler + amplitude modulation
            self.rotary_rate_hz += (target_rot_rate - self.rotary_rate_hz) * rot_ramp;
            self.rotary_phase += self.rotary_rate_hz * inv_sr;
            if self.rotary_phase >= 1.0 {
                self.rotary_phase -= 1.0;
            }
            let rot_sin = (self.rotary_phase * TAU).sin();
            let rot_cos = (self.rotary_phase * TAU).cos();

            self.rotary_buf[self.rotary_write] = flush_denormal(driven);
            let base_d = sr * 0.0045;
            let mod_d = sr * 0.0018;
            let dl = (base_d + rot_sin * mod_d).clamp(2.0, (ROTARY_DELAY_LEN - 4) as f32);
            let dr = (base_d - rot_sin * mod_d).clamp(2.0, (ROTARY_DELAY_LEN - 4) as f32);

            let wet_l = read_linear_wrap(&self.rotary_buf, self.rotary_write, dl, buf_mask)
                * (0.82 + 0.24 * rot_cos);
            let wet_r = read_linear_wrap(&self.rotary_buf, self.rotary_write, dr, buf_mask)
                * (0.82 - 0.24 * rot_cos);
            self.rotary_write = (self.rotary_write + 1) & buf_mask;

            let out_l = driven * (1.0 - rotary_mix) + wet_l * rotary_mix;
            let out_r = driven * (1.0 - rotary_mix) + wet_r * rotary_mix;

            let g = self.gain_smooth.next_sample();
            let fl = sanitize_sample(self.tone_l.process(out_l) * g);
            let fr = sanitize_sample(self.tone_r.process(out_r) * g);
            peak_block = peak_block.max(fl.abs()).max(fr.abs());

            left[i] += fl;
            right[i] += fr;
        }

        if self.active_voice_count() > 0 {
            self.tail_energy = 1.0;
        } else {
            self.tail_energy = flush_denormal((self.tail_energy * 0.85).max(peak_block));
        }
    }
}

#[inline(always)]
fn read_linear_wrap(buf: &[f32], write_idx: usize, delay: f32, mask: usize) -> f32 {
    let d_int = delay as usize;
    let frac = delay - d_int as f32;
    let idx0 = write_idx.wrapping_sub(d_int) & mask;
    let idx1 = idx0.wrapping_sub(1) & mask;
    buf[idx0] + (buf[idx1] - buf[idx0]) * frac
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organ_renders_finite_audible_audio_and_decays_to_silence() {
        let mut organ = DrawbarOrgan::new(48_000.0);
        for (_, preset) in DrawbarOrganParams::presets() {
            organ.set_params(preset);
            organ.note_on(60, 0.85);
            organ.note_on(64, 0.80);
            organ.note_on(67, 0.80);
            let mut l = [0.0_f32; 256];
            let mut r = [0.0_f32; 256];
            let mut energy = 0.0_f32;
            for _ in 0..8 {
                l.fill(0.0);
                r.fill(0.0);
                organ.render_add(&mut l, &mut r);
                for (&sl, &sr) in l.iter().zip(r.iter()) {
                    assert!(sl.is_finite() && sr.is_finite());
                    energy += sl * sl + sr * sr;
                }
            }
            assert!(energy > 0.05, "organ preset produced silence");
            organ.all_notes_off();
            for _ in 0..60 {
                l.fill(0.0);
                r.fill(0.0);
                organ.render_add(&mut l, &mut r);
            }
        }
        assert_eq!(organ.active_voice_count(), 0);
    }
}
