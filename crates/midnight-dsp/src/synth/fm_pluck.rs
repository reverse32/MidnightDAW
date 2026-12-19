//! MidnightDAW FM / Karplus-Strong Hybrid Synthesizer.
//! Supports both 4-Operator FM synthesis (4 algorithms) and Karplus-Strong physical string modeling.

use core::f32::consts::TAU;

use crate::envelope::{AdsrCoeffs, AdsrEnvelope, AdsrParams};
use crate::filter::{FilterMode, ZdfSvf};
use crate::math::{
    db_to_linear, equal_power_pan, flush_denormal, midi_to_hz, sanitize_sample, soft_clip_tanh,
    SmoothedParam, XorShift32,
};

pub const MAX_FM_VOICES: usize = 12;
const KARPLUS_DELAY_LEN: usize = 2048;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HybridMode {
    #[default]
    Fm4Op,
    KarplusPluck,
}

impl HybridMode {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fm4Op => "4-Op FM",
            Self::KarplusPluck => "Karplus Pluck",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FmAlgorithm {
    /// 4 -> 3 -> 2 -> 1 (rich metallic bells, brass, bass)
    Serial,
    /// (4 -> 3) + (2 -> 1) (classic DX electric piano)
    #[default]
    ParallelPairs,
    /// (4 + 3 + 2) -> 1 (complex harmonic timbres)
    Fan,
    /// 4 + 3 + 2 + 1 (additive drawbar organ)
    Organ,
}

impl FmAlgorithm {
    pub const ALL: [Self; 4] = [Self::Serial, Self::ParallelPairs, Self::Fan, Self::Organ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Serial => "Serial (4->3->2->1)",
            Self::ParallelPairs => "Dual Pair (4->3)+(2->1)",
            Self::Fan => "Fan (4+3+2)->1",
            Self::Organ => "Additive Organ",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FmOperatorParams {
    pub ratio: f32,
    pub level: f32,
    pub mod_index: f32,
    pub env: AdsrParams,
}

impl Default for FmOperatorParams {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            level: 1.0,
            mod_index: 1.0,
            env: AdsrParams::new(0.002, 0.45, 0.25, 0.30),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KarplusParams {
    /// Pluck position along string `[0.05, 0.5]` (0.5 = warm center, 0.1 = bright bridge).
    pub pluck_position: f32,
    /// String high-frequency damping `[0.05, 0.99]`.
    pub brightness: f32,
    /// String sustain / energy retention `[0.5, 0.999]`.
    pub decay: f32,
    /// Pick hardness `[0.1, 1.0]` controlling initial burst low-pass.
    pub pick_hardness: f32,
    /// Acoustic body resonance mix `[0.0, 1.0]`.
    pub body_resonance: f32,
}

impl Default for KarplusParams {
    fn default() -> Self {
        Self {
            pluck_position: 0.24,
            brightness: 0.72,
            decay: 0.992,
            pick_hardness: 0.65,
            body_resonance: 0.30,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FmPluckParams {
    pub mode: HybridMode,
    pub algorithm: FmAlgorithm,
    pub op4_feedback: f32,
    pub ops: [FmOperatorParams; 4],
    pub karplus: KarplusParams,
    pub stereo_spread: f32,
    pub master_gain_db: f32,
}

impl Default for FmPluckParams {
    fn default() -> Self {
        Self::dx_epiano()
    }
}

impl FmPluckParams {
    pub fn dx_epiano() -> Self {
        Self {
            mode: HybridMode::Fm4Op,
            algorithm: FmAlgorithm::ParallelPairs,
            op4_feedback: 0.12,
            ops: [
                FmOperatorParams {
                    ratio: 1.0,
                    level: 0.95,
                    mod_index: 0.0,
                    env: AdsrParams::new(0.002, 1.20, 0.18, 0.45),
                },
                FmOperatorParams {
                    ratio: 1.0,
                    level: 0.85,
                    mod_index: 1.65,
                    env: AdsrParams::new(0.002, 0.55, 0.10, 0.30),
                },
                FmOperatorParams {
                    ratio: 1.0,
                    level: 0.35,
                    mod_index: 0.0,
                    env: AdsrParams::new(0.001, 0.22, 0.0, 0.18),
                },
                FmOperatorParams {
                    ratio: 14.0,
                    level: 0.80,
                    mod_index: 1.40,
                    env: AdsrParams::new(0.001, 0.08, 0.0, 0.08),
                },
            ],
            karplus: KarplusParams::default(),
            stereo_spread: 0.35,
            master_gain_db: -6.0,
        }
    }

    /// 11 handcrafted FM & Karplus-Strong physical modeling presets (incl. vintage/lo-fi keys).
    pub fn presets() -> Vec<(&'static str, Self)> {
        vec![
            ("DX Electric Piano", Self::dx_epiano()),
            (
                "Crystal FM Bell",
                Self {
                    mode: HybridMode::Fm4Op,
                    algorithm: FmAlgorithm::ParallelPairs,
                    op4_feedback: 0.05,
                    ops: [
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.9,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.001, 1.8, 0.0, 1.4),
                        },
                        FmOperatorParams {
                            ratio: 3.5,
                            level: 0.9,
                            mod_index: 2.4,
                            env: AdsrParams::new(0.001, 0.9, 0.0, 0.8),
                        },
                        FmOperatorParams {
                            ratio: 2.0,
                            level: 0.55,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.001, 1.4, 0.0, 1.0),
                        },
                        FmOperatorParams {
                            ratio: 7.0,
                            level: 0.7,
                            mod_index: 1.8,
                            env: AdsrParams::new(0.001, 0.35, 0.0, 0.3),
                        },
                    ],
                    stereo_spread: 0.55,
                    master_gain_db: -7.0,
                    ..Self::dx_epiano()
                },
            ),
            (
                "FM Slap Bass",
                Self {
                    mode: HybridMode::Fm4Op,
                    algorithm: FmAlgorithm::Serial,
                    op4_feedback: 0.35,
                    ops: [
                        FmOperatorParams {
                            ratio: 0.5,
                            level: 1.0,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.002, 0.42, 0.25, 0.12),
                        },
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.9,
                            mod_index: 2.2,
                            env: AdsrParams::new(0.002, 0.18, 0.15, 0.10),
                        },
                        FmOperatorParams {
                            ratio: 2.0,
                            level: 0.75,
                            mod_index: 1.4,
                            env: AdsrParams::new(0.001, 0.09, 0.05, 0.08),
                        },
                        FmOperatorParams {
                            ratio: 3.0,
                            level: 0.65,
                            mod_index: 1.1,
                            env: AdsrParams::new(0.001, 0.06, 0.0, 0.05),
                        },
                    ],
                    stereo_spread: 0.15,
                    master_gain_db: -5.5,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Warm Drawbar Organ",
                Self {
                    mode: HybridMode::Fm4Op,
                    algorithm: FmAlgorithm::Organ,
                    op4_feedback: 0.10,
                    ops: [
                        FmOperatorParams {
                            ratio: 0.5,
                            level: 0.65,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.008, 0.1, 0.95, 0.10),
                        },
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.85,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.008, 0.1, 0.95, 0.10),
                        },
                        FmOperatorParams {
                            ratio: 2.0,
                            level: 0.50,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.008, 0.1, 0.95, 0.10),
                        },
                        FmOperatorParams {
                            ratio: 3.0,
                            level: 0.35,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.008, 0.1, 0.90, 0.10),
                        },
                    ],
                    stereo_spread: 0.4,
                    master_gain_db: -8.0,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Nylon Acoustic Guitar",
                Self {
                    mode: HybridMode::KarplusPluck,
                    karplus: KarplusParams {
                        pluck_position: 0.22,
                        brightness: 0.62,
                        decay: 0.992,
                        pick_hardness: 0.55,
                        body_resonance: 0.42,
                    },
                    stereo_spread: 0.45,
                    master_gain_db: -4.0,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Concert Harp",
                Self {
                    mode: HybridMode::KarplusPluck,
                    karplus: KarplusParams {
                        pluck_position: 0.42,
                        brightness: 0.84,
                        decay: 0.995,
                        pick_hardness: 0.72,
                        body_resonance: 0.30,
                    },
                    stereo_spread: 0.65,
                    master_gain_db: -4.5,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Japanese Koto",
                Self {
                    mode: HybridMode::KarplusPluck,
                    karplus: KarplusParams {
                        pluck_position: 0.09,
                        brightness: 0.92,
                        decay: 0.985,
                        pick_hardness: 0.95,
                        body_resonance: 0.25,
                    },
                    stereo_spread: 0.50,
                    master_gain_db: -4.5,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Muted Pluck Bass",
                Self {
                    mode: HybridMode::KarplusPluck,
                    karplus: KarplusParams {
                        pluck_position: 0.30,
                        brightness: 0.36,
                        decay: 0.975,
                        pick_hardness: 0.40,
                        body_resonance: 0.35,
                    },
                    stereo_spread: 0.15,
                    master_gain_db: -3.5,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Warm Rhodes",
                Self {
                    mode: HybridMode::Fm4Op,
                    algorithm: FmAlgorithm::ParallelPairs,
                    op4_feedback: 0.08,
                    ops: [
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.95,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.004, 1.85, 0.22, 0.65),
                        },
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.72,
                            mod_index: 1.15,
                            env: AdsrParams::new(0.003, 0.65, 0.08, 0.35),
                        },
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.28,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.002, 0.30, 0.0, 0.22),
                        },
                        FmOperatorParams {
                            ratio: 7.0,
                            level: 0.55,
                            mod_index: 0.85,
                            env: AdsrParams::new(0.001, 0.11, 0.0, 0.09),
                        },
                    ],
                    stereo_spread: 0.42,
                    master_gain_db: -6.0,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Vintage Wurlitzer",
                Self {
                    mode: HybridMode::Fm4Op,
                    algorithm: FmAlgorithm::ParallelPairs,
                    op4_feedback: 0.22,
                    ops: [
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.92,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.003, 1.10, 0.26, 0.32),
                        },
                        FmOperatorParams {
                            ratio: 2.0,
                            level: 0.78,
                            mod_index: 1.35,
                            env: AdsrParams::new(0.002, 0.38, 0.12, 0.20),
                        },
                        FmOperatorParams {
                            ratio: 3.0,
                            level: 0.26,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.002, 0.22, 0.04, 0.14),
                        },
                        FmOperatorParams {
                            ratio: 6.0,
                            level: 0.52,
                            mod_index: 0.95,
                            env: AdsrParams::new(0.001, 0.07, 0.0, 0.06),
                        },
                    ],
                    stereo_spread: 0.30,
                    master_gain_db: -5.8,
                    ..Self::dx_epiano()
                },
            ),
            (
                "Lo-Fi Felt Piano",
                Self {
                    mode: HybridMode::Fm4Op,
                    algorithm: FmAlgorithm::ParallelPairs,
                    op4_feedback: 0.05,
                    ops: [
                        FmOperatorParams {
                            ratio: 1.0,
                            level: 0.96,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.009, 1.65, 0.16, 0.72),
                        },
                        FmOperatorParams {
                            ratio: 2.0,
                            level: 0.58,
                            mod_index: 0.72,
                            env: AdsrParams::new(0.008, 0.45, 0.05, 0.30),
                        },
                        FmOperatorParams {
                            ratio: 0.5,
                            level: 0.22,
                            mod_index: 0.0,
                            env: AdsrParams::new(0.010, 0.55, 0.04, 0.35),
                        },
                        FmOperatorParams {
                            ratio: 3.0,
                            level: 0.40,
                            mod_index: 0.48,
                            env: AdsrParams::new(0.003, 0.065, 0.0, 0.05),
                        },
                    ],
                    stereo_spread: 0.38,
                    master_gain_db: -5.5,
                    ..Self::dx_epiano()
                },
            ),
        ]
    }
}

