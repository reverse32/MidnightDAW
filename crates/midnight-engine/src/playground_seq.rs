//! Zero-allocation 7-pattern riff sequencer and lightweight backing drum synthesizer
//! for MidnightDAW's Synth Lab.

use core::f32::consts::TAU;

use midnight_dsp::math::{flush_denormal, soft_clip_tanh, XorShift32};
use midnight_dsp::synth::InstrumentEngine;
use midnight_model::MidiNote;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlaygroundSequenceKind {
    #[default]
    MidnightPulseDrums,
    NeonBasslineDrums,
    LoFiChillDrums,
    LiquidArp,
    DuskChords,
    PolyrhythmSeven,
    DrivingOctaves,
    DrumGroove,
}

impl PlaygroundSequenceKind {
    pub const ALL: [Self; 8] = [
        Self::MidnightPulseDrums,
        Self::NeonBasslineDrums,
        Self::LoFiChillDrums,
        Self::LiquidArp,
        Self::DuskChords,
        Self::PolyrhythmSeven,
        Self::DrivingOctaves,
        Self::DrumGroove,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::MidnightPulseDrums => "Midnight Pulse (Drums)",
            Self::NeonBasslineDrums => "Neon Bassline (Drums)",
            Self::LoFiChillDrums => "Lo-Fi Chill (Drums)",
            Self::LiquidArp => "Liquid Arp",
            Self::DuskChords => "Dusk Chords",
            Self::PolyrhythmSeven => "Polyrhythm 7/8",
            Self::DrivingOctaves => "Driving Octaves",
            Self::DrumGroove => "Drum Kit Groove",
        }
    }

    pub const fn bpm(self) -> f32 {
        match self {
            Self::MidnightPulseDrums => 118.0,
            Self::NeonBasslineDrums => 122.0,
            Self::LoFiChillDrums => 86.0,
            Self::LiquidArp => 120.0,
            Self::DuskChords => 98.0,
            Self::PolyrhythmSeven => 126.0,
            Self::DrivingOctaves => 128.0,
            Self::DrumGroove => 116.0,
        }
    }

    pub const fn length_beats(self) -> f64 {
        match self {
            Self::MidnightPulseDrums => 8.0,
            Self::NeonBasslineDrums => 8.0,
            Self::LoFiChillDrums => 8.0,
            Self::LiquidArp => 8.0,
            Self::DuskChords => 8.0,
            Self::PolyrhythmSeven => 7.0,
            Self::DrivingOctaves => 4.0,
            Self::DrumGroove => 8.0,
        }
    }

    pub const fn has_drums(self) -> bool {
        matches!(
            self,
            Self::MidnightPulseDrums | Self::NeonBasslineDrums | Self::LoFiChillDrums
        )
    }

    const fn notes(self) -> &'static [SeqNote] {
        match self {
            Self::MidnightPulseDrums => NOTES_MIDNIGHT_PULSE,
            Self::NeonBasslineDrums => NOTES_NEON_BASSLINE,
            Self::LoFiChillDrums => NOTES_LOFI_CHILL,
            Self::LiquidArp => NOTES_LIQUID_ARP,
            Self::DuskChords => NOTES_DUSK_CHORDS,
            Self::PolyrhythmSeven => NOTES_POLYRHYTHM_SEVEN,
            Self::DrivingOctaves => NOTES_DRIVING_OCTAVES,
            Self::DrumGroove => NOTES_DRUM_GROOVE,
        }
    }

    const fn drums(self) -> &'static [SeqDrumHit] {
        match self {
            Self::MidnightPulseDrums => DRUMS_PULSE,
            Self::NeonBasslineDrums => DRUMS_FOUR_FLOOR,
            Self::LoFiChillDrums => DRUMS_LOFI,
            _ => &[],
        }
    }

    /// Convert this pattern into `MidiNote`s for exporting into a MidnightDAW arrangement track.
    pub fn to_midi_notes(self, id_start: u64) -> (f64, Vec<MidiNote>) {
        let notes = self
            .notes()
            .iter()
            .enumerate()
            .map(|(i, n)| MidiNote {
                id: id_start + i as u64,
                pitch: n.pitch,
                start_beat: n.start,
                duration_beats: n.dur,
                velocity: n.vel,
            })
            .collect();
        (self.length_beats(), notes)
    }
}

