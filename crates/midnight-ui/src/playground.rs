//! Tabbed Multi-Instrument Playground for MidnightDAW.
//! Renders each of the 7 built-in instruments inside a full-width physical hardware synthesizer
//! chassis (walnut wood / brushed silver / matte bumper cheeks, corner screws, recessed OLED
//! patch screen, silkscreened numbered signal-flow modules, knurled metallic knobs, vector
//! waveform/filter switches, Hammond pull-out drawbars, beveled drum pads, live 48-band FFT
//! Spectrum Analyzer, Pitch/Frequency/Harmonics monitor, Signal-Flow & Phase telemetry,
//! 3D VEL/MOD wheels with HOLD chord latch, and a dynamically tall 3D ivory/ebony keybed)
//! paired with a full-height 3-unit 19-inch Studio Outboard Rack.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontId, Key, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use midnight_dsp::filter::FilterMode;
use midnight_dsp::osc::Waveform;
use midnight_dsp::synth::{
    AcidBassParams, AcousticKeysParams, DrawbarOrganParams, DrumKitParams, DrumPadId, FmAlgorithm,
    FmPluckParams, HybridMode, InstrumentKind, InstrumentParams, KeysModel, PlaygroundLfoShape,
    PlaygroundParamId, PlaygroundSynthParams, PolySynthParams,
};
use midnight_engine::{EngineCommand, EngineTelemetry, PlaygroundSequenceKind};
use midnight_model::{midi_note_name, AudioAsset};

use crate::synth_widgets::{
    draw_crt_oscilloscope, draw_crt_vectorscope, draw_oled_adsr, draw_oled_filter_curve,
    draw_oled_fm_algorithm, draw_oled_frequency_monitor, draw_oled_signal_flow, draw_oled_spectrum,
    draw_oled_string_preview, finish_for_instrument, rack_tab_button, rack_unit, synth_chassis,
    synth_drawbar, synth_drum_pad, synth_filter_mode_buttons, synth_keybed, synth_knob,
    synth_led_button, synth_module_col, synth_oled_patch_screen, synth_waveform_buttons,
    synth_wheel, DrawbarCapStyle, DrumPadVisual, KeybedConfig, KnobSize, OledPatchInfo,
    SignalFlowInfo, CHASSIS_WELL, OLED_BG, SILKSCREEN, SILKSCREEN_DIM,
};
use crate::theme::{
    badge_pill, instrument_accent, stereo_meter_bar, ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD,
    ACCENT_GOLD, ACCENT_ORANGE, ACCENT_ROSE, ACCENT_TEAL, ACCENT_VIOLET, BG_DARKEST, BG_PANEL,
    BORDER, TEXT_MUTED, TEXT_PRIMARY,
};

const MINOR_MASK: u16 = (1 << 0) | (1 << 2) | (1 << 3) | (1 << 5) | (1 << 7) | (1 << 8) | (1 << 10);
const MAJOR_MASK: u16 = (1 << 0) | (1 << 2) | (1 << 4) | (1 << 5) | (1 << 7) | (1 << 9) | (1 << 11);
const DORIAN_MASK: u16 =
    (1 << 0) | (1 << 2) | (1 << 3) | (1 << 5) | (1 << 7) | (1 << 9) | (1 << 10);
const PENT_MIN_MASK: u16 = (1 << 0) | (1 << 3) | (1 << 5) | (1 << 7) | (1 << 10);

const SCALE_GUIDES: [(&str, Option<(u8, u16)>); 7] = [
    ("Off (Chromatic)", None),
    ("C Minor", Some((0, MINOR_MASK))),
    ("C Major", Some((0, MAJOR_MASK))),
    ("A Minor", Some((9, MINOR_MASK))),
    ("D Dorian", Some((2, DORIAN_MASK))),
    ("F Minor", Some((5, MINOR_MASK))),
    ("C Pentatonic", Some((0, PENT_MIN_MASK))),
];

/// A captured stereo recording take inside the Playground session.
#[derive(Clone)]
pub struct PlaygroundTake {
    pub name: String,
    pub instrument_kind: InstrumentKind,
    pub sample_rate: u32,
    pub left: Vec<i16>,
    pub right: Vec<i16>,
    pub preview_asset: Arc<AudioAsset>,
}

impl PlaygroundTake {
    pub fn duration_secs(&self) -> f32 {
        self.left.len() as f32 / self.sample_rate.max(1) as f32
    }
}

pub struct PlaygroundState {
    pub active_kind: InstrumentKind,
    pub poly: PolySynthParams,
    pub fm: FmPluckParams,
    pub drum: DrumKitParams,
    pub midnight: PlaygroundSynthParams,
    pub organ: DrawbarOrganParams,
    pub bass: AcidBassParams,
    pub keys: AcousticKeysParams,

    pub preset_idx: [usize; 7],
    pub fm_selected_op: usize,
    pub poly_env_tab: usize,
    pub selected_drum_pad: DrumPadId,
    pub drum_flash: [f32; 8],
    pub xy_x: f32,
    pub xy_y: f32,
    pub xy_hold: bool,
    pub xy_note: Option<u8>,

    pub sequence: PlaygroundSequenceKind,
    pub seq_playing: bool,
    pub base_octave: i8,
    pub key_velocity: f32,
    pub mod_wheel: f32,
    pub key_hold: bool,
    pub held_notes: Vec<u8>,
    pub scale_guide_idx: usize,
    pub mutate_seed: u32,
    pub spectrum_peaks: [f32; 48],
    pub last_midi_note: Option<u8>,

    pub pressed_keys: HashMap<Key, u8>,
    pub mouse_key_note: Option<u8>,
    pub last_note_label: String,

    pub recording: bool,
    pub rec_left: Vec<i16>,
    pub rec_right: Vec<i16>,
    pub rec_sample_rate: u32,
    pub take_name: String,
    pub take_counter: u32,
    pub takes: Vec<PlaygroundTake>,
    pub selected_take: Option<usize>,
    pub preview_take_idx: Option<usize>,
    pub synced_on_open: bool,
}

impl Default for PlaygroundState {
    fn default() -> Self {
        Self {
            active_kind: InstrumentKind::PolySynth,
            poly: PolySynthParams::default(),
            fm: FmPluckParams::default(),
            drum: DrumKitParams::default(),
            midnight: PlaygroundSynthParams::default(),
            organ: DrawbarOrganParams::default(),
            bass: AcidBassParams::default(),
            keys: AcousticKeysParams::default(),

            preset_idx: [0; 7],
            fm_selected_op: 0,
            poly_env_tab: 0,
            selected_drum_pad: DrumPadId::Kick,
            drum_flash: [0.0; 8],
            xy_x: 0.5,
            xy_y: 0.5,
            xy_hold: false,
            xy_note: None,

            sequence: PlaygroundSequenceKind::MidnightPulseDrums,
            seq_playing: false,
            base_octave: 3,
            key_velocity: 0.88,
            mod_wheel: 0.0,
            key_hold: false,
            held_notes: Vec::new(),
            scale_guide_idx: 0,
            mutate_seed: 0x5EED_CAFE,
            spectrum_peaks: [0.0; 48],
            last_midi_note: None,

            pressed_keys: HashMap::new(),
            mouse_key_note: None,
            last_note_label: "READY".to_string(),

            recording: false,
            rec_left: Vec::new(),
            rec_right: Vec::new(),
            rec_sample_rate: 48_000,
            take_name: "PolySynth Take 1".to_string(),
            take_counter: 1,
            takes: Vec::new(),
            selected_take: None,
            preview_take_idx: None,
            synced_on_open: false,
        }
    }
}