#[derive(Clone, Debug)]
struct FmPluckVoice {
    active: bool,
    note: u8,
    velocity: f32,
    note_seq: u64,
    freq_hz: f32,
    phases: [f32; 4],
    op4_prev: f32,
    envs: [AdsrEnvelope; 4],
    // Karplus-Strong physical string state (fixed-size pre-allocated delay line)
    delay_buf: [f32; KARPLUS_DELAY_LEN],
    write_pos: usize,
    delay_samples: f32,
    lp_state: f32,
    ks_env: AdsrEnvelope,
    body_filter: ZdfSvf,
    energy_est: f32,
}

impl Default for FmPluckVoice {
    fn default() -> Self {
        let mut body_filter = ZdfSvf::new();
        body_filter.set_params(FilterMode::BandPass, 210.0, 0.45, 48_000.0);
        Self {
            active: false,
            note: 0,
            velocity: 0.0,
            note_seq: 0,
            freq_hz: 440.0,
            phases: [0.0; 4],
            op4_prev: 0.0,
            envs: core::array::from_fn(|_| AdsrEnvelope::new()),
            delay_buf: [0.0; KARPLUS_DELAY_LEN],
            write_pos: 0,
            delay_samples: 100.0,
            lp_state: 0.0,
            ks_env: AdsrEnvelope::new(),
            body_filter,
            energy_est: 0.0,
        }
    }
}

