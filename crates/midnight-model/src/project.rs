//! Core MidnightDAW project data model, tracks, clips, drum patterns, automation, and undo/redo history.

use std::collections::VecDeque;
use std::path::Path;

use midnight_dsp::fx::{
    CompressorParams, EffectParams, EffectSlotParams, EqBandKind, EqBandParams,
    MasterLimiterParams, ParametricEqParams, PingPongDelayParams, SaturationMode, SaturatorParams,
    StereoReverbParams,
};
use midnight_dsp::synth::{DrumPadId, InstrumentParams, PolySynthParams, NUM_DRUM_PADS};
use serde::{Deserialize, Serialize};

use crate::theory::{NoteName, ScaleKind};
use crate::time::TimeSignature;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiNote {
    pub id: u64,
    pub pitch: u8,
    pub start_beat: f64,
    pub duration_beats: f64,
    pub velocity: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MidiClip {
    pub notes: Vec<MidiNote>,
}

impl MidiClip {
    /// Natural bar-aligned loop length in beats (4-beat bars, minimum 4.0 beats).
    pub fn loop_length_beats(&self) -> f64 {
        let max_end = self
            .notes
            .iter()
            .map(|n| n.start_beat + n.duration_beats)
            .fold(0.0_f64, f64::max);
        if max_end <= 0.01 {
            return 4.0;
        }
        ((max_end / 4.0).ceil() * 4.0).max(4.0)
    }
}

/// Polyrhythm-capable drum sequencer lane (4..=32 steps per lane + per-step probability).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrumPatternLane {
    pub pad: DrumPadId,
    /// Step count in `4..=32` (supports 5/7/12/16 polyrhythms independently per lane!).
    pub steps: u8,
    /// Velocity per step (`0` = off, `1..=127` = hit velocity).
    pub velocities: Vec<u8>,
    /// Trigger probability per step (`0..=100`%).
    pub probabilities: Vec<u8>,
    pub euclidean_k: u8,
    pub euclidean_rot: u8,
}

impl DrumPatternLane {
    pub fn new(pad: DrumPadId, steps: u8) -> Self {
        let s = steps.clamp(4, 32) as usize;
        Self {
            pad,
            steps: s as u8,
            velocities: vec![0; s],
            probabilities: vec![100; s],
            euclidean_k: 0,
            euclidean_rot: 0,
        }
    }

    pub fn set_steps(&mut self, steps: u8) {
        let s = steps.clamp(4, 32) as usize;
        self.steps = s as u8;
        self.velocities.resize(s, 0);
        self.probabilities.resize(s, 100);
    }

    pub fn toggle_step(&mut self, step: usize, velocity: u8) {
        if step < self.velocities.len() {
            if self.velocities[step] > 0 {
                self.velocities[step] = 0;
            } else {
                self.velocities[step] = velocity.clamp(1, 127);
            }
        }
    }