fn next_unit_rand(seed: &mut u32) -> f32 {
    let mut x = *seed;
    if x == 0 {
        x = 0xA341_316C;
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    (x & 0x00FF_FFFF) as f32 / 16_777_215.0
}

fn midi_to_freq(note: u8) -> f32 {
    440.0_f32 * 2.0_f32.powf((note as f32 - 69.0) / 12.0)
}

impl PlaygroundState {
    pub fn active_params(&self) -> InstrumentParams {
        match self.active_kind {
            InstrumentKind::PolySynth => InstrumentParams::PolySynth(self.poly.clone()),
            InstrumentKind::FmPluck => InstrumentParams::FmPluck(self.fm.clone()),
            InstrumentKind::DrumKit => InstrumentParams::DrumKit(self.drum.clone()),
            InstrumentKind::PlaygroundSynth => InstrumentParams::PlaygroundSynth(self.midnight),
            InstrumentKind::DrawbarOrgan => InstrumentParams::DrawbarOrgan(self.organ.clone()),
            InstrumentKind::AcidBass => InstrumentParams::AcidBass(self.bass.clone()),
            InstrumentKind::AcousticKeys => InstrumentParams::AcousticKeys(self.keys.clone()),
        }
    }

    pub fn load_instrument_params(&mut self, params: InstrumentParams) {
        self.active_kind = params.kind();
        match params {
            InstrumentParams::PolySynth(p) => self.poly = p,
            InstrumentParams::FmPluck(p) => self.fm = p,
            InstrumentParams::DrumKit(p) => self.drum = p,
            InstrumentParams::PlaygroundSynth(p) => {
                self.xy_x = p.xy_x;
                self.xy_y = p.xy_y;
                self.midnight = p;
            }
            InstrumentParams::DrawbarOrgan(p) => self.organ = p,
            InstrumentParams::AcidBass(p) => self.bass = p,
            InstrumentParams::AcousticKeys(p) => self.keys = p,
        }
        self.sync_mod_wheel_from_active();
        self.take_name = format!(
            "{} Take {}",
            self.active_kind.short_name(),
            self.take_counter
        );
        self.synced_on_open = false;
    }

    pub fn sync_mod_wheel_from_active(&mut self) {
        self.mod_wheel = match self.active_kind {
            InstrumentKind::PolySynth => self.poly.lfo_to_filter.clamp(0.0, 1.0),
            InstrumentKind::FmPluck => (self.fm.op4_feedback / 1.5).clamp(0.0, 1.0),
            InstrumentKind::DrumKit => 0.0,
            InstrumentKind::PlaygroundSynth => self.xy_y.clamp(0.0, 1.0),
            InstrumentKind::DrawbarOrgan => self.organ.vibrato_depth.clamp(0.0, 1.0),
            InstrumentKind::AcidBass => self.bass.drive.clamp(0.0, 1.0),
            InstrumentKind::AcousticKeys => self.keys.tremolo_depth.clamp(0.0, 1.0),
        };
    }

    fn apply_mod_wheel_to_active(&mut self, cmds: &mut Vec<EngineCommand>) -> bool {
        let m = self.mod_wheel.clamp(0.0, 1.0);
        match self.active_kind {
            InstrumentKind::PolySynth => {
                self.poly.lfo_to_filter = m;
                true
            }
            InstrumentKind::FmPluck => {
                self.fm.op4_feedback = m * 1.5;
                true
            }
            InstrumentKind::PlaygroundSynth => {
                self.xy_y = m;
                self.midnight.xy_y = m;
                cmds.push(EngineCommand::PlaygroundSetXy {
                    x: self.xy_x,
                    y: self.xy_y,
                });
                false
            }
            InstrumentKind::DrawbarOrgan => {
                self.organ.vibrato_depth = m;
                true
            }
            InstrumentKind::AcidBass => {
                self.bass.drive = m;
                true
            }
            InstrumentKind::AcousticKeys => {
                self.keys.tremolo_depth = m;
                true
            }
            InstrumentKind::DrumKit => false,
        }
    }

    /// Release all chord-latched notes when turning `HOLD` off.
    pub fn release_held_notes(&mut self) -> Vec<EngineCommand> {
        self.key_hold = false;
        self.held_notes
            .drain(..)
            .map(|note| EngineCommand::PlaygroundNoteOff { note })
            .collect()
    }

    /// Deterministically vary musical parameters on the active instrument.
    pub fn mutate_active_patch(&mut self) {
        let s = &mut self.mutate_seed;
        match self.active_kind {
            InstrumentKind::PolySynth => {
                let p = &mut self.poly;
                p.cutoff_hz = (280.0 + next_unit_rand(s) * 9500.0).clamp(40.0, 16_000.0);
                p.resonance = (0.08 + next_unit_rand(s) * 0.62).clamp(0.0, 0.92);
                p.filter_drive = (next_unit_rand(s) * 0.65).clamp(0.0, 1.0);
                p.filter_env_amount = (-0.4 + next_unit_rand(s) * 1.25).clamp(-1.0, 1.0);
                p.osc_a_unison = next_unit_rand(s);
                p.osc_b_detune_cents = -24.0 + next_unit_rand(s) * 48.0;
                p.sub_level = next_unit_rand(s) * 0.65;
                p.amp_env.attack_s = 0.002 + next_unit_rand(s).powf(2.0) * 0.65;
                p.amp_env.decay_s = 0.08 + next_unit_rand(s) * 1.1;
                p.amp_env.sustain = 0.25 + next_unit_rand(s) * 0.7;
                p.amp_env.release_s = 0.08 + next_unit_rand(s) * 1.6;
            }
            InstrumentKind::FmPluck => {
                let p = &mut self.fm;
                p.op4_feedback = next_unit_rand(s) * 1.2;
                p.stereo_spread = 0.15 + next_unit_rand(s) * 0.85;
                for op in &mut p.ops {
                    let ratios = [0.5_f32, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0];
                    let ri = (next_unit_rand(s) * ratios.len() as f32) as usize % ratios.len();
                    op.ratio = ratios[ri];
                    op.mod_index = 0.2 + next_unit_rand(s) * 5.2;
                    op.env.decay_s = 0.12 + next_unit_rand(s) * 1.5;
                }
                p.karplus.pluck_position = 0.08 + next_unit_rand(s) * 0.38;
                p.karplus.brightness = 0.25 + next_unit_rand(s) * 0.72;
                p.karplus.decay = 0.90 + next_unit_rand(s) * 0.095;
            }
            InstrumentKind::DrumKit => {
                for pad in &mut self.drum.pads {
                    pad.tune_semitones = -5.0 + next_unit_rand(s) * 10.0;
                    pad.decay = 0.18 + next_unit_rand(s) * 0.78;
                    pad.tone = 0.25 + next_unit_rand(s) * 0.72;
                    pad.drive = next_unit_rand(s) * 0.65;
                }
            }
            InstrumentKind::PlaygroundSynth => {
                let p = &mut self.midnight;
                p.filter_freq_hz = 220.0 + next_unit_rand(s) * 11_000.0;
                p.filter_resonance = 0.08 + next_unit_rand(s) * 0.68;
                p.filter_drive = next_unit_rand(s) * 0.7;
                p.chorus_mix = next_unit_rand(s) * 0.75;
                p.delay_mix = next_unit_rand(s) * 0.55;
                p.lfo_freq_hz = 0.4 + next_unit_rand(s) * 12.0;
                p.xy_x = next_unit_rand(s);
                p.xy_y = next_unit_rand(s);
                self.xy_x = p.xy_x;
                self.xy_y = p.xy_y;
            }
            InstrumentKind::DrawbarOrgan => {
                for bar in &mut self.organ.drawbars {
                    let step = (next_unit_rand(s) * 8.0).round();
                    *bar = (step / 8.0).clamp(0.0, 1.0);
                }
                self.organ.drive = next_unit_rand(s) * 0.75;
                self.organ.rotary_mix = 0.15 + next_unit_rand(s) * 0.85;
                self.organ.vibrato_depth = next_unit_rand(s) * 0.7;
            }
            InstrumentKind::AcidBass => {
                let p = &mut self.bass;
                p.cutoff_hz = 120.0 + next_unit_rand(s) * 3800.0;
                p.resonance = 0.25 + next_unit_rand(s) * 0.65;
                p.env_depth = 0.25 + next_unit_rand(s) * 0.75;
                p.filter_decay_s = 0.06 + next_unit_rand(s) * 0.65;
                p.accent = 0.15 + next_unit_rand(s) * 0.85;
                p.drive = 0.1 + next_unit_rand(s) * 0.82;
                p.osc2_detune_cents = -28.0 + next_unit_rand(s) * 56.0;
            }
            InstrumentKind::AcousticKeys => {
                let p = &mut self.keys;
                p.brightness = 0.2 + next_unit_rand(s) * 0.78;
                p.hammer_noise = 0.05 + next_unit_rand(s) * 0.65;
                p.inharmonicity = next_unit_rand(s) * 0.55;
                p.tremolo_depth = next_unit_rand(s) * 0.75;
                p.tremolo_rate_hz = 1.2 + next_unit_rand(s) * 7.5;
                p.room_mix = 0.08 + next_unit_rand(s) * 0.58;
            }
        }
        self.sync_mod_wheel_from_active();
    }

    /// Reset the active instrument back to its clean init patch.
    pub fn init_active_patch(&mut self) {
        let ki = kind_index(self.active_kind);
        self.preset_idx[ki] = 0;
        match self.active_kind {
            InstrumentKind::PolySynth => self.poly = PolySynthParams::default(),
            InstrumentKind::FmPluck => self.fm = FmPluckParams::default(),
            InstrumentKind::DrumKit => self.drum = DrumKitParams::default(),
            InstrumentKind::PlaygroundSynth => {
                self.midnight = PlaygroundSynthParams::default();
                self.xy_x = self.midnight.xy_x;
                self.xy_y = self.midnight.xy_y;
            }
            InstrumentKind::DrawbarOrgan => self.organ = DrawbarOrganParams::default(),
            InstrumentKind::AcidBass => self.bass = AcidBassParams::default(),
            InstrumentKind::AcousticKeys => self.keys = AcousticKeysParams::default(),
        }
        self.sync_mod_wheel_from_active();
    }

    pub fn switch_tab(&mut self, kind: InstrumentKind) -> Vec<EngineCommand> {
        let mut cmds = Vec::new();
        if self.active_kind == kind && self.synced_on_open {
            return cmds;
        }
        self.reset_active_notes_keep_recording();
        cmds.push(EngineCommand::PlaygroundAllNotesOff);
        cmds.push(EngineCommand::PlaygroundSetSequence {
            kind: self.sequence,
            playing: false,
        });
        self.seq_playing = false;
        self.active_kind = kind;
        if kind == InstrumentKind::DrumKit {
            self.sequence = PlaygroundSequenceKind::DrumGroove;
        } else if self.sequence == PlaygroundSequenceKind::DrumGroove {
            self.sequence = PlaygroundSequenceKind::MidnightPulseDrums;
        }
        self.sync_mod_wheel_from_active();
        if !self.recording {
            self.take_name = format!("{} Take {}", kind.short_name(), self.take_counter);
        }
        self.synced_on_open = true;
        cmds.push(EngineCommand::PlaygroundSetInstrument(Box::new(
            self.active_params(),
        )));
        cmds
    }

    /// Finalize the active recording buffer into a selectable session take.
    pub fn finalize_recording(&mut self) -> Option<usize> {
        if self.rec_left.is_empty() {
            return None;
        }
        let left = std::mem::take(&mut self.rec_left);
        let right = std::mem::take(&mut self.rec_right);
        let name = if self.take_name.trim().is_empty() {
            format!(
                "{} Take {}",
                self.active_kind.short_name(),
                self.take_counter
            )
        } else {
            self.take_name.trim().to_string()
        };
        let preview_asset = Arc::new(AudioAsset::from_stereo_i16(
            900_000 + self.take_counter as u64,
            name.clone(),
            self.rec_sample_rate.max(8_000),
            left.clone(),
            right.clone(),
        ));
        self.takes.push(PlaygroundTake {
            name,
            instrument_kind: self.active_kind,
            sample_rate: self.rec_sample_rate.max(8_000),
            left,
            right,
            preview_asset,
        });
        let idx = self.takes.len() - 1;
        self.selected_take = Some(idx);
        self.take_counter += 1;
        self.take_name = format!(
            "{} Take {}",
            self.active_kind.short_name(),
            self.take_counter
        );
        Some(idx)
    }

    /// Returns the currently selected take (or raw active recording if still recording).
    pub fn active_take_data(&self) -> Option<(String, Vec<i16>, Vec<i16>, u32)> {
        if let Some(idx) = self.selected_take {
            if let Some(t) = self.takes.get(idx) {
                return Some((
                    t.name.clone(),
                    t.left.clone(),
                    t.right.clone(),
                    t.sample_rate,
                ));
            }
        }
        if !self.rec_left.is_empty() {
            return Some((
                self.take_name.clone(),
                self.rec_left.clone(),
                self.rec_right.clone(),
                self.rec_sample_rate.max(8_000),
            ));
        }
        None
    }

    fn reset_active_notes_keep_recording(&mut self) {
        self.xy_hold = false;
        self.xy_note = None;
        self.key_hold = false;
        self.held_notes.clear();
        self.pressed_keys.clear();
        self.mouse_key_note = None;
        self.last_note_label = "READY".to_string();
    }

    pub fn reset_active_notes(&mut self) {
        self.reset_active_notes_keep_recording();
        self.seq_playing = false;
        self.preview_take_idx = None;
        self.synced_on_open = false;
    }
}

#[derive(Default)]
pub struct PlaygroundActions {
    pub commands: Vec<EngineCommand>,
    pub close_playground: bool,
    pub copy_recording_to_clipboard: Option<(String, Vec<i16>, Vec<i16>, u32)>,
    pub send_recording_to_project: Option<(String, Vec<i16>, Vec<i16>, u32)>,
    pub send_patch_to_new_track: Option<(String, InstrumentParams, Option<PlaygroundSequenceKind>)>,
    pub apply_patch_to_selected_track: Option<InstrumentParams>,
    pub export_recording_wav: Option<(String, Vec<i16>, Vec<i16>, u32)>,
    pub status_msg: Option<String>,
}

const KEY_MAP: [(Key, u8, &str); 24] = [
    (Key::Z, 0, "Z"),
    (Key::S, 1, "S"),
    (Key::X, 2, "X"),
    (Key::D, 3, "D"),
    (Key::C, 4, "C"),
    (Key::V, 5, "V"),
    (Key::G, 6, "G"),
    (Key::B, 7, "B"),
    (Key::H, 8, "H"),
    (Key::N, 9, "N"),
    (Key::J, 10, "J"),
    (Key::M, 11, "M"),
    (Key::Q, 12, "Q"),
    (Key::Num2, 13, "2"),
    (Key::W, 14, "W"),
    (Key::Num3, 15, "3"),
    (Key::E, 16, "E"),
    (Key::R, 17, "R"),
    (Key::Num5, 18, "5"),
    (Key::T, 19, "T"),
    (Key::Num6, 20, "6"),
    (Key::Y, 21, "Y"),
    (Key::Num7, 22, "7"),
    (Key::U, 23, "U"),
];

const ALL_KEY_LABELS: [(u8, &str); 24] = [
    (0, "Z"),
    (1, "S"),
    (2, "X"),
    (3, "D"),
    (4, "C"),
    (5, "V"),
    (6, "G"),
    (7, "B"),
    (8, "H"),
    (9, "N"),
    (10, "J"),
    (11, "M"),
    (12, "Q"),
    (13, "2"),
    (14, "W"),
    (15, "3"),
    (16, "E"),
    (17, "R"),
    (18, "5"),
    (19, "T"),
    (20, "6"),
    (21, "Y"),
    (22, "7"),
    (23, "U"),
];

const DRUM_KEYS: [(Key, DrumPadId, &str); 8] = [
    (Key::Z, DrumPadId::Kick, "Z"),
    (Key::X, DrumPadId::Snare, "X"),
    (Key::C, DrumPadId::Clap, "C"),
    (Key::V, DrumPadId::ClosedHat, "V"),
    (Key::B, DrumPadId::OpenHat, "B"),
    (Key::N, DrumPadId::Tom, "N"),
    (Key::M, DrumPadId::Rimshot, "M"),
    (Key::Comma, DrumPadId::Perc, ","),
];

fn kind_index(kind: InstrumentKind) -> usize {
    InstrumentKind::ALL
        .iter()
        .position(|&k| k == kind)
        .unwrap_or(0)
}

fn hardware_model_banner(kind: InstrumentKind) -> (&'static str, &'static str, usize) {
    match kind {
        InstrumentKind::PolySynth => (
            "MIDNIGHT // POLY-16",
            "16-VOICE ANALOG POLYPHONIC SYNTH",
            16,
        ),
        InstrumentKind::FmPluck => (
            "MIDNIGHT // DX-4 HYBRID",
            "4-OP FM & PHYSICAL STRING SYNTH",
            12,
        ),
        InstrumentKind::DrumKit => ("MIDNIGHT // TR-8 DRUMS", "8-VOICE ANALOG DRUM COMPUTER", 8),
        InstrumentKind::PlaygroundSynth => {
            ("MIDNIGHT // LAB-XY", "DUAL-MORPH VECTOR SYNTHESIZER", 8)
        }
        InstrumentKind::DrawbarOrgan => {
            ("MIDNIGHT // B-9 CONSOLE", "9-DRAWBAR TONEWHEEL ORGAN", 12)
        }
        InstrumentKind::AcidBass => ("MIDNIGHT // TB-24 ACID", "24DB LADDER MONO BASSLINE", 1),
        InstrumentKind::AcousticKeys => (
            "MIDNIGHT // EP-88 STAGE",
            "MODAL ELECTRIC & ACOUSTIC KEYS",
            12,
        ),
    }
}

fn mod_wheel_label(kind: InstrumentKind) -> &'static str {
    match kind {
        InstrumentKind::PolySynth => "MOD",
        InstrumentKind::FmPluck => "FB",
        InstrumentKind::PlaygroundSynth => "XY-Y",
        InstrumentKind::DrawbarOrgan => "VIB",
        InstrumentKind::AcidBass => "DRV",
        InstrumentKind::AcousticKeys => "TREM",
        InstrumentKind::DrumKit => "MOD",
    }
}

fn active_cutoff_hz(state: &PlaygroundState) -> Option<f32> {
    match state.active_kind {
        InstrumentKind::PolySynth => Some(state.poly.cutoff_hz),
        InstrumentKind::PlaygroundSynth => Some(state.midnight.filter_freq_hz),
        InstrumentKind::AcidBass => Some(state.bass.cutoff_hz),
        InstrumentKind::DrawbarOrgan => Some(state.organ.tone_hz),
        InstrumentKind::AcousticKeys => Some(state.keys.tone_hz),
        InstrumentKind::FmPluck | InstrumentKind::DrumKit => None,
    }
}

