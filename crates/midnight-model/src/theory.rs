//! User-friendly music theory helpers: 12 scales, chords, progression builder,
//! Euclidean rhythms (Bjorklund's algorithm), quantize, humanize, arpeggiator, and scale mutation.

use midnight_dsp::math::XorShift32;
use serde::{Deserialize, Serialize};

use crate::project::MidiNote;
use crate::time::GridSnap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NoteName {
    #[default]
    C = 0,
    Cs = 1,
    D = 2,
    Ds = 3,
    E = 4,
    F = 5,
    Fs = 6,
    G = 7,
    Gs = 8,
    A = 9,
    As = 10,
    B = 11,
}

impl NoteName {
    pub const ALL: [Self; 12] = [
        Self::C,
        Self::Cs,
        Self::D,
        Self::Ds,
        Self::E,
        Self::F,
        Self::Fs,
        Self::G,
        Self::Gs,
        Self::A,
        Self::As,
        Self::B,
    ];

    pub const fn semitone(self) -> u8 {
        self as u8
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Cs => "C#",
            Self::D => "D",
            Self::Ds => "D#",
            Self::E => "E",
            Self::F => "F",
            Self::Fs => "F#",
            Self::G => "G",
            Self::Gs => "G#",
            Self::A => "A",
            Self::As => "A#",
            Self::B => "B",
        }
    }

    pub fn from_semitone(s: u8) -> Self {
        Self::ALL[(s % 12) as usize]
    }
}

pub fn midi_note_name(midi: u8) -> String {
    let pc = NoteName::from_semitone(midi % 12);
    let octave = (midi as i32 / 12) - 1;
    format!("{}{}", pc.name(), octave)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScaleKind {
    Major,
    #[default]
    Minor,
    HarmonicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    PentatonicMajor,
    PentatonicMinor,
    Blues,
    Hirajoshi,
    WholeTone,
}

impl ScaleKind {
    pub const ALL: [Self; 12] = [
        Self::Major,
        Self::Minor,
        Self::HarmonicMinor,
        Self::Dorian,
        Self::Phrygian,
        Self::Lydian,
        Self::Mixolydian,
        Self::PentatonicMajor,
        Self::PentatonicMinor,
        Self::Blues,
        Self::Hirajoshi,
        Self::WholeTone,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Major => "Major",
            Self::Minor => "Natural Minor",
            Self::HarmonicMinor => "Harmonic Minor",
            Self::Dorian => "Dorian",
            Self::Phrygian => "Phrygian",
            Self::Lydian => "Lydian",
            Self::Mixolydian => "Mixolydian",
            Self::PentatonicMajor => "Major Pentatonic",
            Self::PentatonicMinor => "Minor Pentatonic",
            Self::Blues => "Blues",
            Self::Hirajoshi => "Hirajoshi",
            Self::WholeTone => "Whole Tone",
        }
    }

    pub const fn intervals(self) -> &'static [u8] {
        match self {
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Self::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Self::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Self::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Self::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Self::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Self::PentatonicMajor => &[0, 2, 4, 7, 9],
            Self::PentatonicMinor => &[0, 3, 5, 7, 10],
            Self::Blues => &[0, 3, 5, 6, 7, 10],
            Self::Hirajoshi => &[0, 2, 3, 7, 8],
            Self::WholeTone => &[0, 2, 4, 6, 8, 10],
        }
    }
}

pub fn is_in_scale(midi: u8, root: NoteName, scale: ScaleKind) -> bool {
    let rel = (midi + 12 - (root.semitone() % 12)) % 12;
    scale.intervals().contains(&rel)
}

pub fn snap_to_scale(midi: u8, root: NoteName, scale: ScaleKind) -> u8 {
    if is_in_scale(midi, root, scale) {
        return midi;
    }
    for offset in 1..=6 {
        let up = midi.saturating_add(offset);
        if up <= 127 && is_in_scale(up, root, scale) {
            return up;
        }
        let down = midi.saturating_sub(offset);
        if is_in_scale(down, root, scale) {
            return down;
        }
    }
    midi
}