    pub fn apply_euclidean(&mut self, hits: u8, steps: u8, rot: u8, velocity: u8) {
        self.set_steps(steps);
        self.euclidean_k = hits;
        self.euclidean_rot = rot;
        let pattern =
            crate::theory::euclidean_steps(hits as usize, self.steps as usize, rot as usize);
        for (i, &on) in pattern.iter().enumerate() {
            self.velocities[i] = if on { velocity.clamp(1, 127) } else { 0 };
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrumPatternClip {
    pub lanes: [DrumPatternLane; NUM_DRUM_PADS],
    pub step_beats: f64,
    pub swing: f32,
}

impl Default for DrumPatternClip {
    fn default() -> Self {
        Self {
            lanes: core::array::from_fn(|i| DrumPatternLane::new(DrumPadId::ALL[i], 16)),
            step_beats: 0.25, // 1/16th note
            swing: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClipRef {
    pub asset_id: u64,
    pub gain_db: f32,
    pub fade_in_beats: f64,
    pub fade_out_beats: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipContent {
    Midi(MidiClip),
    Pattern(Box<DrumPatternClip>),
    Audio(AudioClipRef),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: u64,
    pub name: String,
    pub start_beat: f64,
    pub length_beats: f64,
    pub offset_beats: f64,
    pub loop_clip: bool,
    pub color: Option<[u8; 3]>,
    pub content: ClipContent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutomationTarget {
    Volume,
    Pan,
    FilterCutoff,
    SendReverb,
    SendDelay,
}

impl AutomationTarget {
    pub const ALL: [Self; 5] = [
        Self::Volume,
        Self::Pan,
        Self::FilterCutoff,
        Self::SendReverb,
        Self::SendDelay,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Volume => "Volume",
            Self::Pan => "Pan",
            Self::FilterCutoff => "Filter Cutoff",
            Self::SendReverb => "Reverb Send",
            Self::SendDelay => "Delay Send",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub beat: f64,
    /// Normalized `[0.0, 1.0]` parameter value.
    pub value: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationLane {
    pub target: AutomationTarget,
    pub visible: bool,
    pub enabled: bool,
    pub points: Vec<AutomationPoint>,
}

impl AutomationLane {
    pub fn new(target: AutomationTarget) -> Self {
        Self {
            target,
            visible: false,
            enabled: true,
            points: Vec::new(),
        }
    }

    /// Piecewise-linear interpolation at `beat`. Returns `None` if disabled or empty.
    pub fn evaluate(&self, beat: f64) -> Option<f32> {
        if !self.enabled || self.points.is_empty() {
            return None;
        }
        if self.points.len() == 1 || beat <= self.points[0].beat {
            return Some(self.points[0].value.clamp(0.0, 1.0));
        }
        let last = self.points.len() - 1;
        if beat >= self.points[last].beat {
            return Some(self.points[last].value.clamp(0.0, 1.0));
        }
        for w in self.points.windows(2) {
            let a = w[0];
            let b = w[1];
            if beat >= a.beat && beat <= b.beat {
                let span = (b.beat - a.beat).max(1e-6);
                let t = ((beat - a.beat) / span) as f32;
                return Some((a.value + (b.value - a.value) * t).clamp(0.0, 1.0));
            }
        }
        None
    }

    pub fn sort_points(&mut self) {
        self.points.sort_by(|a, b| {
            a.beat
                .partial_cmp(&b.beat)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TrackKind {
    Instrument(Box<InstrumentParams>),
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub name: String,
    pub color: [u8; 3],
    pub kind: TrackKind,
    pub clips: Vec<Clip>,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub armed: bool,
    pub frozen_asset_id: Option<u64>,
    pub send_reverb: f32,
    pub send_delay: f32,
    pub fx_chain: Vec<EffectSlotParams>,
    pub automation: Vec<AutomationLane>,
}

impl Track {
    pub const COLOR_PALETTE: [[u8; 3]; 8] = [
        [56, 189, 248],  // Cyan
        [167, 139, 250], // Violet
        [251, 113, 133], // Rose
        [52, 211, 153],  // Emerald
        [251, 191, 36],  // Amber
        [96, 165, 250],  // Sky Blue
        [244, 114, 182], // Pink
        [45, 212, 191],  // Teal
    ];

    pub fn new_instrument(
        id: u64,
        name: impl Into<String>,
        color: [u8; 3],
        instrument: InstrumentParams,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            color,
            kind: TrackKind::Instrument(Box::new(instrument)),
            clips: Vec::new(),
            volume_db: -4.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            frozen_asset_id: None,
            send_reverb: 0.15,
            send_delay: 0.0,
            fx_chain: Vec::new(),
            automation: vec![
                AutomationLane::new(AutomationTarget::Volume),
                AutomationLane::new(AutomationTarget::FilterCutoff),
            ],
        }
    }

    pub fn new_audio(id: u64, name: impl Into<String>, color: [u8; 3]) -> Self {
        Self {
            id,
            name: name.into(),
            color,
            kind: TrackKind::Audio,
            clips: Vec::new(),
            volume_db: -2.0,
            pan: 0.0,
            mute: false,
            solo: false,
            armed: false,
            frozen_asset_id: None,
            send_reverb: 0.1,
            send_delay: 0.0,
            fx_chain: Vec::new(),
            automation: vec![AutomationLane::new(AutomationTarget::Volume)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MasteringPreset {
    TransparentClean,
    MidnightWarm,
    ClubPunch,
    LoFiVinyl,
}

impl MasteringPreset {
    pub const ALL: [Self; 4] = [
        Self::TransparentClean,
        Self::MidnightWarm,
        Self::ClubPunch,
        Self::LoFiVinyl,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::TransparentClean => "Transparent Clean",
            Self::MidnightWarm => "Midnight Warm",
            Self::ClubPunch => "Club Punch",
            Self::LoFiVinyl => "Lo-Fi Vinyl",
        }
    }

    pub fn apply_to_project(self, project: &mut Project) {
        project.master_fx.clear();
        match self {
            Self::TransparentClean => {
                let mut eq = ParametricEqParams {
                    hpf_enabled: true,
                    hpf_hz: 28.0,
                    ..Default::default()
                };
                eq.bands[3] = EqBandParams {
                    enabled: true,
                    kind: EqBandKind::HighShelf,
                    freq_hz: 11_000.0,
                    gain_db: 0.8,
                    q: 0.707,
                };
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::ParametricEq(eq)));
                project.master_limiter = MasterLimiterParams {
                    ceiling_db: -0.3,
                    release_ms: 85.0,
                    input_gain_db: 0.5,
                };
            }
            Self::MidnightWarm => {
                let mut eq = ParametricEqParams {
                    hpf_enabled: true,
                    hpf_hz: 30.0,
                    ..Default::default()
                };
                eq.bands[0].gain_db = 1.2;
                eq.bands[3].gain_db = 1.0;
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::ParametricEq(eq)));
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::Saturator(
                        SaturatorParams {
                            mode: SaturationMode::WarmTape,
                            drive: 1.6,
                            tone: 0.78,
                            mix: 0.25,
                            ..Default::default()
                        },
                    )));
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::Compressor(
                        CompressorParams {
                            threshold_db: -14.0,
                            ratio: 2.2,
                            attack_ms: 18.0,
                            release_ms: 140.0,
                            knee_db: 6.0,
                            makeup_db: 1.5,
                            ..Default::default()
                        },
                    )));
                project.master_limiter = MasterLimiterParams {
                    ceiling_db: -0.3,
                    release_ms: 90.0,
                    input_gain_db: 1.5,
                };
            }
            Self::ClubPunch => {
                let mut eq = ParametricEqParams {
                    hpf_enabled: true,
                    hpf_hz: 32.0,
                    ..Default::default()
                };
                eq.bands[0] = EqBandParams {
                    enabled: true,
                    kind: EqBandKind::LowShelf,
                    freq_hz: 85.0,
                    gain_db: 2.2,
                    q: 0.707,
                };
                eq.bands[1] = EqBandParams {
                    enabled: true,
                    kind: EqBandKind::Peak,
                    freq_hz: 340.0,
                    gain_db: -1.4,
                    q: 1.2,
                };
                eq.bands[3] = EqBandParams {
                    enabled: true,
                    kind: EqBandKind::HighShelf,
                    freq_hz: 9000.0,
                    gain_db: 2.0,
                    q: 0.707,
                };
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::ParametricEq(eq)));
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::Compressor(
                        CompressorParams {
                            threshold_db: -12.0,
                            ratio: 3.5,
                            attack_ms: 12.0,
                            release_ms: 95.0,
                            knee_db: 4.0,
                            makeup_db: 2.5,
                            ..Default::default()
                        },
                    )));
                project.master_limiter = MasterLimiterParams {
                    ceiling_db: -0.25,
                    release_ms: 60.0,
                    input_gain_db: 2.5,
                };
            }
            Self::LoFiVinyl => {
                let mut eq = ParametricEqParams {
                    hpf_enabled: true,
                    hpf_hz: 45.0,
                    ..Default::default()
                };
                eq.bands[0].gain_db = 1.5;
                eq.bands[3] = EqBandParams {
                    enabled: true,
                    kind: EqBandKind::HighShelf,
                    freq_hz: 5500.0,
                    gain_db: -3.5,
                    q: 0.707,
                };
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::ParametricEq(eq)));
                project
                    .master_fx
                    .push(EffectSlotParams::new(EffectParams::Saturator(
                        SaturatorParams {
                            mode: SaturationMode::WarmTape,
                            drive: 2.8,
                            tone: 0.52,
                            mix: 0.45,
                            ..Default::default()
                        },
                    )));
                project.master_limiter = MasterLimiterParams {
                    ceiling_db: -0.4,
                    release_ms: 120.0,
                    input_gain_db: 1.5,
                };
            }
        }
    }
}

/// Complete MidnightDAW Project (`.midnight` JSON file).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub bpm: f32,
    pub time_sig: TimeSignature,
    pub sample_rate: u32,
    pub root_note: NoteName,
    pub scale: ScaleKind,
    pub loop_enabled: bool,
    pub loop_start_beat: f64,
    pub loop_end_beat: f64,
    pub metronome_enabled: bool,
    pub metronome_volume: f32,
    pub tracks: Vec<Track>,
    pub send_reverb: StereoReverbParams,
    pub send_delay: PingPongDelayParams,
    pub master_volume_db: f32,
    pub master_fx: Vec<EffectSlotParams>,
    pub master_limiter: MasterLimiterParams,
    pub next_id: u64,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled Midnight Project".to_string(),
            bpm: 120.0,
            time_sig: TimeSignature::default(),
            sample_rate: 48_000,
            root_note: NoteName::A,
            scale: ScaleKind::Minor,
            loop_enabled: true,
            loop_start_beat: 0.0,
            loop_end_beat: 16.0,
            metronome_enabled: false,
            metronome_volume: 0.45,
            tracks: vec![Track::new_instrument(
                1,
                "Lead Synth",
                [108, 130, 255],
                InstrumentParams::PolySynth(PolySynthParams::default()),
            )],
            send_reverb: StereoReverbParams {
                room_size: 0.78,
                damping: 0.42,
                pre_delay_ms: 16.0,
                width: 0.92,
                shimmer: 0.12,
                mix: 1.0, // Send bus is 100% wet
            },
            send_delay: PingPongDelayParams {
                mix: 1.0, // Send bus is 100% wet
                ..Default::default()
            },
            master_volume_db: 0.0,
            master_fx: Vec::new(),
            master_limiter: MasterLimiterParams::default(),
            next_id: 2,
        }
    }
}