fn active_signal_stages(kind: InstrumentKind) -> [&'static str; 4] {
    match kind {
        InstrumentKind::PolySynth => ["VCO", "VCF", "ENV", "OUT"],
        InstrumentKind::FmPluck => ["4-OP", "FM", "ENV", "OUT"],
        InstrumentKind::DrumKit => ["PADS", "DRV", "MIX", "OUT"],
        InstrumentKind::PlaygroundSynth => ["OSC", "VCF", "FX", "OUT"],
        InstrumentKind::DrawbarOrgan => ["DRAW", "ROT", "DRV", "OUT"],
        InstrumentKind::AcidBass => ["VCO", "24dB", "AMP", "OUT"],
        InstrumentKind::AcousticKeys => ["MODL", "TREM", "ROOM", "OUT"],
    }
}

fn preset_names_for_kind(kind: InstrumentKind) -> Vec<&'static str> {
    match kind {
        InstrumentKind::PolySynth => PolySynthParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        InstrumentKind::FmPluck => FmPluckParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        InstrumentKind::DrumKit => DrumKitParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        InstrumentKind::PlaygroundSynth => PlaygroundSynthParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        InstrumentKind::DrawbarOrgan => DrawbarOrganParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        InstrumentKind::AcidBass => AcidBassParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        InstrumentKind::AcousticKeys => AcousticKeysParams::presets()
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
    }
}