/// Return MIDI pitch for a 0-based scale degree (handles octave wrapping cleanly).
pub fn scale_degree_midi(root: NoteName, octave: i8, scale: ScaleKind, degree: i32) -> u8 {
    let iv = scale.intervals();
    let len = iv.len() as i32;
    let oct_shift = degree.div_euclid(len);
    let idx = degree.rem_euclid(len) as usize;
    let base = ((octave as i32 + 1 + oct_shift) * 12) + root.semitone() as i32 + iv[idx] as i32;
    base.clamp(0, 127) as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChordKind {
    Major,
    Minor,
    Diminished,
    Augmented,
    Maj7,
    Min7,
    Dom7,
    Min9,
    Sus2,
    Sus4,
    Power5,
}

impl ChordKind {
    pub const ALL: [Self; 11] = [
        Self::Major,
        Self::Minor,
        Self::Diminished,
        Self::Augmented,
        Self::Maj7,
        Self::Min7,
        Self::Dom7,
        Self::Min9,
        Self::Sus2,
        Self::Sus4,
        Self::Power5,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Major => "Major",
            Self::Minor => "Minor",
            Self::Diminished => "Dim",
            Self::Augmented => "Aug",
            Self::Maj7 => "Maj7",
            Self::Min7 => "Min7",
            Self::Dom7 => "Dom7",
            Self::Min9 => "Min9",
            Self::Sus2 => "Sus2",
            Self::Sus4 => "Sus4",
            Self::Power5 => "Power 5",
        }
    }

    pub const fn intervals(self) -> &'static [u8] {
        match self {
            Self::Major => &[0, 4, 7],
            Self::Minor => &[0, 3, 7],
            Self::Diminished => &[0, 3, 6],
            Self::Augmented => &[0, 4, 8],
            Self::Maj7 => &[0, 4, 7, 11],
            Self::Min7 => &[0, 3, 7, 10],
            Self::Dom7 => &[0, 4, 7, 10],
            Self::Min9 => &[0, 3, 7, 10, 14],
            Self::Sus2 => &[0, 2, 7],
            Self::Sus4 => &[0, 5, 7],
            Self::Power5 => &[0, 7, 12],
        }
    }
}