impl Project {
    /// Clean, silent project ready for new composition (`0` tracks, stopped, metronome off).
    pub fn empty_ready() -> Self {
        Self {
            name: "Untitled Project".to_string(),
            bpm: 120.0,
            loop_enabled: false,
            metronome_enabled: false,
            tracks: Vec::new(),
            next_id: 1,
            ..Self::default()
        }
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    /// Length of the arrangement in beats (at least loop_end or last clip end).
    pub fn arrangement_end_beats(&self) -> f64 {
        let mut max_b = if self.loop_enabled {
            self.loop_end_beat
        } else {
            16.0
        };
        for t in &self.tracks {
            for c in &t.clips {
                max_b = max_b.max(c.start_beat + c.length_beats);
            }
        }
        max_b.max(4.0)
    }

    pub fn save_json(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize project: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("Failed to write {}: {e}", path.display()))
    }

    pub fn load_json(path: &Path) -> Result<Self, String> {
        let data = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        serde_json::from_str(&data).map_err(|e| format!("Invalid .midnight project JSON: {e}"))
    }
}

/// Bounded Undo/Redo history stack (capped at `max_entries` to stay lightweight on 8GB RAM).
#[derive(Clone, Debug)]
pub struct HistoryStack {
    max_entries: usize,
    undo_stack: VecDeque<Project>,
    redo_stack: Vec<Project>,
}