fn load_preset_by_index(state: &mut PlaygroundState, idx: usize) -> bool {
    let ki = kind_index(state.active_kind);
    let loaded = match state.active_kind {
        InstrumentKind::PolySynth => {
            let list = PolySynthParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.poly = p.clone();
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
        InstrumentKind::FmPluck => {
            let list = FmPluckParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.fm = p.clone();
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
        InstrumentKind::DrumKit => {
            let list = DrumKitParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.drum = p.clone();
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
        InstrumentKind::PlaygroundSynth => {
            let list = PlaygroundSynthParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.midnight = *p;
                state.xy_x = p.xy_x;
                state.xy_y = p.xy_y;
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
        InstrumentKind::DrawbarOrgan => {
            let list = DrawbarOrganParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.organ = p.clone();
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
        InstrumentKind::AcidBass => {
            let list = AcidBassParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.bass = p.clone();
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
        InstrumentKind::AcousticKeys => {
            let list = AcousticKeysParams::presets();
            if let Some((_, p)) = list.get(idx) {
                state.keys = p.clone();
                state.preset_idx[ki] = idx;
                true
            } else {
                false
            }
        }
    };
    if loaded {
        state.sync_mod_wheel_from_active();
    }
    loaded
}

#[allow(clippy::too_many_arguments)]
pub fn show_playground(
    ui: &mut Ui,
    ctx: &egui::Context,
    state: &mut PlaygroundState,
    telemetry: &EngineTelemetry,
    sample_rate: u32,
    clipboard_clip_name: Option<&str>,
    has_selected_track: bool,
) -> PlaygroundActions {
    let mut act = PlaygroundActions::default();
    let pg_tel = &telemetry.playground;

    // Ensure engine matches active instrument tab on open
    if !state.synced_on_open {
        state.synced_on_open = true;
        state.sync_mod_wheel_from_active();
        act.commands
            .push(EngineCommand::PlaygroundSetInstrument(Box::new(
                state.active_params(),
            )));
    }

    // Decay drum pad hit flash smoothly
    for f in &mut state.drum_flash {
        *f = (*f - 0.08).max(0.0);
    }

    // Sync preview stop when engine finishes playing take
    if state.preview_take_idx.is_some() && !pg_tel.preview_playing {
        state.preview_take_idx = None;
    }

    // Handle QWERTY performance keys when not typing
    if !ctx.wants_keyboard_input() {
        let cmd_held = ctx.input(|i| i.modifiers.command || i.modifiers.ctrl);
        if !cmd_held {
            if state.active_kind == InstrumentKind::DrumKit {
                ctx.input(|i| {
                    for (idx, &(key, pad, _)) in DRUM_KEYS.iter().enumerate() {
                        if i.key_pressed(key) {
                            state.selected_drum_pad = pad;
                            state.drum_flash[idx] = 1.0;
                            state.last_midi_note = Some(pad.default_midi_note());
                            state.last_note_label = pad.name().to_string();
                            act.commands.push(EngineCommand::PlaygroundTriggerDrumPad {
                                pad,
                                velocity: state.key_velocity.clamp(0.25, 1.0),
                            });
                        }
                    }
                });
            } else {
                let base_midi = ((state.base_octave as i32 + 1) * 12).clamp(12, 96) as u8;
                let vel = state.key_velocity.clamp(0.20, 1.0);
                ctx.input(|i| {
                    if i.key_pressed(Key::OpenBracket) {
                        state.base_octave = (state.base_octave - 1).max(0);
                    }
                    if i.key_pressed(Key::CloseBracket) {
                        state.base_octave = (state.base_octave + 1).min(6);
                    }
                    for &(key, offset, _) in &KEY_MAP {
                        let note = (base_midi + offset).min(127);
                        if i.key_down(key) && !state.pressed_keys.contains_key(&key) {
                            state.pressed_keys.insert(key, note);
                            state.last_midi_note = Some(note);
                            state.last_note_label = midi_note_name(note);
                            if state.key_hold && !state.held_notes.contains(&note) {
                                state.held_notes.push(note);
                            }
                            act.commands.push(EngineCommand::PlaygroundNoteOn {
                                note,
                                velocity: vel,
                            });
                        } else if !i.key_down(key) {
                            if let Some(old_note) = state.pressed_keys.remove(&key) {
                                if !state.key_hold || !state.held_notes.contains(&old_note) {
                                    act.commands
                                        .push(EngineCommand::PlaygroundNoteOff { note: old_note });
                                }
                            }
                        }
                    }
                });
            }
        }
    }

    // ==================== TOP STUDIO SYNTH RACK BAR ====================
    let accent = instrument_accent(state.active_kind);
    egui::Frame::NONE
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("STUDIO SYNTH RACK")
                        .size(10.5)
                        .strong()
                        .color(SILKSCREEN_DIM),
                );
                ui.separator();

                for kind in InstrumentKind::ALL {
                    let k_acc = instrument_accent(kind);
                    let active = state.active_kind == kind;
                    if rack_tab_button(ui, kind, active, k_acc).clicked() {
                        act.commands.extend(state.switch_tab(kind));
                        act.status_msg = Some(format!("Switched synth rack to {}", kind.name()));
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            egui::RichText::new("<- Main Project")
                                .size(11.0)
                                .strong()
                                .color(ACCENT_CYAN),
                        )
                        .clicked()
                    {
                        act.close_playground = true;
                    }
                    badge_pill(
                        ui,
                        &format!("Voices: {}", pg_tel.active_voices),
                        if pg_tel.active_voices > 0 {
                            ACCENT_EMERALD
                        } else {
                            TEXT_MUTED
                        },
                    );
                });
            });
        });

    ui.add_space(6.0);

    // ==================== FULL-VIEWPORT 2-COLUMN WORKSPACE ====================
    let avail_w = ui.available_width().max(840.0);
    let avail_h = ui.available_height().max(540.0);
    let right_bay_w = (avail_w * 0.29).clamp(305.0, 390.0);
    let left_w = (avail_w - right_bay_w - 10.0).max(560.0);
    let inner_w = (left_w - 56.0).max(500.0);
    let analyzer_h = (avail_h * 0.145).clamp(96.0, 126.0);
    let keybed_h = (avail_h * 0.25).clamp(176.0, 224.0);
    let wheel_h = (keybed_h - 84.0).clamp(94.0, 142.0);
    let (model_name, model_sub, max_voices) = hardware_model_banner(state.active_kind);

    egui::ScrollArea::vertical()
        .id_salt("playground_main_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                // --- LEFT: UNIFIED PHYSICAL HARDWARE SYNTHESIZER CHASSIS ---
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    let finish = finish_for_instrument(state.active_kind);

                    synth_chassis(ui, finish, accent, |ui| {
                        ui.set_width(inner_w);
                        let mut params_changed = false;

                        // Integrated Hardware Faceplate Header
                        let preset_names = preset_names_for_kind(state.active_kind);
                        let ki = kind_index(state.active_kind);
                        let cur_pi =
                            state.preset_idx[ki].min(preset_names.len().saturating_sub(1));
                        let cur_patch_name = preset_names
                            .get(cur_pi)
                            .copied()
                            .unwrap_or("CUSTOM PATCH");

                        ui.horizontal_wrapped(|ui| {
                            // Power LED + silkscreen model plate
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    let (led_r, _) =
                                        ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                                    let lp = ui.painter();
                                    lp.circle_filled(
                                        led_r.center(),
                                        4.2,
                                        Color32::from_rgba_unmultiplied(
                                            accent.r(),
                                            accent.g(),
                                            accent.b(),
                                            70,
                                        ),
                                    );
                                    lp.circle_filled(led_r.center(), 2.2, accent);
                                    ui.label(
                                        egui::RichText::new(model_name)
                                            .size(13.0)
                                            .monospace()
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(model_sub)
                                        .size(8.2)
                                        .monospace()
                                        .color(SILKSCREEN_DIM),
                                );
                            });

                            ui.add_space(6.0);

                            // Preset Stepper < [OLED PATCH SCREEN] >
                            let preset_count = preset_names.len();
                            if ui
                                .add_sized(
                                    Vec2::new(22.0, 38.0),
                                    egui::Button::new(
                                        egui::RichText::new("<").monospace().strong(),
                                    )
                                    .fill(CHASSIS_WELL)
                                    .stroke(Stroke::new(1.0_f32, BORDER)),
                                )
                                .on_hover_text("Previous patch")
                                .clicked()
                                && preset_count > 0
                            {
                                let prev = if cur_pi == 0 {
                                    preset_count - 1
                                } else {
                                    cur_pi - 1
                                };
                                params_changed |= load_preset_by_index(state, prev);
                            }

                            let screen_w = (inner_w - 570.0).clamp(178.0, 265.0);
                            let oled_subtitle =
                                format!("{}V · CLICK FOR BANK ({})", max_voices, preset_count);
                            let oled_resp = synth_oled_patch_screen(
                                ui,
                                OledPatchInfo {
                                    patch_num: cur_pi + 1,
                                    patch_name: cur_patch_name,
                                    subtitle: &oled_subtitle,
                                    active_voices: pg_tel.active_voices as usize,
                                    max_voices,
                                    accent,
                                    width: screen_w,
                                },
                            );
                            let popup_id = ui.make_persistent_id("pg_oled_patch_bank_popup");
                            if oled_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(popup_id));
                            }
                            egui::popup_below_widget(
                                ui,
                                popup_id,
                                &oled_resp,
                                egui::PopupCloseBehavior::CloseOnClick,
                                |ui| {
                                    ui.set_min_width(screen_w.max(190.0));
                                    egui::ScrollArea::vertical().max_height(260.0).show(
                                        ui,
                                        |ui| {
                                            for (i, pname) in preset_names.iter().enumerate() {
                                                let txt = format!("{:02}  {}", i + 1, pname);
                                                if ui
                                                    .selectable_label(cur_pi == i, txt)
                                                    .clicked()
                                                {
                                                    params_changed |=
                                                        load_preset_by_index(state, i);
                                                }
                                            }
                                        },
                                    );
                                },
                            );

                            if ui
                                .add_sized(
                                    Vec2::new(22.0, 38.0),
                                    egui::Button::new(
                                        egui::RichText::new(">").monospace().strong(),
                                    )
                                    .fill(CHASSIS_WELL)
                                    .stroke(Stroke::new(1.0_f32, BORDER)),
                                )
                                .on_hover_text("Next patch")
                                .clicked()
                                && preset_count > 0
                            {
                                let next = (cur_pi + 1) % preset_count;
                                params_changed |= load_preset_by_index(state, next);
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let seq_lbl = if state.seq_playing {
                                        "STOP RIFF"
                                    } else {
                                        "PLAY RIFF"
                                    };
                                    if synth_led_button(
                                        ui,
                                        seq_lbl,
                                        state.seq_playing,
                                        ACCENT_EMERALD,
                                    )
                                    .clicked()
                                    {
                                        state.seq_playing = !state.seq_playing;
                                        act.commands.push(EngineCommand::PlaygroundSetSequence {
                                            kind: state.sequence,
                                            playing: state.seq_playing,
                                        });
                                    }
                                    egui::ComboBox::from_id_salt("pg_seq_combo")
                                        .width(126.0)
                                        .selected_text(state.sequence.name())
                                        .show_ui(ui, |ui| {
                                            for sk in PlaygroundSequenceKind::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut state.sequence,
                                                        sk,
                                                        sk.name(),
                                                    )
                                                    .changed()
                                                    && state.seq_playing
                                                {
                                                    act.commands.push(
                                                        EngineCommand::PlaygroundSetSequence {
                                                            kind: state.sequence,
                                                            playing: true,
                                                        },
                                                    );
                                                }
                                            }
                                        });
                                    if ui
                                        .add_enabled(
                                            has_selected_track,
                                            egui::Button::new(
                                                egui::RichText::new("APPLY").size(9.5).strong(),
                                            ),
                                        )
                                        .on_hover_text("Apply current patch to selected track")
                                        .clicked()
                                    {
                                        act.apply_patch_to_selected_track =
                                            Some(state.active_params());
                                    }
                                    if ui
                                        .button(
                                            egui::RichText::new("+ TRACK").size(9.5).strong(),
                                        )
                                        .on_hover_text(
                                            "Create a new MIDI track in Main Project with this patch",
                                        )
                                        .clicked()
                                    {
                                        let seq_opt = if state.seq_playing {
                                            Some(state.sequence)
                                        } else {
                                            None
                                        };
                                        act.send_patch_to_new_track = Some((
                                            state.active_kind.name().to_string(),
                                            state.active_params(),
                                            seq_opt,
                                        ));
                                    }
                                },
                            );
                        });

                        // Thin glowing sequence LED progress strip
                        if state.seq_playing {
                            ui.add_space(4.0);
                            let (bar_r, _) = ui.allocate_exact_size(
                                Vec2::new(inner_w, 3.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(bar_r, CornerRadius::same(2), OLED_BG);
                            ui.painter().rect_filled(
                                Rect::from_min_size(
                                    bar_r.min,
                                    Vec2::new(
                                        bar_r.width() * pg_tel.seq_progress.clamp(0.0, 1.0),
                                        bar_r.height(),
                                    ),
                                ),
                                CornerRadius::same(2),
                                ACCENT_EMERALD,
                            );
                        }

                        ui.add_space(7.0);
                        draw_chassis_groove(ui);
                        ui.add_space(7.0);

                        // Full-width instrument parameter bays
                        params_changed |= match state.active_kind {
                            InstrumentKind::PolySynth => show_polysynth_tab(ui, state, inner_w),
                            InstrumentKind::FmPluck => show_fm_tab(ui, state, inner_w),
                            InstrumentKind::DrumKit => {
                                let (pc, drum_cmds) = show_drum_tab(ui, state, inner_w);
                                act.commands.extend(drum_cmds);
                                pc
                            }
                            InstrumentKind::PlaygroundSynth => {
                                let (pc, xy_cmds) = show_midnight_tab(ui, state, inner_w);
                                act.commands.extend(xy_cmds);
                                pc
                            }
                            InstrumentKind::DrawbarOrgan => show_organ_tab(ui, state, inner_w),
                            InstrumentKind::AcidBass => show_bass_tab(ui, state, inner_w),
                            InstrumentKind::AcousticKeys => show_keys_tab(ui, state, inner_w),
                        };

                        // ==================== LIVE FREQUENCY & SIGNAL ANALYZER DECK ====================
                        ui.add_space(8.0);
                        draw_chassis_groove(ui);
                        ui.add_space(7.0);

                        let spec_w = ((inner_w - 12.0) * 0.50).max(220.0);
                        let freq_w = ((inner_w - 12.0) * 0.25).max(125.0);
                        let flow_w = (inner_w - 12.0 - spec_w - freq_w).max(125.0);
                        let level_norm = pg_tel
                            .peak_l
                            .max(pg_tel.peak_r)
                            .max(midnight_dsp::math::db_to_linear(
                                telemetry.master_meter.peak_l_db,
                            ))
                            .clamp(0.0, 1.0);
                        let rms_db = 0.5
                            * (telemetry.master_meter.rms_l_db + telemetry.master_meter.rms_r_db);
                        let cutoff_hz = active_cutoff_hz(state);

                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            draw_oled_spectrum(
                                ui,
                                &telemetry.spectrum_bars,
                                &mut state.spectrum_peaks,
                                cutoff_hz,
                                accent,
                                Vec2::new(spec_w, analyzer_h),
                            );
                            draw_oled_frequency_monitor(
                                ui,
                                &telemetry.tuner,
                                state.last_midi_note,
                                state.key_velocity,
                                accent,
                                Vec2::new(freq_w, analyzer_h),
                            );
                            draw_oled_signal_flow(
                                ui,
                                SignalFlowInfo {
                                    stage_labels: active_signal_stages(state.active_kind),
                                    level_norm,
                                    active_voices: pg_tel.active_voices as usize,
                                    max_voices,
                                    lufs: telemetry.master_meter.momentary_lufs,
                                    rms_db,
                                    correlation: telemetry.master_meter.correlation,
                                    accent,
                                },
                                Vec2::new(flow_w, analyzer_h),
                            );
                        });

                        // ==================== INTEGRATED TALL 3D KEYBED & HOLD/WHEELS ====================
                        if state.active_kind != InstrumentKind::DrumKit {
                            ui.add_space(8.0);
                            draw_chassis_groove(ui);
                            ui.add_space(5.0);

                            let base_midi =
                                ((state.base_octave as i32 + 1) * 12).clamp(12, 96) as u8;
                            let top_midi = (base_midi + 23).min(127);
                            let (scale_name, scale_mask) =
                                SCALE_GUIDES[state.scale_guide_idx.min(SCALE_GUIDES.len() - 1)];

                            // Silkscreen range/frequency telemetry header above keybed
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "RANGE: {}–{} ({:.1} – {:.1} Hz)",
                                        midi_note_name(base_midi),
                                        midi_note_name(top_midi),
                                        midi_to_freq(base_midi),
                                        midi_to_freq(top_midi),
                                    ))
                                    .size(9.0)
                                    .monospace()
                                    .color(SILKSCREEN),
                                );
                                ui.separator();
                                ui.label(
                                    egui::RichText::new(format!("SCALE: {}", scale_name))
                                        .size(9.0)
                                        .monospace()
                                        .color(if scale_mask.is_some() {
                                            accent
                                        } else {
                                            SILKSCREEN_DIM
                                        }),
                                );
                                if state.key_hold || !state.held_notes.is_empty() {
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "HOLD: {} NOTES",
                                            state.held_notes.len()
                                        ))
                                        .size(9.0)
                                        .monospace()
                                        .color(ACCENT_EMERALD),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new("KEYS: Z..M / Q..U  ·  [ / ] OCT")
                                                .size(8.8)
                                                .monospace()
                                                .color(SILKSCREEN_DIM),
                                        );
                                    },
                                );
                            });
                            ui.add_space(4.0);

                            ui.horizontal_top(|ui| {
                                // Left Wheel Housing (Octave selector + HOLD latch + VEL & MOD 3D wheels)
                                egui::Frame::NONE
                                    .fill(CHASSIS_WELL)
                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(10, 12, 18)))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(6, 5))
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.set_width(82.0);
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .small_button("−")
                                                    .on_hover_text("Octave down ([)")
                                                    .clicked()
                                                {
                                                    state.base_octave =
                                                        (state.base_octave - 1).max(0);
                                                }
                                                egui::Frame::NONE
                                                    .fill(OLED_BG)
                                                    .stroke(Stroke::new(
                                                        0.8_f32,
                                                        Color32::from_rgb(32, 40, 56),
                                                    ))
                                                    .corner_radius(CornerRadius::same(3))
                                                    .inner_margin(Margin::symmetric(4, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(midi_note_name(
                                                                base_midi,
                                                            ))
                                                            .size(9.5)
                                                            .monospace()
                                                            .color(accent),
                                                        );
                                                    });
                                                if ui
                                                    .small_button("+")
                                                    .on_hover_text("Octave up (])")
                                                    .clicked()
                                                {
                                                    state.base_octave =
                                                        (state.base_octave + 1).min(6);
                                                }
                                            });
                                            ui.add_space(3.0);
                                            ui.vertical_centered(|ui| {
                                                if synth_led_button(
                                                    ui,
                                                    if state.key_hold {
                                                        "HOLD ON"
                                                    } else {
                                                        "HOLD"
                                                    },
                                                    state.key_hold,
                                                    ACCENT_EMERALD,
                                                )
                                                .on_hover_text(
                                                    "Latch notes to build chords (click held key again to release)",
                                                )
                                                .clicked()
                                                {
                                                    if state.key_hold {
                                                        act.commands
                                                            .extend(state.release_held_notes());
                                                    } else {
                                                        state.key_hold = true;
                                                    }
                                                }
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.add_space(4.0);
                                                synth_wheel(
                                                    ui,
                                                    "VEL",
                                                    &mut state.key_velocity,
                                                    0.20..=1.0,
                                                    0.88,
                                                    accent,
                                                    wheel_h,
                                                );
                                                if synth_wheel(
                                                    ui,
                                                    mod_wheel_label(state.active_kind),
                                                    &mut state.mod_wheel,
                                                    0.0..=1.0,
                                                    0.0,
                                                    ACCENT_AMBER,
                                                    wheel_h,
                                                ) && state
                                                    .apply_mod_wheel_to_active(&mut act.commands)
                                                {
                                                    params_changed = true;
                                                }
                                            });
                                        });
                                    });

                                ui.add_space(6.0);

                                // 3D Sculpted 2-Octave Keybed with scale markers & HOLD highlights
                                ui.vertical(|ui| {
                                    let mut pressed: Vec<u8> =
                                        state.pressed_keys.values().copied().collect();
                                    for &hn in &state.held_notes {
                                        if !pressed.contains(&hn) {
                                            pressed.push(hn);
                                        }
                                    }
                                    let (ons, offs) = synth_keybed(
                                        ui,
                                        KeybedConfig {
                                            base_midi,
                                            accent,
                                            velocity: state.key_velocity,
                                            key_labels: &ALL_KEY_LABELS,
                                            height: keybed_h,
                                            scale_mask,
                                        },
                                        &pressed,
                                        &mut state.mouse_key_note,
                                        &mut state.last_note_label,
                                    );
                                    for note in offs {
                                        if !state.key_hold || !state.held_notes.contains(&note) {
                                            act.commands
                                                .push(EngineCommand::PlaygroundNoteOff { note });
                                        }
                                    }
                                    for (note, velocity) in ons {
                                        state.last_midi_note = Some(note);
                                        if state.key_hold {
                                            if let Some(pos) =
                                                state.held_notes.iter().position(|&n| n == note)
                                            {
                                                state.held_notes.remove(pos);
                                                act.commands.push(
                                                    EngineCommand::PlaygroundNoteOff { note },
                                                );
                                            } else {
                                                state.held_notes.push(note);
                                                act.commands.push(
                                                    EngineCommand::PlaygroundNoteOn {
                                                        note,
                                                        velocity,
                                                    },
                                                );
                                            }
                                        } else {
                                            act.commands.push(EngineCommand::PlaygroundNoteOn {
                                                note,
                                                velocity,
                                            });
                                        }
                                    }
                                });
                            });
                        }

                        if params_changed {
                            act.commands.push(EngineCommand::PlaygroundSetInstrument(
                                Box::new(state.active_params()),
                            ));
                        }
                    });
                });

                ui.add_space(8.0);

                // --- RIGHT: FULL-HEIGHT 3-UNIT 19-INCH STUDIO OUTBOARD RACK ---
                ui.vertical(|ui| {
                    ui.set_width(right_bay_w);

                    // Rack Unit 1: CRT Oscilloscope, Stereo Vectorscope & Meters
                    rack_unit(ui, "CRT OSCILLOSCOPE & VECTORSCOPE", accent, |ui| {
                        let rack_inner = (right_bay_w - 34.0).max(200.0);
                        let vec_sz = 92.0_f32;
                        let meter_w = 22.0_f32;
                        let scope_w = (rack_inner - vec_sz - meter_w - 10.0).max(110.0);

                        let has_master_scope = telemetry
                            .scope_l
                            .iter()
                            .any(|&s| s.abs() > 1e-4);
                        let scope_slice: &[f32] = if has_master_scope {
                            &telemetry.scope_l
                        } else {
                            &pg_tel.scope
                        };

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            draw_crt_oscilloscope(
                                ui,
                                scope_slice,
                                accent,
                                Vec2::new(scope_w, vec_sz),
                            );
                            draw_crt_vectorscope(
                                ui,
                                &telemetry.scope_l,
                                &telemetry.scope_r,
                                accent,
                                Vec2::new(vec_sz, vec_sz),
                            );
                            let pk_l = midnight_dsp::math::linear_to_db(pg_tel.peak_l)
                                .max(telemetry.master_meter.peak_l_db);
                            let pk_r = midnight_dsp::math::linear_to_db(pg_tel.peak_r)
                                .max(telemetry.master_meter.peak_r_db);
                            stereo_meter_bar(
                                ui,
                                pk_l,
                                pk_r,
                                pk_l > -0.2 || pk_r > -0.2 || telemetry.master_meter.clipped,
                                meter_w,
                                vec_sz,
                            );
                        });

                        ui.add_space(4.0);
                        egui::Frame::NONE
                            .fill(OLED_BG)
                            .stroke(Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 56)))
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(Margin::symmetric(6, 3))
                            .show(ui, |ui| {
                                ui.set_width(rack_inner - 12.0);
                                let lufs = telemetry.master_meter.momentary_lufs;
                                let lufs_txt = if lufs <= -70.0 {
                                    "-∞".to_string()
                                } else {
                                    format!("{lufs:+.1}")
                                };
                                let pk_max = midnight_dsp::math::linear_to_db(
                                    pg_tel.peak_l.max(pg_tel.peak_r),
                                )
                                .max(
                                    telemetry
                                        .master_meter
                                        .peak_l_db
                                        .max(telemetry.master_meter.peak_r_db),
                                );
                                let pk_txt = if pk_max <= -70.0 {
                                    "-∞".to_string()
                                } else {
                                    format!("{pk_max:.1}dB")
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("PK {pk_txt}"))
                                            .size(8.8)
                                            .monospace()
                                            .color(SILKSCREEN),
                                    );
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(format!("LUFS {lufs_txt}"))
                                            .size(8.8)
                                            .monospace()
                                            .color(SILKSCREEN_DIM),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "CPU {:.1}%",
                                                    telemetry.cpu_load_pct
                                                ))
                                                .size(8.8)
                                                .monospace()
                                                .color(accent),
                                            );
                                        },
                                    );
                                });
                            });
                    });

                    ui.add_space(8.0);

                    // Rack Unit 2: Hardware Audio Recorder & Project Transfer Deck
                    rack_unit(ui, "RECORDER & PROJECT DECK", ACCENT_ROSE, |ui| {
                        let rec_secs = if state.recording {
                            state.rec_left.len() as f32 / state.rec_sample_rate.max(1) as f32
                        } else if let Some(idx) = state.selected_take {
                            state
                                .takes
                                .get(idx)
                                .map(|t| t.duration_secs())
                                .unwrap_or(0.0)
                        } else {
                            state.rec_left.len() as f32 / state.rec_sample_rate.max(1) as f32
                        };

                        ui.horizontal(|ui| {
                            let rec_lbl = if state.recording { "STOP REC" } else { "REC" };
                            if synth_led_button(ui, rec_lbl, state.recording, ACCENT_ROSE).clicked()
                            {
                                if state.recording {
                                    state.recording = false;
                                    act.commands.push(EngineCommand::PlaygroundSetRecording(false));
                                    if let Some(t_idx) = state.finalize_recording() {
                                        let tname = state.takes[t_idx].name.clone();
                                        let dur = state.takes[t_idx].duration_secs();
                                        act.status_msg = Some(format!(
                                            "Recorded '{tname}' ({dur:.1}s) — click Copy or Send to Project"
                                        ));
                                    }
                                } else {
                                    state.rec_left.clear();
                                    state.rec_right.clear();
                                    state.rec_sample_rate = sample_rate.max(8_000);
                                    state.preview_take_idx = None;
                                    act.commands.push(EngineCommand::PlaygroundPreviewTake(None));
                                    state.recording = true;
                                    act.commands.push(EngineCommand::PlaygroundSetRecording(true));
                                    act.status_msg = Some(format!(
                                        "Recording {} audio (up to 60s)...",
                                        state.active_kind.name()
                                    ));
                                }
                            }

                            egui::Frame::NONE
                                .fill(OLED_BG)
                                .stroke(Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 56)))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(7, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{rec_secs:04.1}s / 60s"))
                                            .size(11.0)
                                            .monospace()
                                            .color(if state.recording {
                                                ACCENT_ROSE
                                            } else {
                                                TEXT_PRIMARY
                                            }),
                                    );
                                });
                        });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("TAKE:")
                                    .size(9.5)
                                    .monospace()
                                    .color(SILKSCREEN_DIM),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut state.take_name)
                                    .desired_width(ui.available_width() - 2.0),
                            );
                        });

                        ui.add_space(4.0);
                        let wf_w = (right_bay_w - 34.0).max(180.0);
                        let preview_samples: &[i16] = if state.recording {
                            &state.rec_left
                        } else if let Some(idx) = state.selected_take {
                            state
                                .takes
                                .get(idx)
                                .map(|t| t.left.as_slice())
                                .unwrap_or(&[])
                        } else {
                            &state.rec_left
                        };
                        let play_prog = if state.preview_take_idx == state.selected_take
                            && pg_tel.preview_playing
                        {
                            Some(pg_tel.preview_progress)
                        } else {
                            None
                        };
                        draw_take_waveform(
                            ui,
                            wf_w,
                            70.0,
                            preview_samples,
                            if state.recording {
                                ACCENT_ROSE
                            } else {
                                ACCENT_EMERALD
                            },
                            play_prog,
                        );

                        let has_take = state.selected_take.is_some() || !state.rec_left.is_empty();
                        let can_act = has_take && !state.recording;
                        ui.add_space(5.0);

                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    can_act,
                                    egui::Button::new(
                                        egui::RichText::new("Copy (Ctrl+C)")
                                            .size(11.0)
                                            .strong()
                                            .color(if can_act { BG_DARKEST } else { TEXT_MUTED }),
                                    )
                                    .fill(if can_act { ACCENT_CYAN } else { CHASSIS_WELL })
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .on_hover_text(
                                    "Copy recording to clipboard — switch to Main Project and press Ctrl+V to paste",
                                )
                                .clicked()
                            {
                                act.copy_recording_to_clipboard = state.active_take_data();
                            }

                            if ui
                                .add_enabled(
                                    can_act,
                                    egui::Button::new(
                                        egui::RichText::new("Send to Project")
                                            .size(11.0)
                                            .strong()
                                            .color(if can_act { BG_DARKEST } else { TEXT_MUTED }),
                                    )
                                    .fill(if can_act { ACCENT_EMERALD } else { CHASSIS_WELL })
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .on_hover_text(
                                    "Immediately place this recording on the Main Project timeline",
                                )
                                .clicked()
                            {
                                act.send_recording_to_project = state.active_take_data();
                            }
                        });

                        ui.horizontal(|ui| {
                            let sel_take = state.selected_take.and_then(|i| state.takes.get(i));
                            let is_prev = state.preview_take_idx == state.selected_take
                                && state.preview_take_idx.is_some();
                            if ui
                                .add_enabled(
                                    sel_take.is_some() && !state.recording,
                                    egui::Button::new(if is_prev { "Stop" } else { "Preview" }),
                                )
                                .clicked()
                            {
                                if is_prev {
                                    state.preview_take_idx = None;
                                    act.commands.push(EngineCommand::PlaygroundPreviewTake(None));
                                } else if let Some(t) = sel_take {
                                    state.preview_take_idx = state.selected_take;
                                    act.commands.push(EngineCommand::PlaygroundPreviewTake(Some(
                                        Arc::clone(&t.preview_asset),
                                    )));
                                }
                            }
                            if ui
                                .add_enabled(can_act, egui::Button::new("Save WAV"))
                                .clicked()
                            {
                                act.export_recording_wav = state.active_take_data();
                            }
                            if ui
                                .add_enabled(can_act, egui::Button::new("Delete"))
                                .clicked()
                            {
                                if let Some(idx) = state.selected_take.take() {
                                    if state.preview_take_idx == Some(idx) {
                                        state.preview_take_idx = None;
                                        act.commands
                                            .push(EngineCommand::PlaygroundPreviewTake(None));
                                    }
                                    if idx < state.takes.len() {
                                        state.takes.remove(idx);
                                    }
                                    state.selected_take = if state.takes.is_empty() {
                                        None
                                    } else {
                                        Some(idx.min(state.takes.len() - 1))
                                    };
                                } else {
                                    state.rec_left.clear();
                                    state.rec_right.clear();
                                }
                            }
                        });

                        if let Some(cb) = clipboard_clip_name {
                            ui.add_space(4.0);
                            badge_pill(ui, &format!("Clipboard: '{cb}'"), ACCENT_CYAN);
                        }

                        if !state.takes.is_empty() {
                            ui.add_space(4.0);
                            draw_chassis_groove(ui);
                            ui.add_space(3.0);
                            ui.label(
                                egui::RichText::new(format!("SESSION TAKES ({})", state.takes.len()))
                                    .size(9.5)
                                    .monospace()
                                    .strong()
                                    .color(SILKSCREEN_DIM),
                            );
                            let mut pick = state.selected_take;
                            egui::ScrollArea::vertical()
                                .id_salt("pg_takes_scroll")
                                .max_height(130.0)
                                .show(ui, |ui| {
                                    for (i, t) in state.takes.iter().enumerate() {
                                        let sel = pick == Some(i);
                                        let t_acc = instrument_accent(t.instrument_kind);
                                        let lbl = format!(
                                            "{}  ({:.1}s · {})",
                                            t.name,
                                            t.duration_secs(),
                                            t.instrument_kind.short_name()
                                        );
                                        if ui
                                            .selectable_label(
                                                sel,
                                                egui::RichText::new(lbl).size(10.5).color(if sel {
                                                    TEXT_PRIMARY
                                                } else {
                                                    t_acc
                                                }),
                                            )
                                            .clicked()
                                        {
                                            pick = Some(i);
                                        }
                                    }
                                });
                            state.selected_take = pick;
                        }
                    });

                    ui.add_space(8.0);

                    // Rack Unit 3: Synth Performance Utilities, Scale Guide & DSP Telemetry
                    rack_unit(ui, "PERFORMANCE & ENGINE DECK", ACCENT_VIOLET, |ui| {
                        let rack_inner = (right_bay_w - 34.0).max(200.0);
                        ui.horizontal(|ui| {
                            if synth_led_button(ui, "MUTATE", false, ACCENT_VIOLET)
                                .on_hover_text("Generate a musical random variation of this patch")
                                .clicked()
                            {
                                state.mutate_active_patch();
                                act.commands.push(EngineCommand::PlaygroundSetInstrument(
                                    Box::new(state.active_params()),
                                ));
                                act.status_msg = Some(format!(
                                    "Mutated {} patch parameters",
                                    state.active_kind.name()
                                ));
                            }
                            if synth_led_button(ui, "INIT", false, ACCENT_CYAN)
                                .on_hover_text("Reset current instrument to default init patch")
                                .clicked()
                            {
                                state.init_active_patch();
                                act.commands.push(EngineCommand::PlaygroundSetInstrument(
                                    Box::new(state.active_params()),
                                ));
                                act.status_msg = Some(format!(
                                    "Reset {} to init patch",
                                    state.active_kind.name()
                                ));
                            }
                            if synth_led_button(
                                ui,
                                "PANIC",
                                !state.held_notes.is_empty(),
                                ACCENT_ROSE,
                            )
                            .on_hover_text("Stop all active and latched notes immediately")
                            .clicked()
                            {
                                state.held_notes.clear();
                                state.pressed_keys.clear();
                                state.mouse_key_note = None;
                                state.key_hold = false;
                                state.xy_hold = false;
                                state.xy_note = None;
                                act.commands.push(EngineCommand::PlaygroundAllNotesOff);
                                act.status_msg = Some("All notes off (PANIC)".to_string());
                            }
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("SCALE GUIDE:")
                                    .size(9.2)
                                    .monospace()
                                    .color(SILKSCREEN_DIM),
                            );
                            let cur_scale = SCALE_GUIDES
                                .get(state.scale_guide_idx)
                                .map(|(n, _)| *n)
                                .unwrap_or("Off (Chromatic)");
                            egui::ComboBox::from_id_salt("pg_scale_guide_combo")
                                .width((rack_inner - 90.0).max(110.0))
                                .selected_text(cur_scale)
                                .show_ui(ui, |ui| {
                                    for (i, (sname, _)) in SCALE_GUIDES.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut state.scale_guide_idx,
                                            i,
                                            *sname,
                                        );
                                    }
                                });
                        });

                        ui.add_space(6.0);
                        // Compact DSP Engine Telemetry OLED
                        egui::Frame::NONE
                            .fill(OLED_BG)
                            .stroke(Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 56)))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_width(rack_inner - 16.0);
                                let last_freq_txt = match state.last_midi_note {
                                    Some(n) => {
                                        format!("{} ({:.1} Hz)", midi_note_name(n), midi_to_freq(n))
                                    }
                                    None => state.last_note_label.clone(),
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("BACKEND")
                                            .size(8.6)
                                            .monospace()
                                            .color(SILKSCREEN_DIM),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(telemetry.backend_name)
                                                    .size(8.8)
                                                    .monospace()
                                                    .color(TEXT_PRIMARY),
                                            );
                                        },
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("SR / BUF")
                                            .size(8.6)
                                            .monospace()
                                            .color(SILKSCREEN_DIM),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} Hz / {} spl",
                                                    sample_rate, telemetry.buffer_size
                                                ))
                                                .size(8.8)
                                                .monospace()
                                                .color(SILKSCREEN),
                                            );
                                        },
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("VOICES / CPU")
                                            .size(8.6)
                                            .monospace()
                                            .color(SILKSCREEN_DIM),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}/{}  ·  {:.1}%",
                                                    pg_tel.active_voices,
                                                    max_voices,
                                                    telemetry.cpu_load_pct
                                                ))
                                                .size(8.8)
                                                .monospace()
                                                .color(accent),
                                            );
                                        },
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("LAST NOTE")
                                            .size(8.6)
                                            .monospace()
                                            .color(SILKSCREEN_DIM),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(last_freq_txt)
                                                    .size(8.8)
                                                    .monospace()
                                                    .color(ACCENT_EMERALD),
                                            );
                                        },
                                    );
                                });
                            });
                    });
                });
            });
        });

    act
}