/// 12-voice zero-runtime-allocation FM + Karplus-Strong hybrid synthesizer.
#[derive(Clone, Debug)]
pub struct FmPluckSynth {
    sample_rate: f32,
    params: FmPluckParams,
    /// Pre-allocated once in `new()` with exact `MAX_FM_VOICES` capacity to keep stack frames tiny.
    voices: Vec<FmPluckVoice>,
    rng: XorShift32,
    note_counter: u64,
    gain_smooth: SmoothedParam,
}

impl FmPluckSynth {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let params = FmPluckParams::default();
        let gain_lin = db_to_linear(params.master_gain_db);
        let mut voices = Vec::with_capacity(MAX_FM_VOICES);
        for _ in 0..MAX_FM_VOICES {
            voices.push(FmPluckVoice::default());
        }
        Self {
            sample_rate: sr,
            params,
            voices,
            rng: XorShift32::new(0x7F4A_7C15),
            note_counter: 0,
            gain_smooth: SmoothedParam::new(gain_lin, 8.0, sr),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.gain_smooth.set_time(8.0, self.sample_rate);
    }

    pub fn params(&self) -> &FmPluckParams {
        &self.params
    }

    pub fn set_params(&mut self, params: FmPluckParams) {
        self.gain_smooth
            .set_target(db_to_linear(params.master_gain_db));
        self.params = params;
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            v.phases = [0.0; 4];
            v.op4_prev = 0.0;
            v.delay_buf.fill(0.0);
            v.lp_state = 0.0;
            v.energy_est = 0.0;
            v.ks_env.reset();
            for e in &mut v.envs {
                e.reset();
            }
        }
        self.gain_smooth
            .reset(db_to_linear(self.params.master_gain_db));
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.01, 1.0);
        self.note_counter = self.note_counter.wrapping_add(1);
        let seq = self.note_counter;
        let freq_hz = midi_to_hz(note as f32).clamp(24.0, self.sample_rate * 0.4);

        let mut chosen = self.voices.iter().position(|v| !v.active);
        if chosen.is_none() {
            chosen = self
                .voices
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| v.note_seq)
                .map(|(idx, _)| idx);
        }
        let idx = chosen.unwrap_or(0);
        let v = &mut self.voices[idx];
        v.active = true;
        v.note = note;
        v.velocity = vel;
        v.note_seq = seq;
        v.freq_hz = freq_hz;
        v.phases = [0.0; 4];
        v.op4_prev = 0.0;
        for e in &mut v.envs {
            e.reset();
            e.note_on();
        }

        // Initialize Karplus-Strong delay buffer with pluck-position comb-filtered burst.
        let delay_samples = (self.sample_rate / freq_hz).clamp(2.5, (KARPLUS_DELAY_LEN - 4) as f32);
        v.delay_samples = delay_samples;
        v.lp_state = 0.0;
        v.delay_buf.fill(0.0);

        let period = (delay_samples.ceil() as usize).clamp(2, KARPLUS_DELAY_LEN - 2);
        v.write_pos = period % KARPLUS_DELAY_LEN;
        let pick_lp = self.params.karplus.pick_hardness.clamp(0.05, 1.0);
        let pluck_offset = ((self.params.karplus.pluck_position.clamp(0.05, 0.5) * period as f32)
            .round() as usize)
            .clamp(1, period.saturating_sub(1).max(1));

        let mut burst = [0.0_f32; KARPLUS_DELAY_LEN];
        let mut lp = 0.0_f32;
        for slot in &mut burst[..period] {
            let n = self.rng.next_bipolar() * vel;
            lp += (n - lp) * pick_lp;
            *slot = lp;
        }
        // Comb filter simulates plucking point along the physical string.
        for i in 0..period {
            let delayed = if i >= pluck_offset {
                burst[i - pluck_offset]
            } else {
                0.0
            };
            v.delay_buf[i] = burst[i] - 0.85 * delayed;
        }
        v.body_filter
            .set_params(FilterMode::BandPass, 210.0, 0.45, self.sample_rate);
        v.body_filter.reset();
        v.ks_env.reset();
        v.ks_env.note_on();
        v.energy_est = 1.0;
    }

    pub fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.note == note {
                for e in &mut v.envs {
                    e.note_off();
                }
                v.ks_env.note_off();
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                for e in &mut v.envs {
                    e.force_release();
                }
                v.ks_env.force_release();
            }
        }
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        if len == 0 {
            return;
        }
        let sr = self.sample_rate;
        let mode = self.params.mode;
        let alg = self.params.algorithm;
        let spread = self.params.stereo_spread.clamp(0.0, 1.0);
        let fb_amt = self.params.op4_feedback.clamp(0.0, 1.0) * 1.6;
        let ks_gate_coeffs = AdsrCoeffs::from_params(&AdsrParams::new(0.0005, 0.01, 1.0, 0.16), sr);
        let op_coeffs = [
            AdsrCoeffs::from_params(&self.params.ops[0].env, sr),
            AdsrCoeffs::from_params(&self.params.ops[1].env, sr),
            AdsrCoeffs::from_params(&self.params.ops[2].env, sr),
            AdsrCoeffs::from_params(&self.params.ops[3].env, sr),
        ];

        // Precompute per-voice stereo pan & FM operator phase steps once per block.
        let inv_sr = 1.0 / sr;
        let ratios = [
            self.params.ops[0].ratio.max(0.1) * inv_sr,
            self.params.ops[1].ratio.max(0.1) * inv_sr,
            self.params.ops[2].ratio.max(0.1) * inv_sr,
            self.params.ops[3].ratio.max(0.1) * inv_sr,
        ];
        let mut voice_pan_l = [0.707_f32; MAX_FM_VOICES];
        let mut voice_pan_r = [0.707_f32; MAX_FM_VOICES];
        let mut voice_dt = [[0.0_f32; 4]; MAX_FM_VOICES];
        for (vi, v) in self.voices.iter().enumerate() {
            if v.active {
                let pan = ((v.note as f32 - 60.0) / 24.0).clamp(-1.0, 1.0) * spread;
                let (pl, pr) = equal_power_pan(pan);
                voice_pan_l[vi] = pl;
                voice_pan_r[vi] = pr;
                voice_dt[vi] = [
                    (v.freq_hz * ratios[0]).clamp(0.0, 0.45),
                    (v.freq_hz * ratios[1]).clamp(0.0, 0.45),
                    (v.freq_hz * ratios[2]).clamp(0.0, 0.45),
                    (v.freq_hz * ratios[3]).clamp(0.0, 0.45),
                ];
            }
        }

        for i in 0..len {
            let master_gain = self.gain_smooth.next_sample();
            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;

            for (vi, v) in self.voices.iter_mut().enumerate() {
                if !v.active {
                    continue;
                }

                let pl = voice_pan_l[vi];
                let pr = voice_pan_r[vi];

                match mode {
                    HybridMode::Fm4Op => {
                        let mut env_vals = [0.0_f32; 4];
                        let mut any_active = false;
                        for op_idx in 0..4 {
                            env_vals[op_idx] = v.envs[op_idx].next_cached(&op_coeffs[op_idx]);
                            if v.envs[op_idx].is_active() {
                                any_active = true;
                            }
                        }
                        if !any_active {
                            v.active = false;
                            continue;
                        }

                        // Compute Op 4 with self-feedback
                        let dts = voice_dt[vi];
                        let s4 = (v.phases[3] * TAU + v.op4_prev * fb_amt).sin()
                            * env_vals[3]
                            * self.params.ops[3].level;
                        v.op4_prev = flush_denormal(s4);
                        let mut np3 = v.phases[3] + dts[3];
                        if np3 >= 1.0 {
                            np3 -= 1.0;
                        }
                        v.phases[3] = np3;

                        let out = match alg {
                            FmAlgorithm::Serial => {
                                let m4 = s4 * self.params.ops[3].mod_index * 2.5;
                                let s3 = (v.phases[2] * TAU + m4).sin()
                                    * env_vals[2]
                                    * self.params.ops[2].level;
                                let m3 = s3 * self.params.ops[2].mod_index * 2.5;
                                let s2 = (v.phases[1] * TAU + m3).sin()
                                    * env_vals[1]
                                    * self.params.ops[1].level;
                                let m2 = s2 * self.params.ops[1].mod_index * 2.5;
                                (v.phases[0] * TAU + m2).sin()
                                    * env_vals[0]
                                    * self.params.ops[0].level
                            }
                            FmAlgorithm::ParallelPairs => {
                                let m4 = s4 * self.params.ops[3].mod_index * 2.5;
                                let s3 = (v.phases[2] * TAU + m4).sin()
                                    * env_vals[2]
                                    * self.params.ops[2].level;
                                let m2 = (v.phases[1] * TAU).sin()
                                    * env_vals[1]
                                    * self.params.ops[1].level
                                    * self.params.ops[1].mod_index
                                    * 2.5;
                                let s1 = (v.phases[0] * TAU + m2).sin()
                                    * env_vals[0]
                                    * self.params.ops[0].level;
                                0.65 * (s1 + s3)
                            }
                            FmAlgorithm::Fan => {
                                let s3 = (v.phases[2] * TAU).sin()
                                    * env_vals[2]
                                    * self.params.ops[2].level;
                                let s2 = (v.phases[1] * TAU).sin()
                                    * env_vals[1]
                                    * self.params.ops[1].level;
                                let mod_sum = s4 * self.params.ops[3].mod_index
                                    + s3 * self.params.ops[2].mod_index
                                    + s2 * self.params.ops[1].mod_index;
                                (v.phases[0] * TAU + mod_sum * 2.0).sin()
                                    * env_vals[0]
                                    * self.params.ops[0].level
                            }
                            FmAlgorithm::Organ => {
                                let s3 = (v.phases[2] * TAU).sin()
                                    * env_vals[2]
                                    * self.params.ops[2].level;
                                let s2 = (v.phases[1] * TAU).sin()
                                    * env_vals[1]
                                    * self.params.ops[1].level;
                                let s1 = (v.phases[0] * TAU).sin()
                                    * env_vals[0]
                                    * self.params.ops[0].level;
                                0.35 * (s1 + s2 + s3 + s4)
                            }
                        };

                        for op_i in 0..3 {
                            let mut np = v.phases[op_i] + dts[op_i];
                            if np >= 1.0 {
                                np -= 1.0;
                            }
                            v.phases[op_i] = np;
                        }

                        let voice_out = out * v.velocity;
                        sum_l += voice_out * pl;
                        sum_r += voice_out * pr;
                    }
                    HybridMode::KarplusPluck => {
                        let gate = v.ks_env.next_cached(&ks_gate_coeffs);
                        if !v.ks_env.is_active() || v.energy_est < 1.0e-5 {
                            v.active = false;
                            continue;
                        }

                        // Fractional delay read with linear interpolation
                        let d_floor = v.delay_samples.floor() as usize;
                        let frac = v.delay_samples - d_floor as f32;
                        let r0 = (v.write_pos + KARPLUS_DELAY_LEN - d_floor) % KARPLUS_DELAY_LEN;
                        let r1 = (r0 + KARPLUS_DELAY_LEN - 1) % KARPLUS_DELAY_LEN;
                        let delayed = v.delay_buf[r0] * (1.0 - frac) + v.delay_buf[r1] * frac;

                        // String damping low-pass filter
                        let damp = self.params.karplus.brightness.clamp(0.05, 0.99);
                        v.lp_state = flush_denormal(v.lp_state + (delayed - v.lp_state) * damp);

                        // Scale feedback per frequency so high strings decay naturally
                        let base_decay = self.params.karplus.decay.clamp(0.80, 0.999);
                        let loop_gain = base_decay.powf((v.delay_samples / 120.0).clamp(0.35, 2.0));
                        let next_sample = flush_denormal(v.lp_state * loop_gain);

                        v.delay_buf[v.write_pos] = next_sample;
                        v.write_pos = (v.write_pos + 1) % KARPLUS_DELAY_LEN;
                        v.energy_est =
                            flush_denormal(v.energy_est * 0.999 + next_sample.abs() * 0.05);

                        let body = v.body_filter.process(next_sample);
                        let voice_out = (next_sample
                            + body * self.params.karplus.body_resonance.clamp(0.0, 1.0))
                            * gate;
                        sum_l += voice_out * pl;
                        sum_r += voice_out * pr;
                    }
                }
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
    fn all_8_fm_and_karplus_presets_render_cleanly() {
        let presets = FmPluckParams::presets();
        assert!(presets.len() >= 8);
        for (name, params) in presets {
            let mut synth = FmPluckSynth::new(48_000.0);
            synth.set_params(params);
            synth.note_on(60, 0.9);
            let mut l = vec![0.0_f32; 4800];
            let mut r = vec![0.0_f32; 4800];
            synth.render_add(&mut l, &mut r);

            let energy: f32 = l.iter().zip(r.iter()).map(|(a, b)| a * a + b * b).sum();
            assert!(
                l.iter().chain(r.iter()).all(|s| s.is_finite()),
                "NaN in preset {name}"
            );
            assert!(energy > 0.01, "preset {name} produced silence: {energy}");

            synth.note_off(60);
            for _ in 0..80 {
                l.fill(0.0);
                r.fill(0.0);
                synth.render_add(&mut l, &mut r);
            }
            assert_eq!(
                synth.active_voice_count(),
                0,
                "preset {name} did not finish releasing"
            );
        }
    }
}