#[derive(Clone, Copy)]
struct SeqNote {
    pitch: u8,
    start: f64,
    dur: f64,
    vel: f32,
}

#[derive(Clone, Copy)]
enum BackingDrumKind {
    Kick,
    Snare,
    Hat,
}

#[derive(Clone, Copy)]
struct SeqDrumHit {
    kind: BackingDrumKind,
    beat: f64,
    vel: f32,
}

const fn sn(pitch: u8, start: f64, dur: f64, vel: f32) -> SeqNote {
    SeqNote {
        pitch,
        start,
        dur,
        vel,
    }
}

const fn dh(kind: BackingDrumKind, beat: f64, vel: f32) -> SeqDrumHit {
    SeqDrumHit { kind, beat, vel }
}

// 8. Drum Kit Groove (GM MIDI drum pitches: 36=Kick, 38=Snare, 42=CHat, 46=OHat, 39=Clap, 45=Tom, 49=Crash)
const NOTES_DRUM_GROOVE: &[SeqNote] = &[
    sn(36, 0.0, 0.2, 0.96),
    sn(49, 0.0, 0.4, 0.72),
    sn(42, 0.0, 0.15, 0.60),
    sn(42, 0.5, 0.15, 0.46),
    sn(38, 1.0, 0.2, 0.90),
    sn(39, 1.0, 0.2, 0.52),
    sn(42, 1.0, 0.15, 0.58),
    sn(42, 1.5, 0.15, 0.48),
    sn(36, 2.0, 0.2, 0.92),
    sn(42, 2.0, 0.15, 0.55),
    sn(36, 2.5, 0.2, 0.76),
    sn(46, 2.75, 0.2, 0.62),
    sn(38, 3.0, 0.2, 0.90),
    sn(42, 3.5, 0.15, 0.48),
    sn(36, 4.0, 0.2, 0.95),
    sn(42, 4.0, 0.15, 0.58),
    sn(42, 4.5, 0.15, 0.46),
    sn(38, 5.0, 0.2, 0.92),
    sn(39, 5.0, 0.2, 0.55),
    sn(42, 5.5, 0.15, 0.50),
    sn(36, 6.0, 0.2, 0.90),
    sn(45, 6.5, 0.2, 0.78),
    sn(38, 7.0, 0.2, 0.94),
    sn(45, 7.5, 0.2, 0.74),
    sn(38, 7.75, 0.15, 0.70),
];

// 1. Midnight Pulse (A minor syncopated synthwave groove, 8 beats)
const NOTES_MIDNIGHT_PULSE: &[SeqNote] = &[
    sn(57, 0.0, 0.38, 0.88),
    sn(64, 0.75, 0.40, 0.80),
    sn(60, 1.5, 0.40, 0.84),
    sn(67, 2.25, 0.45, 0.90),
    sn(64, 3.0, 0.45, 0.82),
    sn(57, 4.0, 0.38, 0.88),
    sn(65, 4.75, 0.40, 0.84),
    sn(60, 5.5, 0.40, 0.82),
    sn(69, 6.25, 0.45, 0.92),
    sn(67, 7.0, 0.65, 0.86),
];

// 2. Neon Bassline (Am -> F -> C -> G driving 8ths, 8 beats)
const NOTES_NEON_BASSLINE: &[SeqNote] = &[
    sn(45, 0.0, 0.36, 0.92),
    sn(45, 0.5, 0.32, 0.72),
    sn(57, 1.0, 0.32, 0.84),
    sn(45, 1.5, 0.32, 0.76),
    sn(41, 2.0, 0.36, 0.92),
    sn(41, 2.5, 0.32, 0.72),
    sn(53, 3.0, 0.32, 0.84),
    sn(41, 3.5, 0.32, 0.76),
    sn(48, 4.0, 0.36, 0.92),
    sn(48, 4.5, 0.32, 0.72),
    sn(60, 5.0, 0.32, 0.84),
    sn(48, 5.5, 0.32, 0.76),
    sn(43, 6.0, 0.36, 0.92),
    sn(43, 6.5, 0.32, 0.74),
    sn(55, 7.0, 0.32, 0.86),
    sn(59, 7.5, 0.32, 0.80),
];