impl Default for HistoryStack {
    fn default() -> Self {
        Self::new(64)
    }
}

impl HistoryStack {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(4),
            undo_stack: VecDeque::with_capacity(max_entries.min(64)),
            redo_stack: Vec::new(),
        }
    }

    pub fn push_state(&mut self, current: &Project) {
        if self.undo_stack.back() == Some(current) {
            return;
        }
        if self.undo_stack.len() >= self.max_entries {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(current.clone());
        self.redo_stack.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self, current: &Project) -> Option<Project> {
        let prev = self.undo_stack.pop_back()?;
        self.redo_stack.push(current.clone());
        Some(prev)
    }

    pub fn redo(&mut self, current: &Project) -> Option<Project> {
        let next = self.redo_stack.pop()?;
        if self.undo_stack.len() >= self.max_entries {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(current.clone());
        Some(next)
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn set_max_entries(&mut self, max_entries: usize) {
        self.max_entries = max_entries.max(4);
        while self.undo_stack.len() > self.max_entries {
            self.undo_stack.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_json_roundtrip_and_history_undo_redo() {
        let mut proj = Project::default();
        let mut hist = HistoryStack::new(16);
        hist.push_state(&proj);

        proj.bpm = 134.0;
        proj.name = "Midnight Test".to_string();

        let tmp = std::env::temp_dir().join("midnight_model_roundtrip_test.midnight");
        proj.save_json(&tmp).unwrap();
        let loaded = Project::load_json(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(proj, loaded);

        let undone = hist.undo(&proj).unwrap();
        assert_eq!(undone.bpm, 120.0);
        let redone = hist.redo(&undone).unwrap();
        assert_eq!(redone.bpm, 134.0);
    }
}