pub fn chord_notes(root_midi: u8, kind: ChordKind) -> Vec<u8> {
    kind.intervals()
        .iter()
        .filter_map(|&iv| {
            let p = root_midi as u16 + iv as u16;
            (p <= 127).then_some(p as u8)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgressionPreset {
    MidnightSynthwave,
    LoFiChill,
    PopAnthem,
    JazzTwoFiveOne,
    CyberDark,
    DreamyAmbient,
    NeoSoul,
    EpicCinematic,
}

impl ProgressionPreset {
    pub const ALL: [Self; 8] = [
        Self::MidnightSynthwave,
        Self::LoFiChill,
        Self::PopAnthem,
        Self::JazzTwoFiveOne,
        Self::CyberDark,
        Self::DreamyAmbient,
        Self::NeoSoul,
        Self::EpicCinematic,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::MidnightSynthwave => "Midnight Synthwave (i-VI-III-VII)",
            Self::LoFiChill => "Lo-Fi Chill (ii7-V7-Imaj7-vi7)",
            Self::PopAnthem => "Pop Anthem (I-V-vi-IV)",
            Self::JazzTwoFiveOne => "Jazz ii-V-I-vi",
            Self::CyberDark => "Cyber Dark (i-bII-i-VII)",
            Self::DreamyAmbient => "Dreamy Ambient (Imaj7-IVmaj7-vi7-V)",
            Self::NeoSoul => "Neo-Soul (iv9-VII7-IIImaj7-vi7)",
            Self::EpicCinematic => "Epic Cinematic (i-VI-iv-V)",
        }
    }

    /// Returns 4 chord descriptors per bar as `(scale_degree, seventh_extension)`.
    fn degrees(self) -> [(i32, bool); 4] {
        match self {
            Self::MidnightSynthwave => [(0, true), (5, true), (2, true), (6, false)],
            Self::LoFiChill => [(1, true), (4, true), (0, true), (5, true)],
            Self::PopAnthem => [(0, false), (4, false), (5, false), (3, false)],
            Self::JazzTwoFiveOne => [(1, true), (4, true), (0, true), (5, true)],
            Self::CyberDark => [(0, false), (1, false), (0, false), (6, false)],
            Self::DreamyAmbient => [(0, true), (3, true), (5, true), (4, false)],
            Self::NeoSoul => [(3, true), (6, true), (2, true), (5, true)],
            Self::EpicCinematic => [(0, false), (5, false), (3, false), (4, false)],
        }
    }
}

pub fn generate_progression_notes(
    root: NoteName,
    scale: ScaleKind,
    preset: ProgressionPreset,
    octave: i8,
    bars: u32,
    next_id: &mut u64,
) -> Vec<MidiNote> {
    let degrees = preset.degrees();
    let mut notes = Vec::new();
    for bar in 0..bars.max(1) {
        let (deg, add_7th) = degrees[(bar as usize) % degrees.len()];
        let start = bar as f64 * 4.0;
        let intervals = if add_7th {
            &[0, 2, 4, 6][..]
        } else {
            &[0, 2, 4][..]
        };
        for &offset in intervals {
            let pitch = scale_degree_midi(root, octave, scale, deg + offset);
            let id = *next_id;
            *next_id += 1;
            notes.push(MidiNote {
                id,
                pitch,
                start_beat: start,
                duration_beats: 3.85,
                velocity: 0.78,
            });
        }
    }
    notes
}

/// Bjorklund's Euclidean rhythm generator distributing `hits` pulses evenly across `steps` slots.
pub fn euclidean_steps(hits: usize, steps: usize, rotation: usize) -> Vec<bool> {
    if steps == 0 {
        return Vec::new();
    }
    if hits == 0 {
        return vec![false; steps];
    }
    if hits >= steps {
        return vec![true; steps];
    }

    let mut groups: Vec<Vec<bool>> = (0..steps).map(|i| vec![i < hits]).collect();

    let mut front = hits;
    let mut back = steps - hits;
    while back > 1 && front > 0 {
        let pair_count = front.min(back);
        let tail_start = groups.len() - pair_count;
        let mut tail: Vec<Vec<bool>> = groups.drain(tail_start..).collect();
        for (i, item) in tail.drain(..).enumerate() {
            groups[i].extend(item);
        }
        let prev_front = front;
        front = pair_count;
        back = if prev_front > back {
            prev_front - back
        } else {
            back - pair_count
        };
    }

    let mut flat: Vec<bool> = groups.into_iter().flatten().collect();
    if !flat.is_empty() {
        let rot = rotation % flat.len();
        flat.rotate_right(rot);
    }
    flat
}

pub fn quantize_notes(notes: &mut [MidiNote], grid: GridSnap, strength: f32) {
    let s = strength.clamp(0.0, 1.0) as f64;
    if grid.step_beats().is_none() || s <= 0.0 {
        return;
    }
    for n in notes {
        let snapped = grid.snap_beat(n.start_beat);
        n.start_beat = (n.start_beat + (snapped - n.start_beat) * s).max(0.0);
    }
}

pub fn humanize_notes(notes: &mut [MidiNote], timing_beats: f64, velocity_amt: f32, seed: u32) {
    let mut rng = XorShift32::new(seed);
    for n in notes {
        let dt = rng.next_bipolar() as f64 * timing_beats.abs();
        let dv = rng.next_bipolar() * velocity_amt.abs();
        n.start_beat = (n.start_beat + dt).max(0.0);
        n.velocity = (n.velocity + dv).clamp(0.1, 1.0);
    }
}

pub fn transpose_notes(notes: &mut [MidiNote], semitones: i8) {
    for n in notes {
        let p = (n.pitch as i16 + semitones as i16).clamp(0, 127);
        n.pitch = p as u8;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArpMode {
    #[default]
    Up,
    Down,
    UpDown,
    ChordPulse,
}

impl ArpMode {
    pub const ALL: [Self; 4] = [Self::Up, Self::Down, Self::UpDown, Self::ChordPulse];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::UpDown => "Up-Down",
            Self::ChordPulse => "Pulse",
        }
    }
}

/// Convert block chords or held notes into an arpeggiated MIDI sequence.
pub fn arpeggiate_notes(
    notes: &[MidiNote],
    step_beats: f64,
    mode: ArpMode,
    next_id: &mut u64,
) -> Vec<MidiNote> {
    if notes.is_empty() || step_beats <= 0.01 {
        return notes.to_vec();
    }
    // Group notes sharing approximately the same start beat (within 0.05 beats).
    let mut sorted = notes.to_vec();
    sorted.sort_by(|a, b| {
        a.start_beat
            .partial_cmp(&b.start_beat)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.pitch.cmp(&b.pitch))
    });

    let mut out = Vec::new();
    let mut idx = 0;
    while idx < sorted.len() {
        let group_start = sorted[idx].start_beat;
        let mut end = idx + 1;
        while end < sorted.len() && (sorted[end].start_beat - group_start).abs() < 0.05 {
            end += 1;
        }
        let group = &sorted[idx..end];
        let max_dur = group
            .iter()
            .map(|n| n.duration_beats)
            .fold(step_beats, f64::max);

        let steps = ((max_dur / step_beats).ceil() as usize).max(1);
        let mut pitches: Vec<u8> = group.iter().map(|n| n.pitch).collect();
        pitches.sort_unstable();
        pitches.dedup();
        if mode == ArpMode::Down {
            pitches.reverse();
        } else if mode == ArpMode::UpDown && pitches.len() > 2 {
            let mut down: Vec<u8> = pitches[1..pitches.len() - 1]
                .iter()
                .copied()
                .rev()
                .collect();
            pitches.append(&mut down);
        }

        let avg_vel = group.iter().map(|n| n.velocity).sum::<f32>() / group.len() as f32;
        for s in 0..steps {
            let t = group_start + s as f64 * step_beats;
            if mode == ArpMode::ChordPulse {
                for &p in &pitches {
                    let id = *next_id;
                    *next_id += 1;
                    out.push(MidiNote {
                        id,
                        pitch: p,
                        start_beat: t,
                        duration_beats: step_beats * 0.75,
                        velocity: avg_vel,
                    });
                }
            } else {
                let p = pitches[s % pitches.len()];
                let id = *next_id;
                *next_id += 1;
                out.push(MidiNote {
                    id,
                    pitch: p,
                    start_beat: t,
                    duration_beats: step_beats * 0.85,
                    velocity: avg_vel,
                });
            }
        }
        idx = end;
    }
    out
}

/// Apply natural guitar/piano chord strumming across simultaneous notes.
pub fn strum_notes(notes: &mut [MidiNote], spread_beats: f64) {
    notes.sort_by(|a, b| {
        a.start_beat
            .partial_cmp(&b.start_beat)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.pitch.cmp(&b.pitch))
    });
    let mut i = 0;
    while i < notes.len() {
        let base = notes[i].start_beat;
        let mut j = i + 1;
        while j < notes.len() && (notes[j].start_beat - base).abs() < 0.04 {
            j += 1;
        }
        for (k, n) in notes[i..j].iter_mut().enumerate() {
            n.start_beat = base + k as f64 * spread_beats.max(0.0);
        }
        i = j;
    }
}