fn draw_chassis_groove(ui: &mut Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 2.0), Sense::hover());
    let p = ui.painter();
    p.line_segment(
        [Pos2::new(r.left(), r.top()), Pos2::new(r.right(), r.top())],
        Stroke::new(1.0_f32, Color32::from_black_alpha(155)),
    );
    p.line_segment(
        [
            Pos2::new(r.left(), r.top() + 1.0),
            Pos2::new(r.right(), r.top() + 1.0),
        ],
        Stroke::new(0.8_f32, Color32::from_white_alpha(18)),
    );
}

fn draw_take_waveform(
    ui: &mut Ui,
    width: f32,
    height: f32,
    samples: &[i16],
    color: Color32,
    play_progress: Option<f32>,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(38, 48, 64)),
        StrokeKind::Inside,
    );
    let cy = rect.center().y;
    for i in 1..4 {
        let x = rect.left() + (i as f32 / 4.0) * rect.width();
        p.line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(0.5_f32, Color32::from_rgb(18, 26, 38)),
        );
    }
    p.line_segment(
        [Pos2::new(rect.left(), cy), Pos2::new(rect.right(), cy)],
        Stroke::new(0.7_f32, Color32::from_rgb(24, 34, 52)),
    );
    if samples.is_empty() {
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Press REC to capture audio",
            FontId::monospace(9.5),
            SILKSCREEN_DIM,
        );
        return;
    }
    let cols = (rect.width() as usize).clamp(16, 220);
    let step = (samples.len() / cols).max(1);
    let half_h = rect.height() * 0.44;
    for c in 0..cols {
        let s0 = c * step;
        let s1 = (s0 + step).min(samples.len());
        if s0 >= s1 {
            break;
        }
        let mut mn = 0.0_f32;
        let mut mx = 0.0_f32;
        for &v in &samples[s0..s1] {
            let f = v as f32 / 32768.0;
            if f < mn {
                mn = f;
            }
            if f > mx {
                mx = f;
            }
        }
        let x = rect.left() + (c as f32 / cols as f32) * rect.width();
        p.line_segment(
            [
                Pos2::new(x, cy - mx * half_h),
                Pos2::new(x, cy - mn * half_h),
            ],
            Stroke::new(1.2_f32, color),
        );
    }
    if let Some(prog) = play_progress {
        let px = rect.left() + prog.clamp(0.0, 1.0) * rect.width();
        p.line_segment(
            [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
            Stroke::new(1.6_f32, TEXT_PRIMARY),
        );
    }
}