// 3. Lo-Fi Chill (Fm9 -> Bb13 lyrical Rhodes-style phrase, 8 beats)
const NOTES_LOFI_CHILL: &[SeqNote] = &[
    sn(53, 0.0, 1.75, 0.78),
    sn(60, 0.0, 1.75, 0.74),
    sn(63, 0.0, 1.75, 0.72),
    sn(67, 0.0, 1.75, 0.70),
    sn(68, 2.0, 0.75, 0.82),
    sn(67, 2.85, 0.85, 0.76),
    sn(58, 4.0, 1.75, 0.78),
    sn(62, 4.0, 1.75, 0.74),
    sn(65, 4.0, 1.75, 0.72),
    sn(67, 4.0, 1.75, 0.70),
    sn(63, 6.25, 0.65, 0.78),
    sn(60, 7.0, 0.80, 0.74),
];

// 4. Liquid Arp (16th-note Dm9 / Am7 cascade, 8 beats)
const NOTES_LIQUID_ARP: &[SeqNote] = &[
    sn(50, 0.0, 0.22, 0.88),
    sn(57, 0.25, 0.22, 0.74),
    sn(60, 0.5, 0.22, 0.80),
    sn(64, 0.75, 0.22, 0.86),
    sn(69, 1.0, 0.22, 0.90),
    sn(64, 1.25, 0.22, 0.78),
    sn(60, 1.5, 0.22, 0.74),
    sn(57, 1.75, 0.22, 0.70),
    sn(53, 2.0, 0.22, 0.88),
    sn(60, 2.25, 0.22, 0.76),
    sn(64, 2.5, 0.22, 0.82),
    sn(69, 2.75, 0.22, 0.88),
    sn(72, 3.0, 0.22, 0.92),
    sn(69, 3.25, 0.22, 0.80),
    sn(64, 3.5, 0.22, 0.76),
    sn(60, 3.75, 0.22, 0.72),
    sn(48, 4.0, 0.22, 0.88),
    sn(55, 4.25, 0.22, 0.75),
    sn(60, 4.5, 0.22, 0.82),
    sn(64, 4.75, 0.22, 0.86),
    sn(67, 5.0, 0.22, 0.90),
    sn(64, 5.25, 0.22, 0.78),
    sn(60, 5.5, 0.22, 0.74),
    sn(55, 5.75, 0.22, 0.70),
    sn(45, 6.0, 0.22, 0.88),
    sn(52, 6.25, 0.22, 0.76),
    sn(57, 6.5, 0.22, 0.82),
    sn(60, 6.75, 0.22, 0.86),
    sn(64, 7.0, 0.22, 0.92),
    sn(60, 7.25, 0.22, 0.80),
    sn(57, 7.5, 0.22, 0.76),
    sn(52, 7.75, 0.22, 0.72),
];

// 5. Dusk Chords (Warm 4-bar minor7/maj7 pads, 8 beats)
const NOTES_DUSK_CHORDS: &[SeqNote] = &[
    sn(57, 0.0, 3.6, 0.80),
    sn(60, 0.0, 3.6, 0.76),
    sn(64, 0.0, 3.6, 0.76),
    sn(67, 0.0, 3.6, 0.72),
    sn(53, 4.0, 1.8, 0.82),
    sn(57, 4.0, 1.8, 0.76),
    sn(60, 4.0, 1.8, 0.76),
    sn(64, 4.0, 1.8, 0.74),
    sn(55, 6.0, 1.8, 0.82),
    sn(59, 6.0, 1.8, 0.76),
    sn(62, 6.0, 1.8, 0.76),
    sn(67, 6.0, 1.8, 0.74),
];