/// Creatively mutate pitches within the active musical scale.
pub fn mutate_melody_in_scale(
    notes: &mut [MidiNote],
    root: NoteName,
    scale: ScaleKind,
    amount: f32,
    seed: u32,
) {
    let mut rng = XorShift32::new(seed);
    let prob = amount.clamp(0.0, 1.0);
    for n in notes {
        if rng.next_unipolar() < prob {
            let step = if rng.next_unipolar() < 0.5 {
                2_i16
            } else {
                -2_i16
            };
            let shifted = (n.pitch as i16 + step).clamp(24, 108) as u8;
            n.pitch = snap_to_scale(shifted, root, scale);
        } else {
            n.pitch = snap_to_scale(n.pitch, root, scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euclidean_rhythms_match_classic_patterns() {
        // 5 hits in 16 steps (Bossa Nova / Tresillo variant)
        let e5_16 = euclidean_steps(5, 16, 0);
        assert_eq!(e5_16.len(), 16);
        assert_eq!(e5_16.iter().filter(|&&b| b).count(), 5);

        // 3 hits in 8 steps -> Cuban tresillo [x . . x . . x .]
        let e3_8 = euclidean_steps(3, 8, 0);
        assert_eq!(
            e3_8,
            vec![true, false, false, true, false, false, true, false]
        );

        assert_eq!(euclidean_steps(0, 8, 0), vec![false; 8]);
        assert_eq!(euclidean_steps(10, 8, 0), vec![true; 8]);
    }

    #[test]
    fn scale_snapping_and_progression_builder() {
        let mut next_id = 1;
        let prog = generate_progression_notes(
            NoteName::A,
            ScaleKind::Minor,
            ProgressionPreset::MidnightSynthwave,
            3,
            4,
            &mut next_id,
        );
        assert_eq!(prog.len(), 15);
        for n in &prog {
            assert!(is_in_scale(n.pitch, NoteName::A, ScaleKind::Minor));
        }

        // C# is not in C Major; snap_to_scale must bring it into C Major
        let snapped = snap_to_scale(61, NoteName::C, ScaleKind::Major);
        assert!(is_in_scale(snapped, NoteName::C, ScaleKind::Major));
    }
}