fn show_polysynth_tab(ui: &mut Ui, state: &mut PlaygroundState, inner_w: f32) -> bool {
    let mut changed = false;
    let p = &mut state.poly;
    let col_a = ((inner_w - 6.0) * 0.50).max(240.0);
    let col_b = (inner_w - 6.0 - col_a).max(240.0);

    // Row 1: 01 VCO A & B | 02 VCF FILTER
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        synth_module_col(ui, col_a, "01", "VCO A & B", ACCENT_CYAN, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("A:")
                        .size(9.0)
                        .monospace()
                        .color(SILKSCREEN_DIM),
                );
                changed |=
                    synth_waveform_buttons(ui, &mut p.osc_a_wave, &Waveform::ALL, ACCENT_CYAN);
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("B:")
                        .size(9.0)
                        .monospace()
                        .color(SILKSCREEN_DIM),
                );
                changed |= synth_waveform_buttons(
                    ui,
                    &mut p.osc_b_wave,
                    &[
                        Waveform::Sine,
                        Waveform::Triangle,
                        Waveform::Saw,
                        Waveform::Square,
                    ],
                    ACCENT_VIOLET,
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "LVL A",
                    &mut p.osc_a_level,
                    0.0..=1.0,
                    0.75,
                    ACCENT_CYAN,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "UNISON",
                    &mut p.osc_a_unison,
                    0.0..=1.0,
                    0.35,
                    ACCENT_VIOLET,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "LVL B",
                    &mut p.osc_b_level,
                    0.0..=1.0,
                    0.45,
                    ACCENT_VIOLET,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DETUNE",
                    &mut p.osc_b_detune_cents,
                    -50.0..=50.0,
                    7.0,
                    ACCENT_CYAN,
                    "c",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "SUB",
                    &mut p.sub_level,
                    0.0..=1.0,
                    0.2,
                    ACCENT_EMERALD,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "NOISE",
                    &mut p.noise_level,
                    0.0..=1.0,
                    0.0,
                    SILKSCREEN,
                    "",
                    KnobSize::Medium,
                );
            });
        });

        synth_module_col(ui, col_b, "02", "VCF FILTER", ACCENT_AMBER, |ui| {
            let curve_w = (col_b - 180.0).clamp(115.0, 260.0);
            ui.horizontal(|ui| {
                changed |= synth_filter_mode_buttons(ui, &mut p.filter_mode, ACCENT_AMBER);
                draw_oled_filter_curve(
                    ui,
                    p.filter_mode,
                    p.cutoff_hz,
                    p.resonance,
                    ACCENT_AMBER,
                    Vec2::new(curve_w, 46.0),
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "CUTOFF",
                    &mut p.cutoff_hz,
                    40.0..=16_000.0,
                    4500.0,
                    ACCENT_AMBER,
                    "Hz",
                    KnobSize::Large,
                );
                changed |= synth_knob(
                    ui,
                    "RES",
                    &mut p.resonance,
                    0.0..=0.95,
                    0.22,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DRIVE",
                    &mut p.filter_drive,
                    0.0..=1.0,
                    0.15,
                    ACCENT_ROSE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "ENV AMT",
                    &mut p.filter_env_amount,
                    -1.0..=1.0,
                    0.35,
                    ACCENT_VIOLET,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "KEY TRK",
                    &mut p.key_track,
                    0.0..=1.0,
                    0.35,
                    ACCENT_CYAN,
                    "",
                    KnobSize::Medium,
                );
            });
        });
    });

    ui.add_space(6.0);

    // Row 2: 03 ENVELOPES | 04 LFO & OUTPUT
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        synth_module_col(ui, col_a, "03", "ENVELOPES", ACCENT_EMERALD, |ui| {
            let env_accent = if state.poly_env_tab == 0 {
                ACCENT_EMERALD
            } else {
                ACCENT_AMBER
            };
            let adsr_w = (col_a - 140.0).clamp(150.0, 320.0);
            ui.horizontal(|ui| {
                if synth_led_button(ui, "AMP", state.poly_env_tab == 0, ACCENT_EMERALD).clicked() {
                    state.poly_env_tab = 0;
                }
                if synth_led_button(ui, "FILTER", state.poly_env_tab == 1, ACCENT_AMBER).clicked() {
                    state.poly_env_tab = 1;
                }
                let env_ref = if state.poly_env_tab == 0 {
                    &p.amp_env
                } else {
                    &p.filter_env
                };
                draw_oled_adsr(ui, env_ref, env_accent, Vec2::new(adsr_w, 48.0));
            });
            ui.add_space(4.0);
            let env = if state.poly_env_tab == 0 {
                &mut p.amp_env
            } else {
                &mut p.filter_env
            };
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "ATTACK",
                    &mut env.attack_s,
                    0.001..=2.0,
                    0.005,
                    env_accent,
                    "s",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "DECAY",
                    &mut env.decay_s,
                    0.005..=2.0,
                    0.25,
                    env_accent,
                    "s",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "SUSTAIN",
                    &mut env.sustain,
                    0.0..=1.0,
                    0.75,
                    env_accent,
                    "",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "RELEASE",
                    &mut env.release_s,
                    0.005..=4.0,
                    0.22,
                    env_accent,
                    "s",
                    KnobSize::Small,
                );
            });
        });

        synth_module_col(ui, col_b, "04", "LFO & OUTPUT", ACCENT_VIOLET, |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "LFO HZ",
                    &mut p.lfo_rate_hz,
                    0.1..=20.0,
                    3.5,
                    ACCENT_VIOLET,
                    "Hz",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "TO FILT",
                    &mut p.lfo_to_filter,
                    0.0..=1.0,
                    0.0,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "TO PITCH",
                    &mut p.lfo_to_pitch_cents,
                    0.0..=100.0,
                    0.0,
                    ACCENT_CYAN,
                    "c",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "GLIDE",
                    &mut p.glide_s,
                    0.0..=0.5,
                    0.0,
                    ACCENT_VIOLET,
                    "s",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "WIDTH",
                    &mut p.stereo_width,
                    0.0..=2.0,
                    1.0,
                    ACCENT_CYAN,
                    "",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "MASTER",
                    &mut p.master_gain_db,
                    -24.0..=6.0,
                    -6.0,
                    ACCENT_EMERALD,
                    "dB",
                    KnobSize::Small,
                );
            });
        });
    });
    changed
}

fn show_fm_tab(ui: &mut Ui, state: &mut PlaygroundState, inner_w: f32) -> bool {
    let mut changed = false;
    let p = &mut state.fm;
    ui.horizontal(|ui| {
        if synth_led_button(ui, "4-OP FM", p.mode == HybridMode::Fm4Op, ACCENT_VIOLET).clicked() {
            p.mode = HybridMode::Fm4Op;
            changed = true;
        }
        if synth_led_button(
            ui,
            "KARPLUS STRING",
            p.mode == HybridMode::KarplusPluck,
            ACCENT_EMERALD,
        )
        .clicked()
        {
            p.mode = HybridMode::KarplusPluck;
            changed = true;
        }
    });
    ui.add_space(6.0);
    if p.mode == HybridMode::Fm4Op {
        let col_a = ((inner_w - 6.0) * 0.46).max(220.0);
        let col_b = (inner_w - 6.0 - col_a).max(240.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            synth_module_col(ui, col_a, "01", "ALGORITHM & GLOBAL", ACCENT_VIOLET, |ui| {
                ui.horizontal(|ui| {
                    if let Some(op_clicked) = draw_oled_fm_algorithm(
                        ui,
                        p.algorithm,
                        state.fm_selected_op.min(3),
                        ACCENT_VIOLET,
                        Vec2::new(148.0, 62.0),
                    ) {
                        state.fm_selected_op = op_clicked;
                    }
                    ui.vertical(|ui| {
                        for algo in FmAlgorithm::ALL {
                            if ui
                                .selectable_label(p.algorithm == algo, algo.name())
                                .clicked()
                            {
                                p.algorithm = algo;
                                changed = true;
                            }
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    changed |= synth_knob(
                        ui,
                        "OP4 FB",
                        &mut p.op4_feedback,
                        0.0..=1.5,
                        0.25,
                        ACCENT_AMBER,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "SPREAD",
                        &mut p.stereo_spread,
                        0.0..=1.0,
                        0.35,
                        ACCENT_CYAN,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "MASTER",
                        &mut p.master_gain_db,
                        -24.0..=6.0,
                        -6.0,
                        ACCENT_EMERALD,
                        "dB",
                        KnobSize::Medium,
                    );
                });
            });

            synth_module_col(ui, col_b, "02", "OPERATOR EDITOR", ACCENT_CYAN, |ui| {
                ui.horizontal(|ui| {
                    for op_i in 0..4 {
                        if synth_led_button(
                            ui,
                            &format!("OP {}", op_i + 1),
                            state.fm_selected_op == op_i,
                            ACCENT_VIOLET,
                        )
                        .clicked()
                        {
                            state.fm_selected_op = op_i;
                        }
                    }
                });
                let op = &mut p.ops[state.fm_selected_op.min(3)];
                ui.add_space(3.0);
                draw_oled_adsr(
                    ui,
                    &op.env,
                    ACCENT_EMERALD,
                    Vec2::new((col_b - 28.0).max(180.0), 50.0),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    changed |= synth_knob(
                        ui,
                        "RATIO",
                        &mut op.ratio,
                        0.5..=12.0,
                        1.0,
                        ACCENT_CYAN,
                        "x",
                        KnobSize::Small,
                    );
                    changed |= synth_knob(
                        ui,
                        "LEVEL",
                        &mut op.level,
                        0.0..=1.0,
                        0.8,
                        ACCENT_VIOLET,
                        "",
                        KnobSize::Small,
                    );
                    changed |= synth_knob(
                        ui,
                        "INDEX",
                        &mut op.mod_index,
                        0.0..=8.0,
                        1.5,
                        ACCENT_AMBER,
                        "",
                        KnobSize::Small,
                    );
                    changed |= synth_knob(
                        ui,
                        "A",
                        &mut op.env.attack_s,
                        0.001..=1.5,
                        0.002,
                        ACCENT_EMERALD,
                        "s",
                        KnobSize::Small,
                    );
                    changed |= synth_knob(
                        ui,
                        "D",
                        &mut op.env.decay_s,
                        0.01..=3.0,
                        0.45,
                        ACCENT_EMERALD,
                        "s",
                        KnobSize::Small,
                    );
                    changed |= synth_knob(
                        ui,
                        "S",
                        &mut op.env.sustain,
                        0.0..=1.0,
                        0.25,
                        ACCENT_EMERALD,
                        "",
                        KnobSize::Small,
                    );
                    changed |= synth_knob(
                        ui,
                        "R",
                        &mut op.env.release_s,
                        0.01..=3.0,
                        0.30,
                        ACCENT_EMERALD,
                        "s",
                        KnobSize::Small,
                    );
                });
            });
        });
    } else {
        synth_module_col(
            ui,
            inner_w,
            "01",
            "PHYSICAL STRING EXCITER",
            ACCENT_EMERALD,
            |ui| {
                draw_oled_string_preview(
                    ui,
                    p.karplus.pluck_position,
                    p.karplus.brightness,
                    ACCENT_EMERALD,
                    Vec2::new((inner_w - 28.0).max(240.0), 74.0),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    changed |= synth_knob(
                        ui,
                        "PLUCK",
                        &mut p.karplus.pluck_position,
                        0.05..=0.5,
                        0.24,
                        ACCENT_CYAN,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "BRIGHT",
                        &mut p.karplus.brightness,
                        0.05..=0.99,
                        0.72,
                        ACCENT_AMBER,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "DECAY",
                        &mut p.karplus.decay,
                        0.80..=0.999,
                        0.992,
                        ACCENT_EMERALD,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "PICK",
                        &mut p.karplus.pick_hardness,
                        0.1..=1.0,
                        0.65,
                        ACCENT_ROSE,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "BODY",
                        &mut p.karplus.body_resonance,
                        0.0..=1.0,
                        0.30,
                        ACCENT_VIOLET,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "MASTER",
                        &mut p.master_gain_db,
                        -24.0..=6.0,
                        -6.0,
                        ACCENT_EMERALD,
                        "dB",
                        KnobSize::Medium,
                    );
                });
            },
        );
    }
    changed
}