// 6. Polyrhythm 7/8 (7-beat asymmetric motif)
const NOTES_POLYRHYTHM_SEVEN: &[SeqNote] = &[
    sn(57, 0.0, 0.40, 0.90),
    sn(64, 0.5, 0.35, 0.78),
    sn(60, 1.0, 0.40, 0.84),
    sn(67, 1.5, 0.35, 0.88),
    sn(64, 2.0, 0.40, 0.82),
    sn(62, 2.5, 0.35, 0.76),
    sn(57, 3.0, 0.40, 0.90),
    sn(65, 3.5, 0.35, 0.84),
    sn(64, 4.0, 0.40, 0.86),
    sn(60, 4.5, 0.35, 0.78),
    sn(69, 5.0, 0.40, 0.92),
    sn(67, 5.5, 0.35, 0.84),
    sn(64, 6.0, 0.38, 0.82),
    sn(62, 6.5, 0.38, 0.78),
];

// 7. Driving Octaves (1-bar 16th-note trance/electro octave bounce, 4 beats)
const NOTES_DRIVING_OCTAVES: &[SeqNote] = &[
    sn(45, 0.0, 0.20, 0.92),
    sn(57, 0.25, 0.20, 0.80),
    sn(45, 0.5, 0.20, 0.88),
    sn(57, 0.75, 0.20, 0.82),
    sn(45, 1.0, 0.20, 0.92),
    sn(57, 1.25, 0.20, 0.80),
    sn(48, 1.5, 0.20, 0.88),
    sn(60, 1.75, 0.20, 0.84),
    sn(45, 2.0, 0.20, 0.92),
    sn(57, 2.25, 0.20, 0.80),
    sn(45, 2.5, 0.20, 0.88),
    sn(57, 2.75, 0.20, 0.82),
    sn(43, 3.0, 0.20, 0.92),
    sn(55, 3.25, 0.20, 0.82),
    sn(50, 3.5, 0.20, 0.88),
    sn(62, 3.75, 0.20, 0.86),
];

const DRUMS_FOUR_FLOOR: &[SeqDrumHit] = &[
    dh(BackingDrumKind::Kick, 0.0, 0.90),
    dh(BackingDrumKind::Hat, 0.5, 0.50),
    dh(BackingDrumKind::Kick, 1.0, 0.86),
    dh(BackingDrumKind::Snare, 1.0, 0.75),
    dh(BackingDrumKind::Hat, 1.5, 0.52),
    dh(BackingDrumKind::Kick, 2.0, 0.90),
    dh(BackingDrumKind::Hat, 2.5, 0.50),
    dh(BackingDrumKind::Kick, 3.0, 0.86),
    dh(BackingDrumKind::Snare, 3.0, 0.76),
    dh(BackingDrumKind::Hat, 3.5, 0.56),
    dh(BackingDrumKind::Kick, 4.0, 0.90),
    dh(BackingDrumKind::Hat, 4.5, 0.50),
    dh(BackingDrumKind::Kick, 5.0, 0.86),
    dh(BackingDrumKind::Snare, 5.0, 0.75),
    dh(BackingDrumKind::Hat, 5.5, 0.52),
    dh(BackingDrumKind::Kick, 6.0, 0.90),
    dh(BackingDrumKind::Hat, 6.5, 0.50),
    dh(BackingDrumKind::Kick, 7.0, 0.86),
    dh(BackingDrumKind::Snare, 7.0, 0.78),
    dh(BackingDrumKind::Hat, 7.5, 0.58),
];