fn show_drum_tab(
    ui: &mut Ui,
    state: &mut PlaygroundState,
    inner_w: f32,
) -> (bool, Vec<EngineCommand>) {
    let mut changed = false;
    let mut cmds = Vec::new();
    let kit = &mut state.drum;

    synth_module_col(
        ui,
        inner_w,
        "01",
        "8-PAD DRUM MATRIX  (KEYS: Z X C V B N M ,)",
        ACCENT_ROSE,
        |ui| {
            let pad_w = ((inner_w - 42.0) / 4.0).clamp(80.0, 260.0);
            for row in 0..2 {
                ui.horizontal(|ui| {
                    for col in 0..4 {
                        let idx = row * 4 + col;
                        let pad = DrumPadId::ALL[idx];
                        let flash = state.drum_flash[idx];
                        let selected = state.selected_drum_pad == pad;
                        let key_lbl = DRUM_KEYS[idx].2;
                        let resp = synth_drum_pad(
                            ui,
                            DrumPadVisual {
                                name: pad.name(),
                                key_lbl,
                                midi_note: pad.default_midi_note(),
                                flash,
                                selected,
                                accent: ACCENT_ROSE,
                                size: Vec2::new(pad_w, 92.0),
                            },
                        );
                        if resp.clicked() {
                            state.selected_drum_pad = pad;
                            state.drum_flash[idx] = 1.0;
                            state.last_midi_note = Some(pad.default_midi_note());
                            state.last_note_label = pad.name().to_string();
                            cmds.push(EngineCommand::PlaygroundTriggerDrumPad {
                                pad,
                                velocity: state.key_velocity.clamp(0.3, 1.0),
                            });
                        }
                    }
                });
                ui.add_space(4.0);
            }
        },
    );

    ui.add_space(6.0);
    let pad_idx = state.selected_drum_pad.index();
    let pad_name = state.selected_drum_pad.name().to_uppercase();
    let pp = &mut kit.pads[pad_idx];
    synth_module_col(
        ui,
        inner_w,
        "02",
        &format!("VOICE TWEAKER — {pad_name}"),
        ACCENT_AMBER,
        |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "TUNE",
                    &mut pp.tune_semitones,
                    -12.0..=12.0,
                    0.0,
                    ACCENT_CYAN,
                    "st",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DECAY",
                    &mut pp.decay,
                    0.05..=1.0,
                    0.5,
                    ACCENT_EMERALD,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "TONE",
                    &mut pp.tone,
                    0.0..=1.0,
                    0.55,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DRIVE",
                    &mut pp.drive,
                    0.0..=1.0,
                    0.2,
                    ACCENT_ROSE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "GAIN",
                    &mut pp.gain,
                    0.0..=1.5,
                    0.9,
                    ACCENT_VIOLET,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "PAN",
                    &mut pp.pan,
                    -1.0..=1.0,
                    0.0,
                    ACCENT_CYAN,
                    "",
                    KnobSize::Medium,
                );
            });
        },
    );

    (changed, cmds)
}

fn show_midnight_tab(
    ui: &mut Ui,
    state: &mut PlaygroundState,
    inner_w: f32,
) -> (bool, Vec<EngineCommand>) {
    let mut changed = false;
    let mut cmds = Vec::new();
    let pg = &mut state.midnight;
    let xy_col_w = 212.0_f32;
    let right_col_w = (inner_w - xy_col_w - 6.0).max(260.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        synth_module_col(ui, xy_col_w, "01", "XY MORPH PAD", ACCENT_VIOLET, |ui| {
            let pad_sz = (xy_col_w - 22.0).clamp(150.0, 190.0);
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(pad_sz), Sense::click_and_drag());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, CornerRadius::same(5), OLED_BG);
            p.rect_stroke(
                rect,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, Color32::from_rgb(38, 48, 66)),
                StrokeKind::Inside,
            );
            for f in [0.25_f32, 0.5, 0.75] {
                let x = rect.left() + f * rect.width();
                let y = rect.top() + f * rect.height();
                p.line_segment(
                    [
                        Pos2::new(x, rect.top() + 2.0),
                        Pos2::new(x, rect.bottom() - 2.0),
                    ],
                    Stroke::new(0.6_f32, Color32::from_rgb(20, 28, 40)),
                );
                p.line_segment(
                    [
                        Pos2::new(rect.left() + 2.0, y),
                        Pos2::new(rect.right() - 2.0, y),
                    ],
                    Stroke::new(0.6_f32, Color32::from_rgb(20, 28, 40)),
                );
            }

            if resp.dragged() || resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    state.xy_x = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                    state.xy_y = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                    state.mod_wheel = state.xy_y;
                    pg.xy_x = state.xy_x;
                    pg.xy_y = state.xy_y;
                    cmds.push(EngineCommand::PlaygroundSetXy {
                        x: state.xy_x,
                        y: state.xy_y,
                    });
                    let note = (36 + (state.xy_x * 24.0).round() as u8).clamp(36, 84);
                    if state.xy_note != Some(note) {
                        if let Some(prev) = state.xy_note.take() {
                            cmds.push(EngineCommand::PlaygroundNoteOff { note: prev });
                        }
                        state.xy_note = Some(note);
                        state.last_midi_note = Some(note);
                        state.last_note_label = midi_note_name(note);
                        cmds.push(EngineCommand::PlaygroundNoteOn {
                            note,
                            velocity: (0.45 + 0.55 * state.xy_y).min(1.0),
                        });
                    }
                }
            } else if resp.drag_stopped() && !state.xy_hold {
                if let Some(prev) = state.xy_note.take() {
                    cmds.push(EngineCommand::PlaygroundNoteOff { note: prev });
                }
            }

            let dot = Pos2::new(
                rect.left() + state.xy_x * rect.width(),
                rect.bottom() - state.xy_y * rect.height(),
            );
            p.line_segment(
                [
                    Pos2::new(dot.x, rect.top() + 2.0),
                    Pos2::new(dot.x, rect.bottom() - 2.0),
                ],
                Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(167, 139, 250, 80)),
            );
            p.line_segment(
                [
                    Pos2::new(rect.left() + 2.0, dot.y),
                    Pos2::new(rect.right() - 2.0, dot.y),
                ],
                Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(167, 139, 250, 80)),
            );
            p.circle_filled(
                dot,
                11.0,
                Color32::from_rgba_unmultiplied(167, 139, 250, 62),
            );
            p.circle_filled(dot, 4.5, ACCENT_VIOLET);
            p.circle_filled(dot, 2.0, TEXT_PRIMARY);

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if synth_led_button(
                    ui,
                    if state.xy_hold { "HOLD ON" } else { "HOLD" },
                    state.xy_hold,
                    ACCENT_EMERALD,
                )
                .clicked()
                {
                    state.xy_hold = !state.xy_hold;
                    if !state.xy_hold {
                        if let Some(prev) = state.xy_note.take() {
                            cmds.push(EngineCommand::PlaygroundNoteOff { note: prev });
                        }
                    }
                }
                ui.label(
                    egui::RichText::new(format!(
                        "{:.0}% / {:.0}%",
                        state.xy_x * 100.0,
                        state.xy_y * 100.0
                    ))
                    .size(9.2)
                    .monospace()
                    .color(SILKSCREEN_DIM),
                );
            });
        });

        ui.vertical(|ui| {
            synth_module_col(
                ui,
                right_col_w,
                "02",
                "OSC & MULTIMODE VCF",
                ACCENT_EMERALD,
                |ui| {
                    let curve_w = (right_col_w - 180.0).clamp(120.0, 300.0);
                    ui.horizontal(|ui| {
                        changed |= synth_filter_mode_buttons(ui, &mut pg.filter_mode, ACCENT_AMBER);
                        draw_oled_filter_curve(
                            ui,
                            pg.filter_mode,
                            pg.filter_freq_hz,
                            pg.filter_resonance,
                            ACCENT_EMERALD,
                            Vec2::new(curve_w, 42.0),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        changed |= synth_knob(
                            ui,
                            "CUTOFF",
                            &mut pg.filter_freq_hz,
                            40.0..=18_000.0,
                            3000.0,
                            ACCENT_AMBER,
                            "Hz",
                            KnobSize::Large,
                        );
                        changed |= synth_knob(
                            ui,
                            "SQ AMP",
                            &mut pg.square_amp,
                            0.0..=1.0,
                            1.0,
                            ACCENT_CYAN,
                            "",
                            KnobSize::Medium,
                        );
                        changed |= synth_knob(
                            ui,
                            "SAW AMP",
                            &mut pg.saw_amp,
                            0.0..=1.0,
                            0.0,
                            ACCENT_CYAN,
                            "",
                            KnobSize::Medium,
                        );
                        changed |= synth_knob(
                            ui,
                            "NOISE",
                            &mut pg.noise_amp,
                            0.0..=1.0,
                            0.0,
                            SILKSCREEN,
                            "",
                            KnobSize::Medium,
                        );
                        changed |= synth_knob(
                            ui,
                            "RES",
                            &mut pg.filter_resonance,
                            0.0..=0.95,
                            0.2,
                            ACCENT_AMBER,
                            "",
                            KnobSize::Medium,
                        );
                        changed |= synth_knob(
                            ui,
                            "DRIVE",
                            &mut pg.filter_drive,
                            0.0..=1.0,
                            0.18,
                            ACCENT_ROSE,
                            "",
                            KnobSize::Medium,
                        );
                    });
                },
            );
            ui.add_space(6.0);
            synth_module_col(
                ui,
                right_col_w,
                "03",
                "SPACE FX, LFO & ENV",
                ACCENT_VIOLET,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        changed |= synth_knob(
                            ui,
                            "CHORUS",
                            &mut pg.chorus_mix,
                            0.0..=1.0,
                            0.0,
                            ACCENT_VIOLET,
                            "",
                            KnobSize::Small,
                        );
                        changed |= synth_knob(
                            ui,
                            "DELAY",
                            &mut pg.delay_mix,
                            0.0..=1.0,
                            0.0,
                            ACCENT_CYAN,
                            "",
                            KnobSize::Small,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new("LFO")
                                    .size(8.5)
                                    .monospace()
                                    .color(SILKSCREEN_DIM),
                            );
                            egui::ComboBox::from_id_salt("pg_mid_lfo")
                                .width(78.0)
                                .selected_text(pg.lfo_shape.name())
                                .show_ui(ui, |ui| {
                                    for s in PlaygroundLfoShape::ALL {
                                        changed |= ui
                                            .selectable_value(&mut pg.lfo_shape, s, s.name())
                                            .changed();
                                    }
                                });
                        });
                        changed |= synth_knob(
                            ui,
                            "LFO HZ",
                            &mut pg.lfo_freq_hz,
                            0.1..=40.0,
                            2.5,
                            ACCENT_VIOLET,
                            "Hz",
                            KnobSize::Small,
                        );
                        changed |= synth_knob(
                            ui,
                            "ATTACK",
                            &mut pg.amp_env.attack_s,
                            0.001..=2.0,
                            0.02,
                            ACCENT_EMERALD,
                            "s",
                            KnobSize::Small,
                        );
                        changed |= synth_knob(
                            ui,
                            "RELEASE",
                            &mut pg.amp_env.release_s,
                            0.01..=4.0,
                            0.3,
                            ACCENT_EMERALD,
                            "s",
                            KnobSize::Small,
                        );
                    });
                    let _ = PlaygroundParamId::FilterFreq;
                },
            );
        });
    });
    (changed, cmds)
}

fn show_organ_tab(ui: &mut Ui, state: &mut PlaygroundState, inner_w: f32) -> bool {
    let mut changed = false;
    let p = &mut state.organ;

    synth_module_col(
        ui,
        inner_w,
        "01",
        "9-DRAWBAR TONEWHEEL CONSOLE",
        ACCENT_ORANGE,
        |ui| {
            ui.horizontal_top(|ui| {
                for (i, bar) in p.drawbars.iter_mut().enumerate() {
                    let lbl = DrawbarOrganParams::drawbar_label(i);
                    let style = match i {
                        0 | 1 => DrawbarCapStyle::Brown,
                        2 | 3 | 5 | 8 => DrawbarCapStyle::Ivory,
                        _ => DrawbarCapStyle::Black,
                    };
                    changed |= synth_drawbar(ui, lbl, bar, style);
                }
            });
        },
    );

    ui.add_space(6.0);
    synth_module_col(
        ui,
        inner_w,
        "02",
        "LESLIE ROTARY, PERCUSSION & DRIVE",
        ACCENT_AMBER,
        |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "CLICK",
                    &mut p.key_click,
                    0.0..=1.0,
                    0.32,
                    ACCENT_ORANGE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "PERC",
                    &mut p.percussion_level,
                    0.0..=1.0,
                    0.35,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DRIVE",
                    &mut p.drive,
                    0.0..=1.0,
                    0.22,
                    ACCENT_ROSE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "VIBRATO",
                    &mut p.vibrato_depth,
                    0.0..=1.0,
                    0.20,
                    ACCENT_VIOLET,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "ROTARY",
                    &mut p.rotary_mix,
                    0.0..=1.0,
                    0.55,
                    ACCENT_CYAN,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "TONE",
                    &mut p.tone_hz,
                    400.0..=12_000.0,
                    6200.0,
                    ACCENT_AMBER,
                    "Hz",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "MASTER",
                    &mut p.master_gain_db,
                    -24.0..=6.0,
                    -6.0,
                    ACCENT_EMERALD,
                    "dB",
                    KnobSize::Medium,
                );
                ui.vertical(|ui| {
                    if synth_led_button(
                        ui,
                        if p.rotary_fast {
                            "ROTARY: FAST"
                        } else {
                            "ROTARY: SLOW"
                        },
                        p.rotary_fast,
                        ACCENT_CYAN,
                    )
                    .clicked()
                    {
                        p.rotary_fast = !p.rotary_fast;
                        changed = true;
                    }
                    if synth_led_button(
                        ui,
                        if p.percussion_third {
                            "PERC: 3RD"
                        } else {
                            "PERC: 2ND"
                        },
                        p.percussion_third,
                        ACCENT_AMBER,
                    )
                    .clicked()
                    {
                        p.percussion_third = !p.percussion_third;
                        changed = true;
                    }
                    if synth_led_button(
                        ui,
                        if p.percussion_fast {
                            "DECAY: FAST"
                        } else {
                            "DECAY: SLOW"
                        },
                        p.percussion_fast,
                        ACCENT_ORANGE,
                    )
                    .clicked()
                    {
                        p.percussion_fast = !p.percussion_fast;
                        changed = true;
                    }
                });
            });
        },
    );
    changed
}

fn show_bass_tab(ui: &mut Ui, state: &mut PlaygroundState, inner_w: f32) -> bool {
    let mut changed = false;
    let p = &mut state.bass;
    let col_a = ((inner_w - 6.0) * 0.46).max(220.0);
    let col_b = (inner_w - 6.0 - col_a).max(240.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        synth_module_col(ui, col_a, "01", "VCO & GLIDE", ACCENT_GOLD, |ui| {
            changed |= synth_waveform_buttons(ui, &mut p.osc_wave, &Waveform::ALL, ACCENT_GOLD);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "OSC 1",
                    &mut p.osc_level,
                    0.0..=1.0,
                    0.85,
                    ACCENT_GOLD,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "OSC 2",
                    &mut p.osc2_level,
                    0.0..=1.0,
                    0.25,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DETUNE",
                    &mut p.osc2_detune_cents,
                    -40.0..=40.0,
                    8.0,
                    ACCENT_CYAN,
                    "c",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "SUB",
                    &mut p.sub_level,
                    0.0..=1.0,
                    0.55,
                    ACCENT_EMERALD,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "GLIDE",
                    &mut p.glide_s,
                    0.0..=0.4,
                    0.045,
                    ACCENT_VIOLET,
                    "s",
                    KnobSize::Medium,
                );
            });
        });

        synth_module_col(ui, col_b, "02", "24DB ACID LADDER VCF", ACCENT_ROSE, |ui| {
            draw_oled_filter_curve(
                ui,
                FilterMode::LowPass,
                p.cutoff_hz,
                p.resonance,
                ACCENT_ROSE,
                Vec2::new((col_b - 28.0).max(160.0), 46.0),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "CUTOFF",
                    &mut p.cutoff_hz,
                    40.0..=12_000.0,
                    520.0,
                    ACCENT_GOLD,
                    "Hz",
                    KnobSize::Large,
                );
                changed |= synth_knob(
                    ui,
                    "RES",
                    &mut p.resonance,
                    0.0..=0.95,
                    0.58,
                    ACCENT_ROSE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "ENV AMT",
                    &mut p.env_depth,
                    0.0..=1.0,
                    0.72,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "F.DEC",
                    &mut p.filter_decay_s,
                    0.03..=1.5,
                    0.24,
                    ACCENT_CYAN,
                    "s",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "ACCENT",
                    &mut p.accent,
                    0.0..=1.0,
                    0.45,
                    ACCENT_ORANGE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DRIVE",
                    &mut p.drive,
                    0.0..=1.0,
                    0.36,
                    ACCENT_ROSE,
                    "",
                    KnobSize::Medium,
                );
            });
        });
    });

    ui.add_space(6.0);
    synth_module_col(ui, inner_w, "03", "AMP & STEREO", ACCENT_EMERALD, |ui| {
        ui.horizontal_top(|ui| {
            draw_oled_adsr(
                ui,
                &p.amp_env,
                ACCENT_EMERALD,
                Vec2::new(((inner_w - 28.0) * 0.38).clamp(160.0, 320.0), 54.0),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "A",
                    &mut p.amp_env.attack_s,
                    0.001..=0.5,
                    0.002,
                    ACCENT_EMERALD,
                    "s",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "D",
                    &mut p.amp_env.decay_s,
                    0.02..=2.0,
                    0.22,
                    ACCENT_EMERALD,
                    "s",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "S",
                    &mut p.amp_env.sustain,
                    0.0..=1.0,
                    0.55,
                    ACCENT_EMERALD,
                    "",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "R",
                    &mut p.amp_env.release_s,
                    0.02..=1.5,
                    0.09,
                    ACCENT_EMERALD,
                    "s",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "WIDTH",
                    &mut p.stereo_width,
                    0.0..=1.0,
                    0.35,
                    ACCENT_CYAN,
                    "",
                    KnobSize::Small,
                );
                changed |= synth_knob(
                    ui,
                    "MASTER",
                    &mut p.master_gain_db,
                    -24.0..=6.0,
                    -5.0,
                    ACCENT_EMERALD,
                    "dB",
                    KnobSize::Small,
                );
            });
        });
    });
    changed
}

fn show_keys_tab(ui: &mut Ui, state: &mut PlaygroundState, inner_w: f32) -> bool {
    let mut changed = false;
    let p = &mut state.keys;
    let col_a = ((inner_w - 6.0) * 0.58).max(260.0);
    let col_b = (inner_w - 6.0 - col_a).max(200.0);

    ui.horizontal_wrapped(|ui| {
        for model in KeysModel::ALL {
            if synth_led_button(ui, model.name(), p.model == model, ACCENT_TEAL).clicked() {
                p.model = model;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        synth_module_col(ui, col_a, "01", "TONE MODEL & HAMMER", ACCENT_TEAL, |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= synth_knob(
                    ui,
                    "BRIGHT",
                    &mut p.brightness,
                    0.0..=1.0,
                    0.65,
                    ACCENT_AMBER,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "HAMMER",
                    &mut p.hammer_noise,
                    0.0..=1.0,
                    0.22,
                    ACCENT_ORANGE,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "INHARM",
                    &mut p.inharmonicity,
                    0.0..=1.0,
                    0.18,
                    ACCENT_VIOLET,
                    "",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "DECAY",
                    &mut p.decay_s,
                    0.15..=4.0,
                    1.85,
                    ACCENT_TEAL,
                    "s",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "RELEASE",
                    &mut p.release_s,
                    0.05..=2.0,
                    0.32,
                    ACCENT_EMERALD,
                    "s",
                    KnobSize::Medium,
                );
                changed |= synth_knob(
                    ui,
                    "TONE",
                    &mut p.tone_hz,
                    800.0..=14_000.0,
                    7200.0,
                    ACCENT_CYAN,
                    "Hz",
                    KnobSize::Medium,
                );
            });
        });
        synth_module_col(
            ui,
            col_b,
            "02",
            "TREMOLO & STAGE ROOM",
            ACCENT_VIOLET,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    changed |= synth_knob(
                        ui,
                        "TREM HZ",
                        &mut p.tremolo_rate_hz,
                        0.2..=12.0,
                        3.6,
                        ACCENT_VIOLET,
                        "Hz",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "TREM %",
                        &mut p.tremolo_depth,
                        0.0..=1.0,
                        0.0,
                        ACCENT_VIOLET,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "ROOM",
                        &mut p.room_mix,
                        0.0..=0.85,
                        0.24,
                        ACCENT_CYAN,
                        "",
                        KnobSize::Medium,
                    );
                    changed |= synth_knob(
                        ui,
                        "MASTER",
                        &mut p.master_gain_db,
                        -24.0..=6.0,
                        -4.5,
                        ACCENT_EMERALD,
                        "dB",
                        KnobSize::Medium,
                    );
                });
            },
        );
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playground_has_independent_tabs_for_all_seven_instruments() {
        let mut st = PlaygroundState::default();
        assert_eq!(InstrumentKind::ALL.len(), 7);
        for kind in InstrumentKind::ALL {
            let cmds = st.switch_tab(kind);
            assert_eq!(st.active_kind, kind);
            assert_eq!(st.active_params().kind(), kind);
            assert!(
                cmds.iter()
                    .any(|c| matches!(c, EngineCommand::PlaygroundSetInstrument(_))),
                "switching to {} should update engine instrument",
                kind.name()
            );
        }
        // Verify recording finalization and take history work
        st.rec_sample_rate = 48_000;
        st.rec_left = vec![1200; 2400];
        st.rec_right = vec![-1200; 2400];
        let idx = st.finalize_recording().expect("take finalized");
        assert_eq!(idx, 0);
        assert_eq!(st.takes.len(), 1);
        assert!(st.active_take_data().is_some());
    }

    #[test]
    fn playground_renders_all_seven_hardware_tabs_cleanly() {
        let ctx = egui::Context::default();
        let mut st = PlaygroundState {
            last_midi_note: Some(69),
            scale_guide_idx: 1, // C Minor highlights
            key_hold: true,
            held_notes: vec![60, 63, 67],
            ..Default::default()
        };

        let mut tel = EngineTelemetry::default();
        for (i, b) in tel.spectrum_bars.iter_mut().enumerate() {
            *b = -60.0 + (i as f32 * 0.4).sin().abs() * 48.0;
        }
        for (i, s) in tel.playground.scope.iter_mut().enumerate() {
            *s = (i as f32 * 0.2).sin() * 0.6;
        }
        for i in 0..tel.scope_l.len() {
            let ph = i as f32 * 0.08;
            tel.scope_l[i] = ph.sin() * 0.55;
            tel.scope_r[i] = (ph + 0.6).sin() * 0.55;
        }
        tel.playground.active_voices = 4;
        tel.playground.peak_l = 0.5;
        tel.playground.peak_r = 0.45;
        tel.tuner.detected = true;
        tel.tuner.freq_hz = 440.0;
        tel.tuner.midi_note = 69;
        tel.tuner.cents = -2.1;
        tel.master_meter.momentary_lufs = -14.2;
        tel.master_meter.rms_l_db = -16.0;
        tel.master_meter.rms_r_db = -16.5;
        tel.master_meter.correlation = 0.72;

        // Verify mutate & init & release_held_notes helpers
        let before = st.poly.cutoff_hz;
        st.mutate_active_patch();
        assert!((st.poly.cutoff_hz - before).abs() > 0.01);
        st.init_active_patch();
        assert_eq!(st.poly.cutoff_hz, PolySynthParams::default().cutoff_hz);
        let rel = st.release_held_notes();
        assert_eq!(rel.len(), 3);
        assert!(!st.key_hold && st.held_notes.is_empty());

        for (w, h) in [(1280.0_f32, 800.0_f32), (1920.0_f32, 1080.0_f32)] {
            let raw_input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            };
            for kind in InstrumentKind::ALL {
                let _ = st.switch_tab(kind);
                let out = ctx.run(raw_input.clone(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ =
                            show_playground(ui, ctx, &mut st, &tel, 48_000, Some("Take 1"), true);
                    });
                });
                assert!(
                    !out.shapes.is_empty(),
                    "expected painted shapes for {}",
                    kind.name()
                );
            }
            // Exercise PolySynth Filter Env tab and FM Karplus String mode
            let _ = st.switch_tab(InstrumentKind::PolySynth);
            st.poly_env_tab = 1;
            let out_env = ctx.run(raw_input.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show_playground(ui, ctx, &mut st, &tel, 48_000, None, false);
                });
            });
            assert!(!out_env.shapes.is_empty());

            let _ = st.switch_tab(InstrumentKind::FmPluck);
            st.fm.mode = HybridMode::KarplusPluck;
            let out_kp = ctx.run(raw_input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show_playground(ui, ctx, &mut st, &tel, 48_000, None, false);
                });
            });
            assert!(!out_kp.shapes.is_empty());
        }
    }
}