const DRUMS_PULSE: &[SeqDrumHit] = &[
    dh(BackingDrumKind::Kick, 0.0, 0.92),
    dh(BackingDrumKind::Hat, 0.5, 0.44),
    dh(BackingDrumKind::Snare, 1.0, 0.74),
    dh(BackingDrumKind::Hat, 1.5, 0.46),
    dh(BackingDrumKind::Kick, 2.0, 0.84),
    dh(BackingDrumKind::Kick, 2.75, 0.68),
    dh(BackingDrumKind::Snare, 3.0, 0.74),
    dh(BackingDrumKind::Hat, 3.5, 0.48),
    dh(BackingDrumKind::Kick, 4.0, 0.92),
    dh(BackingDrumKind::Hat, 4.5, 0.44),
    dh(BackingDrumKind::Snare, 5.0, 0.74),
    dh(BackingDrumKind::Hat, 5.5, 0.46),
    dh(BackingDrumKind::Kick, 6.0, 0.84),
    dh(BackingDrumKind::Kick, 6.5, 0.66),
    dh(BackingDrumKind::Snare, 7.0, 0.76),
    dh(BackingDrumKind::Hat, 7.5, 0.52),
];

const DRUMS_LOFI: &[SeqDrumHit] = &[
    dh(BackingDrumKind::Kick, 0.0, 0.86),
    dh(BackingDrumKind::Hat, 0.54, 0.42),
    dh(BackingDrumKind::Snare, 1.0, 0.72),
    dh(BackingDrumKind::Hat, 1.54, 0.40),
    dh(BackingDrumKind::Kick, 2.25, 0.72),
    dh(BackingDrumKind::Snare, 3.0, 0.72),
    dh(BackingDrumKind::Hat, 3.54, 0.44),
    dh(BackingDrumKind::Kick, 4.0, 0.86),
    dh(BackingDrumKind::Hat, 4.54, 0.42),
    dh(BackingDrumKind::Snare, 5.0, 0.72),
    dh(BackingDrumKind::Kick, 5.75, 0.68),
    dh(BackingDrumKind::Kick, 6.5, 0.76),
    dh(BackingDrumKind::Snare, 7.0, 0.74),
    dh(BackingDrumKind::Hat, 7.54, 0.46),
];

#[derive(Clone, Debug, Default)]
struct BackingDrums {
    kick_env: f32,
    kick_phase: f32,
    kick_pitch_env: f32,
    snare_env: f32,
    snare_tone_phase: f32,
    hat_env: f32,
    hat_hp_prev: f32,
    rng: XorShift32,
}

impl BackingDrums {
    fn trigger(&mut self, kind: BackingDrumKind, vel: f32) {
        let v = vel.clamp(0.1, 1.0);
        match kind {
            BackingDrumKind::Kick => {
                self.kick_env = v * 0.55;
                self.kick_pitch_env = 1.0;
                self.kick_phase = 0.0;
            }
            BackingDrumKind::Snare => {
                self.snare_env = v * 0.35;
                self.snare_tone_phase = 0.0;
            }
            BackingDrumKind::Hat => {
                self.hat_env = v * 0.22;
            }
        }
    }

    fn render_add(&mut self, left: &mut [f32], right: &mut [f32], sr: f32) {
        if self.kick_env < 1e-4 && self.snare_env < 1e-4 && self.hat_env < 1e-4 {
            return;
        }
        let k_decay = (-1.0 / (0.14 * sr)).exp();
        let kp_decay = (-1.0 / (0.025 * sr)).exp();
        let s_decay = (-1.0 / (0.085 * sr)).exp();
        let h_decay = (-1.0 / (0.035 * sr)).exp();

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut sum = 0.0_f32;
            if self.kick_env >= 1e-4 {
                let freq = 48.0 + self.kick_pitch_env * 135.0;
                self.kick_phase = (self.kick_phase + freq / sr).fract();
                sum += (self.kick_phase * TAU).sin() * self.kick_env;
                self.kick_env = flush_denormal(self.kick_env * k_decay);
                self.kick_pitch_env = flush_denormal(self.kick_pitch_env * kp_decay);
            }
            if self.snare_env >= 1e-4 {
                self.snare_tone_phase = (self.snare_tone_phase + 185.0 / sr).fract();
                let body = (self.snare_tone_phase * TAU).sin() * 0.35;
                let noise = self.rng.next_bipolar() * 0.65;
                sum += (body + noise) * self.snare_env;
                self.snare_env = flush_denormal(self.snare_env * s_decay);
            }
            if self.hat_env >= 1e-4 {
                let n = self.rng.next_bipolar();
                let hp = n - self.hat_hp_prev * 0.85;
                self.hat_hp_prev = n;
                sum += hp * self.hat_env;
                self.hat_env = flush_denormal(self.hat_env * h_decay);
            }
            let s = soft_clip_tanh(sum);
            *l += s;
            *r += s;
        }
    }
}

/// Zero-allocation built-in sequencer driving any [`InstrumentEngine`].
#[derive(Clone, Debug)]
pub struct PlaygroundSequencer {
    kind: PlaygroundSequenceKind,
    playing: bool,
    playhead_beats: f64,
    active_notes: [bool; 128],
    drums: BackingDrums,
}

impl Default for PlaygroundSequencer {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaygroundSequencer {
    pub fn new() -> Self {
        Self {
            kind: PlaygroundSequenceKind::default(),
            playing: false,
            playhead_beats: 0.0,
            active_notes: [false; 128],
            drums: BackingDrums::default(),
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn kind(&self) -> PlaygroundSequenceKind {
        self.kind
    }

    pub fn progress(&self) -> f32 {
        let len = self.kind.length_beats().max(1.0);
        ((self.playhead_beats % len) / len) as f32
    }

    pub fn configure(
        &mut self,
        kind: PlaygroundSequenceKind,
        playing: bool,
        synth: &mut InstrumentEngine,
    ) {
        if self.kind != kind {
            self.release_active_notes(synth);
            self.kind = kind;
            self.playhead_beats = 0.0;
        }
        if !playing && self.playing {
            self.release_active_notes(synth);
            self.playhead_beats = 0.0;
        }
        self.playing = playing;
    }

    fn release_active_notes(&mut self, synth: &mut InstrumentEngine) {
        for (note, active) in self.active_notes.iter_mut().enumerate() {
            if *active {
                synth.note_off(note as u8);
                *active = false;
            }
        }
    }

    /// Schedule sequence notes & backing drums for this block (zero allocations).
    pub fn process_block(
        &mut self,
        synth: &mut InstrumentEngine,
        out_l: &mut [f32],
        out_r: &mut [f32],
        sample_rate: f32,
    ) -> f32 {
        if !self.playing {
            return self.progress();
        }
        let frames = out_l.len().min(out_r.len());
        if frames == 0 {
            return self.progress();
        }
        let sr = sample_rate.max(8_000.0);
        let bpm = self.kind.bpm();
        let len = self.kind.length_beats().max(1.0);
        let block_beats = (frames as f64 * bpm as f64) / (60.0 * sr as f64);

        let b0 = self.playhead_beats;
        let b1 = b0 + block_beats;
        if b1 <= len {
            self.schedule_window(b0, b1, synth);
            self.playhead_beats = if b1 >= len { b1 - len } else { b1 };
        } else {
            self.schedule_window(b0, len, synth);
            self.release_active_notes(synth);
            let wrap_end = (b1 - len).min(len);
            self.schedule_window(0.0, wrap_end, synth);
            self.playhead_beats = wrap_end;
        }

        if self.kind.has_drums() {
            self.drums
                .render_add(&mut out_l[..frames], &mut out_r[..frames], sr);
        }

        self.progress()
    }

    fn schedule_window(&mut self, w_start: f64, w_end: f64, synth: &mut InstrumentEngine) {
        let notes = self.kind.notes();
        let len = self.kind.length_beats().max(1.0);
        for n in notes {
            let on_b = n.start;
            let off_b = (n.start + n.dur).min(len - 1e-4);
            if on_b >= w_start && on_b < w_end {
                synth.note_on(n.pitch, n.vel);
                if (n.pitch as usize) < 128 {
                    self.active_notes[n.pitch as usize] = true;
                }
            }
            if off_b >= w_start && off_b < w_end {
                synth.note_off(n.pitch);
                if (n.pitch as usize) < 128 {
                    self.active_notes[n.pitch as usize] = false;
                }
            }
        }
        for d in self.kind.drums() {
            if d.beat >= w_start && d.beat < w_end {
                self.drums.trigger(d.kind, d.vel);
            }
        }
    }
}
