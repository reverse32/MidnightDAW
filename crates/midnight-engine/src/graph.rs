//! Real-time zero-allocation multi-track audio render graph with sample-accurate MIDI,
//! polyrhythmic Euclidean drum patterns, `i16` audio clips, automation, sends, and metering.

use core::f32::consts::TAU;
use std::sync::Arc;

use midnight_dsp::fft::FftAnalyzer;
use midnight_dsp::fx::{EffectUnit, MasterLimiter, PingPongDelay, StereoReverb};
use midnight_dsp::math::{
    db_to_linear, equal_power_pan, flush_denormal, sanitize_sample, SmoothedParam, XorShift32,
};
use midnight_dsp::meter::{MeterReading, StereoMeter};
use midnight_dsp::resampler::read_cubic_i16;
use midnight_dsp::synth::{
    DrumPadId, InstrumentEngine, InstrumentParams, PlaygroundSynthParams, PlaygroundTelemetry,
    PLAYGROUND_SCOPE_LEN,
};
use midnight_dsp::tuner::{PitchDetector, TunerReading};
use midnight_dsp::{DEFAULT_SAMPLE_RATE, MAX_BLOCK_SIZE};
use midnight_model::{
    beats_to_samples, samples_to_beats, AudioAsset, AutomationTarget, ClipContent, Project, Track,
    TrackKind,
};

use crate::playground_seq::{PlaygroundSequenceKind, PlaygroundSequencer};
use crate::spsc::SpscProducer;

pub const MAX_TRACKS: usize = 32;
pub const SCOPE_LEN: usize = 512;
pub const SPECTRUM_BARS: usize = 48;

/// Lock-free telemetry snapshot streamed from the audio thread to the UI.
#[derive(Clone, Debug)]
pub struct EngineTelemetry {
    pub playing: bool,
    pub playhead_beat: f64,
    pub cpu_load_pct: f32,
    pub xrun_count: u64,
    pub sample_rate: u32,
    pub buffer_size: usize,
    pub backend_name: &'static str,
    pub master_meter: MeterReading,
    pub track_peaks: [f32; MAX_TRACKS],
    pub scope_l: [f32; SCOPE_LEN],
    pub scope_r: [f32; SCOPE_LEN],
    pub spectrum_bars: [f32; SPECTRUM_BARS],
    pub active_voices: u32,
    pub sleeping_tracks: u32,
    pub tuner: TunerReading,
    pub playground: PlaygroundTelemetry,
}

impl Default for EngineTelemetry {
    fn default() -> Self {
        Self {
            playing: false,
            playhead_beat: 0.0,
            cpu_load_pct: 0.0,
            xrun_count: 0,
            sample_rate: DEFAULT_SAMPLE_RATE as u32,
            buffer_size: 512,
            backend_name: "Init",
            master_meter: MeterReading::default(),
            track_peaks: [0.0; MAX_TRACKS],
            scope_l: [0.0; SCOPE_LEN],
            scope_r: [0.0; SCOPE_LEN],
            spectrum_bars: [-96.0; SPECTRUM_BARS],
            active_voices: 0,
            sleeping_tracks: 0,
            tuner: TunerReading::default(),
            playground: PlaygroundTelemetry::default(),
        }
    }
}

/// Commands sent from UI/control thread to the audio thread over a lock-free SPSC ring.
#[derive(Clone, Debug)]
pub enum EngineCommand {
    Play,
    Pause,
    Stop,
    SeekBeat(f64),
    SetBpm(f32),
    SetLoop {
        enabled: bool,
        start_beat: f64,
        end_beat: f64,
    },
    SetMetronome {
        enabled: bool,
        volume: f32,
    },
    LoadProject {
        project: Box<Project>,
        assets: Vec<Arc<AudioAsset>>,
    },
    SyncProject(Box<Project>),
    UpdateAssets(Vec<Arc<AudioAsset>>),
    UpdateTrackMixer {
        track_idx: usize,
        volume_db: f32,
        pan: f32,
        mute: bool,
        solo: bool,
        send_reverb: f32,
        send_delay: f32,
    },
    UpdateTrackInstrument {
        track_idx: usize,
        params: Box<InstrumentParams>,
    },
    AuditionNoteOn {
        track_idx: usize,
        note: u8,
        velocity: f32,
    },
    AuditionNoteOff {
        track_idx: usize,
        note: u8,
    },
    TriggerDrumPad {
        track_idx: usize,
        pad: DrumPadId,
        velocity: f32,
    },
    SetDrumPadSample {
        track_idx: usize,
        pad: DrumPadId,
        samples: Option<Arc<Vec<f32>>>,
    },
    SetEcoMode(bool),
    ResetPeaks,
    PlaygroundSetInstrument(Box<InstrumentParams>),
    UpdatePlaygroundParams(Box<PlaygroundSynthParams>),
    PlaygroundNoteOn {
        note: u8,
        velocity: f32,
    },
    PlaygroundNoteOff {
        note: u8,
    },
    PlaygroundTriggerDrumPad {
        pad: DrumPadId,
        velocity: f32,
    },
    PlaygroundAllNotesOff,
    PlaygroundSetXy {
        x: f32,
        y: f32,
    },
    PlaygroundSetSequence {
        kind: PlaygroundSequenceKind,
        playing: bool,
    },
    PlaygroundSetRecording(bool),
    PlaygroundPreviewTake(Option<Arc<AudioAsset>>),
}

#[derive(Clone, Debug)]
struct TrackNode {
    track_id: u64,
    instrument: Option<InstrumentEngine>,
    fx_chain: Vec<EffectUnit>,
    vol_smooth: SmoothedParam,
    pan_smooth: SmoothedParam,
    rev_send_smooth: SmoothedParam,
    del_send_smooth: SmoothedParam,
    scheduled_notes: [bool; 128],
    peak: f32,
    idle_blocks: u32,
}

impl TrackNode {
    fn from_track(track: &Track, sample_rate: f32, bpm: f32) -> Self {
        let instrument = match &track.kind {
            TrackKind::Instrument(p) => Some(InstrumentEngine::from_params(p, sample_rate)),
            TrackKind::Audio => None,
        };
        let fx_chain = track
            .fx_chain
            .iter()
            .map(|slot| {
                let mut u = EffectUnit::from_params(&slot.params, sample_rate);
                u.set_bpm(bpm);
                u
            })
            .collect();
        Self {
            track_id: track.id,
            instrument,
            fx_chain,
            vol_smooth: SmoothedParam::new(db_to_linear(track.volume_db), 8.0, sample_rate),
            pan_smooth: SmoothedParam::new(track.pan.clamp(-1.0, 1.0), 8.0, sample_rate),
            rev_send_smooth: SmoothedParam::new(
                track.send_reverb.clamp(0.0, 1.0),
                8.0,
                sample_rate,
            ),
            del_send_smooth: SmoothedParam::new(track.send_delay.clamp(0.0, 1.0), 8.0, sample_rate),
            scheduled_notes: [false; 128],
            peak: 0.0,
            idle_blocks: 0,
        }
    }

    fn sync_from_track(&mut self, t: &Track, sr: f32, bpm: f32) {
        self.vol_smooth.set_target(db_to_linear(t.volume_db));
        self.pan_smooth.set_target(t.pan.clamp(-1.0, 1.0));
        self.rev_send_smooth
            .set_target(t.send_reverb.clamp(0.0, 1.0));
        self.del_send_smooth
            .set_target(t.send_delay.clamp(0.0, 1.0));

        match (&mut self.instrument, &t.kind) {
            (Some(inst), TrackKind::Instrument(p)) => {
                if inst.kind() == p.kind() {
                    inst.update_params_with_sr(p, sr);
                } else {
                    *inst = InstrumentEngine::from_params(p, sr);
                    self.scheduled_notes.fill(false);
                    self.idle_blocks = 0;
                }
            }
            (None, TrackKind::Instrument(p)) => {
                self.instrument = Some(InstrumentEngine::from_params(p, sr));
                self.scheduled_notes.fill(false);
                self.idle_blocks = 0;
            }
            (Some(_), TrackKind::Audio) => {
                self.instrument = None;
                self.scheduled_notes.fill(false);
            }
            (None, TrackKind::Audio) => {}
        }

        if self.fx_chain.len() != t.fx_chain.len() {
            self.fx_chain = t
                .fx_chain
                .iter()
                .map(|slot| {
                    let mut u = EffectUnit::from_params(&slot.params, sr);
                    u.set_bpm(bpm);
                    u
                })
                .collect();
        } else {
            for (fx, slot) in self.fx_chain.iter_mut().zip(t.fx_chain.iter()) {
                fx.update_params_with_sr(&slot.params, sr);
                fx.set_bpm(bpm);
            }
        }
    }

    fn release_scheduled_notes(&mut self) {
        if let Some(inst) = &mut self.instrument {
            for (note, active) in self.scheduled_notes.iter_mut().enumerate() {
                if *active {
                    inst.note_off(note as u8);
                    *active = false;
                }
            }
        } else {
            self.scheduled_notes.fill(false);
        }
    }
}

/// Complete multi-track audio graph. Zero heap allocations occur inside [`RenderGraph::process_block`].
pub struct RenderGraph {
    sample_rate: f32,
    project: Project,
    assets: Vec<Arc<AudioAsset>>,
    nodes: Vec<TrackNode>,
    playing: bool,
    playhead_beat: f64,
    eco_mode: bool,

    reverb_send: StereoReverb,
    delay_send: PingPongDelay,
    rev_idle_blocks: u32,
    del_idle_blocks: u32,
    master_fx: Vec<EffectUnit>,
    master_limiter: MasterLimiter,
    master_meter: StereoMeter,
    master_vol_smooth: SmoothedParam,
    dc_x_l: f32,
    dc_y_l: f32,
    dc_x_r: f32,
    dc_y_r: f32,

    // Pre-allocated scratch buffers (never resized during process_block)
    track_l: Vec<f32>,
    track_r: Vec<f32>,
    mix_l: Vec<f32>,
    mix_r: Vec<f32>,
    rev_in_l: Vec<f32>,
    rev_in_r: Vec<f32>,
    del_in_l: Vec<f32>,
    del_in_r: Vec<f32>,
    sc_cache_l: Vec<f32>,
    sc_cache_r: Vec<f32>,

    // Metronome click state
    metro_env: f32,
    metro_phase: f32,
    metro_freq: f32,

    // Scope + FFT + Chromatic Tuner telemetry scratch
    fft: FftAnalyzer,
    fft_ring: Vec<f32>,
    fft_pos: usize,
    fft_frame_counter: usize,
    scope_l: [f32; SCOPE_LEN],
    scope_r: [f32; SCOPE_LEN],
    spectrum_bars: [f32; SPECTRUM_BARS],
    pitch_detector: PitchDetector,
    tuner_ring: Vec<f32>,
    tuner_pos: usize,
    tuner_frame_counter: usize,
    tuner_reading: TunerReading,

    // Built-in tabbed Multi-Instrument Playground audition/sequencer/recorder/preview
    playground_inst: InstrumentEngine,
    playground_seq: PlaygroundSequencer,
    playground_l: Vec<f32>,
    playground_r: Vec<f32>,
    playground_scope: [f32; PLAYGROUND_SCOPE_LEN],
    playground_peak_l: f32,
    playground_peak_r: f32,
    playground_recording: bool,
    playground_rec_tx: Option<SpscProducer<[i16; 2]>>,
    playground_preview_asset: Option<Arc<AudioAsset>>,
    playground_preview_pos: usize,
    playground_preview_playing: bool,
}

impl RenderGraph {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let project = Project::default();
        let mut g = Self {
            sample_rate: sr,
            project: project.clone(),
            assets: Vec::new(),
            nodes: Vec::with_capacity(MAX_TRACKS),
            playing: false,
            playhead_beat: 0.0,
            eco_mode: false,

            reverb_send: StereoReverb::new(sr),
            delay_send: PingPongDelay::new(sr),
            rev_idle_blocks: 0,
            del_idle_blocks: 0,
            master_fx: Vec::with_capacity(8),
            master_limiter: MasterLimiter::new(sr),
            master_meter: StereoMeter::new(sr),
            master_vol_smooth: SmoothedParam::new(1.0, 8.0, sr),
            dc_x_l: 0.0,
            dc_y_l: 0.0,
            dc_x_r: 0.0,
            dc_y_r: 0.0,

            track_l: vec![0.0; MAX_BLOCK_SIZE],
            track_r: vec![0.0; MAX_BLOCK_SIZE],
            mix_l: vec![0.0; MAX_BLOCK_SIZE],
            mix_r: vec![0.0; MAX_BLOCK_SIZE],
            rev_in_l: vec![0.0; MAX_BLOCK_SIZE],
            rev_in_r: vec![0.0; MAX_BLOCK_SIZE],
            del_in_l: vec![0.0; MAX_BLOCK_SIZE],
            del_in_r: vec![0.0; MAX_BLOCK_SIZE],
            sc_cache_l: vec![0.0; MAX_TRACKS * MAX_BLOCK_SIZE],
            sc_cache_r: vec![0.0; MAX_TRACKS * MAX_BLOCK_SIZE],

            metro_env: 0.0,
            metro_phase: 0.0,
            metro_freq: 1000.0,

            fft: FftAnalyzer::new(1024),
            fft_ring: vec![0.0; 1024],
            fft_pos: 0,
            fft_frame_counter: 0,
            scope_l: [0.0; SCOPE_LEN],
            scope_r: [0.0; SCOPE_LEN],
            spectrum_bars: [-96.0; SPECTRUM_BARS],
            pitch_detector: PitchDetector::new(),
            tuner_ring: vec![0.0; 2048],
            tuner_pos: 0,
            tuner_frame_counter: 0,
            tuner_reading: TunerReading::default(),

            playground_inst: InstrumentEngine::from_params(&InstrumentParams::default(), sr),
            playground_seq: PlaygroundSequencer::new(),
            playground_l: vec![0.0; MAX_BLOCK_SIZE],
            playground_r: vec![0.0; MAX_BLOCK_SIZE],
            playground_scope: [0.0; PLAYGROUND_SCOPE_LEN],
            playground_peak_l: 0.0,
            playground_peak_r: 0.0,
            playground_recording: false,
            playground_rec_tx: None,
            playground_preview_asset: None,
            playground_preview_pos: 0,
            playground_preview_playing: false,
        };
        g.load_project(project, Vec::new());
        g
    }

    pub fn attach_playground_recorder(&mut self, tx: SpscProducer<[i16; 2]>) {
        self.playground_rec_tx = Some(tx);
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn playhead_beat(&self) -> f64 {
        self.playhead_beat
    }

    pub fn set_playing(&mut self, playing: bool) {
        if !playing && self.playing {
            self.release_all_scheduled_notes();
        }
        self.playing = playing;
    }

    pub fn seek_beat(&mut self, beat: f64) {
        self.release_all_scheduled_notes();
        self.playhead_beat = beat.max(0.0);
    }

    pub fn load_project(&mut self, project: Project, assets: Vec<Arc<AudioAsset>>) {
        self.release_all_scheduled_notes();
        self.assets = assets;
        self.sync_project_internal(project, true);
    }

    pub fn sync_project(&mut self, project: Project) {
        self.sync_project_internal(project, false);
    }

    fn sync_project_internal(&mut self, project: Project, reset_fx_state: bool) {
        let sr = self.sample_rate;
        let bpm = project.bpm.clamp(30.0, 300.0);
        self.reverb_send.set_params(project.send_reverb);
        self.delay_send.set_bpm(bpm);
        self.delay_send.set_params(project.send_delay);
        self.master_limiter.set_params(project.master_limiter);
        self.master_vol_smooth
            .set_target(db_to_linear(project.master_volume_db));
        if reset_fx_state {
            self.reverb_send.reset();
            self.delay_send.reset();
            self.master_limiter.reset();
            self.master_meter.reset();
            self.sc_cache_l.fill(0.0);
            self.sc_cache_r.fill(0.0);
        }

        // Rebuild or update track nodes cleanly, preserving live TrackNodes by track.id
        // so adding/deleting/duplicating tracks keeps active voices, FX tails, and custom drum samples intact.
        let track_count = project.tracks.len().min(MAX_TRACKS);

        if reset_fx_state {
            self.nodes.clear();
            for t in project.tracks.iter().take(track_count) {
                self.nodes.push(TrackNode::from_track(t, sr, bpm));
            }
        } else {
            let mut old_nodes = core::mem::take(&mut self.nodes);
            self.nodes.reserve(track_count);
            for t in project.tracks.iter().take(track_count) {
                if let Some(pos) = old_nodes.iter().position(|n| n.track_id == t.id) {
                    let mut node = old_nodes.swap_remove(pos);
                    node.sync_from_track(t, sr, bpm);
                    self.nodes.push(node);
                } else {
                    self.nodes.push(TrackNode::from_track(t, sr, bpm));
                }
            }
        }

        if reset_fx_state || self.master_fx.len() != project.master_fx.len() {
            self.master_fx = project
                .master_fx
                .iter()
                .map(|slot| {
                    let mut u = EffectUnit::from_params(&slot.params, sr);
                    u.set_bpm(bpm);
                    u
                })
                .collect();
        } else {
            for (fx, slot) in self.master_fx.iter_mut().zip(project.master_fx.iter()) {
                fx.update_params_with_sr(&slot.params, sr);
                fx.set_bpm(bpm);
            }
        }

        self.project = project;
    }

    pub fn apply_command(&mut self, cmd: EngineCommand) {
        match cmd {
            EngineCommand::Play => {
                if !self.playing
                    && !self.project.loop_enabled
                    && self.project.tracks.iter().any(|t| !t.clips.is_empty())
                    && self.playhead_beat >= self.project.arrangement_end_beats()
                {
                    self.seek_beat(0.0);
                }
                self.set_playing(true);
            }
            EngineCommand::Pause => self.set_playing(false),
            EngineCommand::Stop => {
                self.set_playing(false);
                let start = if self.project.loop_enabled {
                    self.project.loop_start_beat
                } else {
                    0.0
                };
                self.seek_beat(start);
                for n in &mut self.nodes {
                    if let Some(inst) = &mut n.instrument {
                        inst.all_notes_off();
                    }
                }
            }
            EngineCommand::SeekBeat(b) => self.seek_beat(b),
            EngineCommand::SetBpm(bpm) => {
                let b = bpm.clamp(30.0, 300.0);
                self.project.bpm = b;
                self.delay_send.set_bpm(b);
                for n in &mut self.nodes {
                    for fx in &mut n.fx_chain {
                        fx.set_bpm(b);
                    }
                }
                for fx in &mut self.master_fx {
                    fx.set_bpm(b);
                }
            }
            EngineCommand::SetLoop {
                enabled,
                start_beat,
                end_beat,
            } => {
                self.project.loop_enabled = enabled;
                self.project.loop_start_beat = start_beat.max(0.0);
                self.project.loop_end_beat = end_beat.max(start_beat + 1.0);
            }
            EngineCommand::SetMetronome { enabled, volume } => {
                self.project.metronome_enabled = enabled;
                self.project.metronome_volume = volume.clamp(0.0, 1.0);
            }
            EngineCommand::LoadProject { project, assets } => {
                self.load_project(*project, assets);
            }
            EngineCommand::SyncProject(project) => {
                self.sync_project(*project);
            }
            EngineCommand::UpdateAssets(assets) => {
                self.assets = assets;
            }
            EngineCommand::UpdateTrackMixer {
                track_idx,
                volume_db,
                pan,
                mute,
                solo,
                send_reverb,
                send_delay,
            } => {
                if let Some(t) = self.project.tracks.get_mut(track_idx) {
                    t.volume_db = volume_db;
                    t.pan = pan;
                    t.mute = mute;
                    t.solo = solo;
                    t.send_reverb = send_reverb;
                    t.send_delay = send_delay;
                }
                if let Some(n) = self.nodes.get_mut(track_idx) {
                    n.vol_smooth.set_target(db_to_linear(volume_db));
                    n.pan_smooth.set_target(pan.clamp(-1.0, 1.0));
                    n.rev_send_smooth.set_target(send_reverb.clamp(0.0, 1.0));
                    n.del_send_smooth.set_target(send_delay.clamp(0.0, 1.0));
                }
            }
            EngineCommand::UpdateTrackInstrument { track_idx, params } => {
                if let Some(t) = self.project.tracks.get_mut(track_idx) {
                    if let TrackKind::Instrument(ref mut p) = t.kind {
                        *p = params.clone();
                    }
                }
                if let Some(n) = self.nodes.get_mut(track_idx) {
                    n.idle_blocks = 0;
                    if let Some(inst) = &mut n.instrument {
                        inst.update_params_with_sr(&params, self.sample_rate);
                    }
                }
            }
            EngineCommand::AuditionNoteOn {
                track_idx,
                note,
                velocity,
            } => {
                if let Some(n) = self.nodes.get_mut(track_idx) {
                    n.idle_blocks = 0;
                    if let Some(inst) = &mut n.instrument {
                        inst.note_on(note, velocity);
                    }
                }
            }
            EngineCommand::AuditionNoteOff { track_idx, note } => {
                if let Some(n) = self.nodes.get_mut(track_idx) {
                    if let Some(inst) = &mut n.instrument {
                        inst.note_off(note);
                    }
                }
            }
            EngineCommand::TriggerDrumPad {
                track_idx,
                pad,
                velocity,
            } => {
                if let Some(n) = self.nodes.get_mut(track_idx) {
                    n.idle_blocks = 0;
                    if let Some(InstrumentEngine::DrumKit(kit)) = &mut n.instrument {
                        kit.trigger_pad(pad, velocity);
                    }
                }
            }
            EngineCommand::SetDrumPadSample {
                track_idx,
                pad,
                samples,
            } => {
                if let Some(n) = self.nodes.get_mut(track_idx) {
                    n.idle_blocks = 0;
                    if let Some(InstrumentEngine::DrumKit(kit)) = &mut n.instrument {
                        kit.set_pad_sample(pad, samples);
                    }
                }
            }
            EngineCommand::SetEcoMode(eco) => {
                self.eco_mode = eco;
            }
            EngineCommand::ResetPeaks => {
                self.master_meter.clear_clip();
                for n in &mut self.nodes {
                    n.peak = 0.0;
                }
            }
            EngineCommand::PlaygroundSetInstrument(params) => {
                if self.playground_inst.kind() != params.kind() {
                    self.playground_inst.all_notes_off();
                    self.playground_inst = InstrumentEngine::from_params(&params, self.sample_rate);
                } else {
                    self.playground_inst
                        .update_params_with_sr(&params, self.sample_rate);
                }
            }
            EngineCommand::UpdatePlaygroundParams(params) => {
                if let InstrumentEngine::PlaygroundSynth(s) = &mut self.playground_inst {
                    s.set_params(*params);
                } else {
                    self.playground_inst = InstrumentEngine::from_params(
                        &InstrumentParams::PlaygroundSynth(*params),
                        self.sample_rate,
                    );
                }
            }
            EngineCommand::PlaygroundNoteOn { note, velocity } => {
                self.playground_inst.note_on(note, velocity);
            }
            EngineCommand::PlaygroundNoteOff { note } => {
                self.playground_inst.note_off(note);
            }
            EngineCommand::PlaygroundTriggerDrumPad { pad, velocity } => {
                if let InstrumentEngine::DrumKit(kit) = &mut self.playground_inst {
                    kit.trigger_pad(pad, velocity);
                }
            }
            EngineCommand::PlaygroundAllNotesOff => {
                self.playground_inst.all_notes_off();
            }
            EngineCommand::PlaygroundSetXy { x, y } => {
                if let InstrumentEngine::PlaygroundSynth(s) = &mut self.playground_inst {
                    s.set_xy(x, y);
                }
            }
            EngineCommand::PlaygroundSetSequence { kind, playing } => {
                self.playground_seq
                    .configure(kind, playing, &mut self.playground_inst);
            }
            EngineCommand::PlaygroundSetRecording(rec) => {
                self.playground_recording = rec;
            }
            EngineCommand::PlaygroundPreviewTake(asset_opt) => {
                self.playground_preview_pos = 0;
                self.playground_preview_playing = asset_opt.is_some();
                self.playground_preview_asset = asset_opt;
            }
        }
    }

    fn release_all_scheduled_notes(&mut self) {
        for node in &mut self.nodes {
            node.release_scheduled_notes();
        }
    }

    fn find_asset(&self, id: u64) -> Option<&AudioAsset> {
        self.assets.iter().find(|a| a.id == id).map(|a| a.as_ref())
    }

    /// Render `frames` stereo samples into `out_left` / `out_right` with ZERO heap allocations.
    pub fn process_block(&mut self, out_left: &mut [f32], out_right: &mut [f32]) {
        let total = out_left.len().min(out_right.len()).min(MAX_BLOCK_SIZE);
        if total == 0 {
            return;
        }
        out_left[..total].fill(0.0);
        out_right[..total].fill(0.0);

        if self.playing
            && self.project.loop_enabled
            && self.project.loop_end_beat > self.project.loop_start_beat
        {
            let block_beats = samples_to_beats(total as f64, self.project.bpm, self.sample_rate);
            let loop_end = self.project.loop_end_beat;
            let loop_start = self.project.loop_start_beat;

            if self.playhead_beat < loop_end && self.playhead_beat + block_beats >= loop_end {
                let beats_before = (loop_end - self.playhead_beat).max(0.0);
                let frames_before =
                    (beats_to_samples(beats_before, self.project.bpm, self.sample_rate).round()
                        as usize)
                        .min(total);
                if frames_before > 0 {
                    self.process_chunk(
                        &mut out_left[..frames_before],
                        &mut out_right[..frames_before],
                    );
                }
                self.release_all_scheduled_notes();
                self.playhead_beat = loop_start;
                let rem = total - frames_before;
                if rem > 0 {
                    self.process_chunk(
                        &mut out_left[frames_before..total],
                        &mut out_right[frames_before..total],
                    );
                }
                return;
            }
        }

        self.process_chunk(&mut out_left[..total], &mut out_right[..total]);
    }

    fn process_chunk(&mut self, out_left: &mut [f32], out_right: &mut [f32]) {
        let frames = out_left.len().min(out_right.len());
        if frames == 0 {
            return;
        }

        let sr = self.sample_rate;
        let bpm = self.project.bpm.clamp(30.0, 300.0);
        let start_beat = self.playhead_beat;
        let block_beats = samples_to_beats(frames as f64, bpm, sr);
        let end_beat = start_beat + block_beats;

        self.mix_l[..frames].fill(0.0);
        self.mix_r[..frames].fill(0.0);
        self.rev_in_l[..frames].fill(0.0);
        self.rev_in_r[..frames].fill(0.0);
        self.del_in_l[..frames].fill(0.0);
        self.del_in_r[..frames].fill(0.0);

        let any_solo = self.project.tracks.iter().any(|t| t.solo);
        let track_count = self.project.tracks.len().min(self.nodes.len());

        for t_idx in 0..track_count {
            let track = &self.project.tracks[t_idx];
            let audible = if any_solo { track.solo } else { !track.mute };

            self.track_l[..frames].fill(0.0);
            self.track_r[..frames].fill(0.0);

            // Evaluate automation lanes once at block midpoint
            let mid_beat = 0.5 * (start_beat + end_beat);
            let mut auto_vol_mult = 1.0_f32;
            let mut auto_pan_override = None;
            let mut auto_rev_override = None;
            let mut auto_del_override = None;
            let mut auto_cutoff_norm = None;

            if self.playing {
                for lane in &track.automation {
                    if let Some(val) = lane.evaluate(mid_beat) {
                        match lane.target {
                            AutomationTarget::Volume => auto_vol_mult = val * 1.4,
                            AutomationTarget::Pan => auto_pan_override = Some(val * 2.0 - 1.0),
                            AutomationTarget::FilterCutoff => auto_cutoff_norm = Some(val),
                            AutomationTarget::SendReverb => auto_rev_override = Some(val),
                            AutomationTarget::SendDelay => auto_del_override = Some(val),
                        }
                    }
                }
            }

            // Frozen track fast-path: plays compact i16 asset directly, skipping synth & insert FX!
            if let Some(frozen_id) = track.frozen_asset_id {
                if self.playing && audible {
                    if let Some(asset) = self
                        .assets
                        .iter()
                        .find(|a| a.id == frozen_id)
                        .map(|a| a.as_ref())
                    {
                        let start_sample = beats_to_samples(start_beat, bpm, sr);
                        let rate_ratio = asset.sample_rate as f64 / sr as f64;
                        for i in 0..frames {
                            let pos = (start_sample + i as f64) * rate_ratio;
                            self.track_l[i] = read_cubic_i16(&asset.left, pos);
                            self.track_r[i] = read_cubic_i16(&asset.right, pos);
                        }
                    }
                }
            } else {
                // Schedule clip events if playing
                if self.playing {
                    // Schedule audio clips
                    for clip in &track.clips {
                        if let ClipContent::Audio(arefs) = &clip.content {
                            let clip_end = clip.start_beat + clip.length_beats;
                            if end_beat > clip.start_beat && start_beat < clip_end {
                                if let Some(asset) = self
                                    .assets
                                    .iter()
                                    .find(|a| a.id == arefs.asset_id)
                                    .map(|a| a.as_ref())
                                {
                                    let gain = db_to_linear(arefs.gain_db);
                                    let rate_ratio = asset.sample_rate as f64 / sr as f64;
                                    for i in 0..frames {
                                        let b = start_beat + samples_to_beats(i as f64, bpm, sr);
                                        if b >= clip.start_beat && b < clip_end {
                                            let local_b = b - clip.start_beat + clip.offset_beats;
                                            let s_pos =
                                                beats_to_samples(local_b, bpm, sr) * rate_ratio;
                                            let mut fade = 1.0_f32;
                                            let into = b - clip.start_beat;
                                            let rem = clip_end - b;
                                            if arefs.fade_in_beats > 0.001
                                                && into < arefs.fade_in_beats
                                            {
                                                fade *= (into / arefs.fade_in_beats) as f32;
                                            }
                                            if arefs.fade_out_beats > 0.001
                                                && rem < arefs.fade_out_beats
                                            {
                                                fade *= (rem / arefs.fade_out_beats) as f32;
                                            }
                                            self.track_l[i] +=
                                                read_cubic_i16(&asset.left, s_pos) * gain * fade;
                                            self.track_r[i] +=
                                                read_cubic_i16(&asset.right, s_pos) * gain * fade;
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Schedule MIDI & Drum Pattern events
                    let node = &mut self.nodes[t_idx];
                    if let Some(inst) = &mut node.instrument {
                        // Apply automated filter cutoff without cloning params
                        if let Some(norm) = auto_cutoff_norm {
                            let cutoff = 40.0 * (16_000.0_f32 / 40.0).powf(norm);
                            match inst {
                                InstrumentEngine::PolySynth(ps) => ps.set_cutoff_hz(cutoff),
                                InstrumentEngine::PlaygroundSynth(pg) => pg.set_cutoff_hz(cutoff),
                                InstrumentEngine::AcidBass(b) => b.set_cutoff_hz(cutoff),
                                _ => {}
                            }
                        }

                        for clip in &track.clips {
                            let clip_end = clip.start_beat + clip.length_beats;
                            if end_beat <= clip.start_beat || start_beat >= clip_end {
                                continue;
                            }
                            match &clip.content {
                                ClipContent::Midi(mc) => {
                                    let pat_len = if clip.loop_clip {
                                        mc.loop_length_beats().max(4.0)
                                    } else {
                                        clip.length_beats.max(4.0)
                                    };
                                    let use_wrap =
                                        clip.loop_clip && clip.length_beats > pat_len + 1.0e-4;
                                    if use_wrap {
                                        let rel_s = (start_beat - clip.start_beat
                                            + clip.offset_beats)
                                            .max(0.0);
                                        let rel_e = (end_beat.min(clip_end) - clip.start_beat
                                            + clip.offset_beats)
                                            .max(rel_s);
                                        let k0 = (rel_s / pat_len).floor() as usize;
                                        let k1 = (rel_e / pat_len).floor() as usize;
                                        for k in k0..=k1 {
                                            let base = clip.start_beat - clip.offset_beats
                                                + k as f64 * pat_len;
                                            let iter_end = (base + pat_len).min(clip_end);
                                            for note in &mc.notes {
                                                if note.start_beat >= pat_len {
                                                    continue;
                                                }
                                                let on_b = base + note.start_beat;
                                                let off_b =
                                                    (on_b + note.duration_beats).min(iter_end);
                                                if on_b >= start_beat
                                                    && on_b < end_beat
                                                    && on_b < clip_end
                                                {
                                                    inst.note_on(note.pitch, note.velocity);
                                                    if (note.pitch as usize) < 128 {
                                                        node.scheduled_notes[note.pitch as usize] =
                                                            true;
                                                    }
                                                }
                                                if off_b >= start_beat && off_b < end_beat {
                                                    inst.note_off(note.pitch);
                                                    if (note.pitch as usize) < 128 {
                                                        node.scheduled_notes[note.pitch as usize] =
                                                            false;
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        for note in &mc.notes {
                                            let local_on = note.start_beat - clip.offset_beats;
                                            if local_on < 0.0 || local_on >= clip.length_beats {
                                                continue;
                                            }
                                            let on_b = clip.start_beat + local_on;
                                            let off_b = (on_b + note.duration_beats).min(clip_end);
                                            if on_b >= start_beat && on_b < end_beat {
                                                inst.note_on(note.pitch, note.velocity);
                                                if (note.pitch as usize) < 128 {
                                                    node.scheduled_notes[note.pitch as usize] =
                                                        true;
                                                }
                                            }
                                            if off_b >= start_beat && off_b < end_beat {
                                                inst.note_off(note.pitch);
                                                if (note.pitch as usize) < 128 {
                                                    node.scheduled_notes[note.pitch as usize] =
                                                        false;
                                                }
                                            }
                                        }
                                    }
                                }
                                ClipContent::Pattern(pat) => {
                                    let sb = pat.step_beats.max(0.05);
                                    let gate_beats = sb * 0.80;
                                    let rel_start =
                                        start_beat - clip.start_beat + clip.offset_beats;
                                    let rel_end = end_beat - clip.start_beat + clip.offset_beats;
                                    let first_step =
                                        ((rel_start / sb).floor() as isize - 1).max(0) as usize;
                                    let last_step = (rel_end / sb).ceil().max(0.0) as usize;

                                    for s in first_step..=last_step {
                                        let swing_offset = if s % 2 == 1 {
                                            pat.swing.clamp(0.0, 0.5) as f64 * sb * 0.5
                                        } else {
                                            0.0
                                        };
                                        let step_b = clip.start_beat - clip.offset_beats
                                            + s as f64 * sb
                                            + swing_offset;
                                        let step_off_b = (step_b + gate_beats).min(clip_end);
                                        let trigger_on = step_b >= clip.start_beat
                                            && step_b >= start_beat
                                            && step_b < end_beat
                                            && step_b < clip_end;
                                        let trigger_off = step_b >= clip.start_beat
                                            && step_b < clip_end
                                            && step_off_b >= start_beat
                                            && step_off_b < end_beat;
                                        if !trigger_on && !trigger_off {
                                            continue;
                                        }
                                        for (lane_idx, lane) in pat.lanes.iter().enumerate() {
                                            let l_steps = lane.steps.max(1) as usize;
                                            let idx = s % l_steps;
                                            let vel =
                                                lane.velocities.get(idx).copied().unwrap_or(0);
                                            if vel == 0 {
                                                continue;
                                            }
                                            let prob =
                                                lane.probabilities.get(idx).copied().unwrap_or(100);
                                            let fire = if prob >= 100 {
                                                true
                                            } else {
                                                let mut rng = XorShift32::new(
                                                    ((s as u32).wrapping_mul(2654435761))
                                                        ^ ((lane_idx as u32 + 1) * 747796405),
                                                );
                                                (rng.next_unipolar() * 100.0) < prob as f32
                                            };
                                            if fire {
                                                let pitch = lane.pad.default_midi_note();
                                                if trigger_on {
                                                    inst.note_on(pitch, vel as f32 / 127.0);
                                                    if (pitch as usize) < 128 {
                                                        node.scheduled_notes[pitch as usize] = true;
                                                    }
                                                }
                                                if trigger_off {
                                                    inst.note_off(pitch);
                                                    if (pitch as usize) < 128 {
                                                        node.scheduled_notes[pitch as usize] =
                                                            false;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                ClipContent::Audio(_) => {}
                            }
                        }
                    }
                }

                let node = &mut self.nodes[t_idx];
                if let Some(inst) = &mut node.instrument {
                    inst.render_add(&mut self.track_l[..frames], &mut self.track_r[..frames]);
                }

                // Silence-aware FX Auto-Sleep: skip FX CPU when track is silent for >180 blocks
                let mut pre_fx_peak = 0.0_f32;
                for i in 0..frames {
                    pre_fx_peak = pre_fx_peak
                        .max(self.track_l[i].abs())
                        .max(self.track_r[i].abs());
                }
                let inst_active = node
                    .instrument
                    .as_ref()
                    .map(|inst| inst.has_active_audio())
                    .unwrap_or(false);
                if pre_fx_peak >= 1.0e-6 || inst_active {
                    node.idle_blocks = 0;
                }

                if node.idle_blocks <= 180 {
                    for (fx, slot) in node.fx_chain.iter_mut().zip(track.fx_chain.iter()) {
                        if !slot.bypassed {
                            let sc_slice = match &slot.params {
                                midnight_dsp::fx::EffectParams::Compressor(cp) => cp
                                    .sidechain_track
                                    .filter(|&sc| {
                                        sc != t_idx && sc < track_count && sc < MAX_TRACKS
                                    })
                                    .map(|sc| {
                                        let off = sc * MAX_BLOCK_SIZE;
                                        (
                                            &self.sc_cache_l[off..off + frames],
                                            &self.sc_cache_r[off..off + frames],
                                        )
                                    }),
                                _ => None,
                            };
                            fx.process_block_with_sidechain(
                                &mut self.track_l[..frames],
                                &mut self.track_r[..frames],
                                sc_slice,
                            );
                        }
                    }
                    let mut post_fx_peak = pre_fx_peak;
                    if !node.fx_chain.is_empty() {
                        for i in 0..frames {
                            post_fx_peak = post_fx_peak
                                .max(self.track_l[i].abs())
                                .max(self.track_r[i].abs());
                        }
                    }
                    if post_fx_peak < 1.0e-6 && !inst_active {
                        node.idle_blocks = node.idle_blocks.saturating_add(1);
                    } else {
                        node.idle_blocks = 0;
                    }
                }
            }

            if t_idx < MAX_TRACKS {
                let sc_off = t_idx * MAX_BLOCK_SIZE;
                if audible {
                    self.sc_cache_l[sc_off..sc_off + frames]
                        .copy_from_slice(&self.track_l[..frames]);
                    self.sc_cache_r[sc_off..sc_off + frames]
                        .copy_from_slice(&self.track_r[..frames]);
                } else {
                    self.sc_cache_l[sc_off..sc_off + frames].fill(0.0);
                    self.sc_cache_r[sc_off..sc_off + frames].fill(0.0);
                }
            }

            let node = &mut self.nodes[t_idx];
            if let Some(p) = auto_pan_override {
                node.pan_smooth.set_target(p);
            }
            if let Some(rs) = auto_rev_override {
                node.rev_send_smooth.set_target(rs);
            }
            if let Some(ds) = auto_del_override {
                node.del_send_smooth.set_target(ds);
            }

            let mut track_peak = 0.0_f32;
            for i in 0..frames {
                let vol = node.vol_smooth.next_sample() * auto_vol_mult;
                let pan = node.pan_smooth.next_sample();
                let rev_s = node.rev_send_smooth.next_sample();
                let del_s = node.del_send_smooth.next_sample();

                let (pl, pr) = equal_power_pan(pan);
                // Center-normalized equal power (+3 dB so pan=0 gives unity gain 1.0)
                let gl = vol * pl * core::f32::consts::SQRT_2;
                let gr = vol * pr * core::f32::consts::SQRT_2;

                let sl = self.track_l[i] * gl;
                let sr_samp = self.track_r[i] * gr;
                track_peak = track_peak.max(sl.abs()).max(sr_samp.abs());

                if audible {
                    self.mix_l[i] += sl;
                    self.mix_r[i] += sr_samp;
                    self.rev_in_l[i] += sl * rev_s;
                    self.rev_in_r[i] += sr_samp * rev_s;
                    self.del_in_l[i] += sl * del_s;
                    self.del_in_r[i] += sr_samp * del_s;
                }
            }
            node.peak = flush_denormal((node.peak * 0.92).max(track_peak));
        }

        // Send buses: Reverb & Ping-Pong Delay with silence-aware auto-sleep
        let mut rev_in_pk = 0.0_f32;
        let mut del_in_pk = 0.0_f32;
        for i in 0..frames {
            rev_in_pk = rev_in_pk
                .max(self.rev_in_l[i].abs())
                .max(self.rev_in_r[i].abs());
            del_in_pk = del_in_pk
                .max(self.del_in_l[i].abs())
                .max(self.del_in_r[i].abs());
        }
        if rev_in_pk >= 1.0e-6 {
            self.rev_idle_blocks = 0;
        }
        if self.rev_idle_blocks <= 350 {
            self.reverb_send
                .process_block(&mut self.rev_in_l[..frames], &mut self.rev_in_r[..frames]);
            let mut out_pk = rev_in_pk;
            for i in 0..frames {
                out_pk = out_pk
                    .max(self.rev_in_l[i].abs())
                    .max(self.rev_in_r[i].abs());
            }
            if out_pk < 1.0e-6 {
                self.rev_idle_blocks = self.rev_idle_blocks.saturating_add(1);
            } else {
                self.rev_idle_blocks = 0;
            }
        }

        if del_in_pk >= 1.0e-6 {
            self.del_idle_blocks = 0;
        }
        if self.del_idle_blocks <= 350 {
            self.delay_send
                .process_block(&mut self.del_in_l[..frames], &mut self.del_in_r[..frames]);
            let mut out_pk = del_in_pk;
            for i in 0..frames {
                out_pk = out_pk
                    .max(self.del_in_l[i].abs())
                    .max(self.del_in_r[i].abs());
            }
            if out_pk < 1.0e-6 {
                self.del_idle_blocks = self.del_idle_blocks.saturating_add(1);
            } else {
                self.del_idle_blocks = 0;
            }
        }

        for i in 0..frames {
            self.mix_l[i] += self.rev_in_l[i] + self.del_in_l[i];
            self.mix_r[i] += self.rev_in_r[i] + self.del_in_r[i];
        }

        // Built-in Multi-Instrument Playground audition / sequence / recorder / take preview
        let pg_active = self.playground_seq.is_playing()
            || self.playground_inst.has_active_audio()
            || self.playground_recording
            || self.playground_preview_playing;
        if pg_active {
            self.playground_l[..frames].fill(0.0);
            self.playground_r[..frames].fill(0.0);
            self.playground_seq.process_block(
                &mut self.playground_inst,
                &mut self.playground_l[..frames],
                &mut self.playground_r[..frames],
                sr,
            );
            self.playground_inst.render_add(
                &mut self.playground_l[..frames],
                &mut self.playground_r[..frames],
            );
            if self.playground_recording {
                if let Some(tx) = &self.playground_rec_tx {
                    for i in 0..frames {
                        let sl = (sanitize_sample(self.playground_l[i]).clamp(-1.0, 1.0) * 32767.0)
                            .round() as i16;
                        let sr_s = (sanitize_sample(self.playground_r[i]).clamp(-1.0, 1.0)
                            * 32767.0)
                            .round() as i16;
                        let _ = tx.try_push([sl, sr_s]);
                    }
                }
            }
            if self.playground_preview_playing {
                if let Some(asset) = &self.playground_preview_asset {
                    let total_len = asset.left.len().min(asset.right.len());
                    for i in 0..frames {
                        if self.playground_preview_pos < total_len {
                            let idx = self.playground_preview_pos;
                            self.playground_l[i] += asset.left[idx] as f32 / 32768.0;
                            self.playground_r[i] += asset.right[idx] as f32 / 32768.0;
                            self.playground_preview_pos += 1;
                        } else {
                            self.playground_preview_playing = false;
                            break;
                        }
                    }
                } else {
                    self.playground_preview_playing = false;
                }
            }
            let mut pk_l = 0.0_f32;
            let mut pk_r = 0.0_f32;
            for i in 0..frames {
                let pl = sanitize_sample(self.playground_l[i]);
                let pr = sanitize_sample(self.playground_r[i]);
                pk_l = pk_l.max(pl.abs());
                pk_r = pk_r.max(pr.abs());
                self.mix_l[i] += pl;
                self.mix_r[i] += pr;
            }
            self.playground_peak_l = flush_denormal((self.playground_peak_l * 0.85).max(pk_l));
            self.playground_peak_r = flush_denormal((self.playground_peak_r * 0.85).max(pk_r));
            for s_idx in 0..PLAYGROUND_SCOPE_LEN {
                let src_idx = (s_idx * frames) / PLAYGROUND_SCOPE_LEN;
                self.playground_scope[s_idx] =
                    0.5 * (self.playground_l[src_idx] + self.playground_r[src_idx]);
            }
        } else {
            if let InstrumentEngine::PlaygroundSynth(s) = &mut self.playground_inst {
                s.advance_idle_lfo(frames);
            }
            self.playground_peak_l = flush_denormal(self.playground_peak_l * 0.80);
            self.playground_peak_r = flush_denormal(self.playground_peak_r * 0.80);
            for s in &mut self.playground_scope {
                *s = flush_denormal(*s * 0.72);
            }
        }

        // Metronome click
        if self.playing && self.project.metronome_enabled {
            let bpb = self.project.time_sig.numerator.max(1) as u64;
            let prev_beat_idx = start_beat.floor() as u64;
            let next_beat_idx = end_beat.floor() as u64;
            if next_beat_idx > prev_beat_idx || (start_beat == 0.0 && self.metro_env < 0.01) {
                let beat_in_bar = next_beat_idx % bpb;
                self.metro_env = self.project.metronome_volume.clamp(0.0, 1.0) * 0.7;
                self.metro_freq = if beat_in_bar == 0 { 1100.0 } else { 760.0 };
                self.metro_phase = 0.0;
            }
            if self.metro_env > 1.0e-4 {
                let decay = (-1.0 / (0.015 * sr)).exp();
                for i in 0..frames {
                    let click = (self.metro_phase * TAU).sin() * self.metro_env;
                    self.metro_phase = (self.metro_phase + self.metro_freq / sr).fract();
                    self.metro_env = flush_denormal(self.metro_env * decay);
                    self.mix_l[i] += click;
                    self.mix_r[i] += click;
                }
            }
        }

        // Master FX chain
        for (fx, slot) in self.master_fx.iter_mut().zip(self.project.master_fx.iter()) {
            if !slot.bypassed {
                fx.process_block(&mut self.mix_l[..frames], &mut self.mix_r[..frames]);
            }
        }

        // Master volume + 5 Hz DC blocker + brickwall lookahead limiter
        let dc_r = 1.0 - (2.0 * core::f32::consts::PI * 5.0 / sr).min(0.05);
        for i in 0..frames {
            let mv = self.master_vol_smooth.next_sample();
            let xl = sanitize_sample(self.mix_l[i] * mv);
            let xr = sanitize_sample(self.mix_r[i] * mv);

            let yl = flush_denormal(xl - self.dc_x_l + dc_r * self.dc_y_l);
            self.dc_x_l = xl;
            self.dc_y_l = yl;

            let yr = flush_denormal(xr - self.dc_x_r + dc_r * self.dc_y_r);
            self.dc_x_r = xr;
            self.dc_y_r = yr;

            self.mix_l[i] = yl;
            self.mix_r[i] = yr;
        }
        self.master_limiter
            .process_block(&mut self.mix_l[..frames], &mut self.mix_r[..frames]);

        out_left[..frames].copy_from_slice(&self.mix_l[..frames]);
        out_right[..frames].copy_from_slice(&self.mix_r[..frames]);

        // Metering + Oscilloscope + FFT spectrum update
        self.master_meter
            .process_block(&out_left[..frames], &out_right[..frames]);

        let scope_take = frames.min(SCOPE_LEN);
        let shift = SCOPE_LEN - scope_take;
        if shift > 0 {
            self.scope_l.copy_within(scope_take.., 0);
            self.scope_r.copy_within(scope_take.., 0);
        }
        self.scope_l[shift..].copy_from_slice(&out_left[frames - scope_take..frames]);
        self.scope_r[shift..].copy_from_slice(&out_right[frames - scope_take..frames]);

        let fft_len = self.fft_ring.len();
        for i in 0..frames {
            self.fft_ring[self.fft_pos] = 0.5 * (out_left[i] + out_right[i]);
            self.fft_pos = (self.fft_pos + 1) % fft_len;
        }
        self.fft_frame_counter += frames;
        let fft_stride = if self.eco_mode { 4096 } else { 1024 };
        if self.fft_frame_counter >= fft_stride {
            self.fft_frame_counter = 0;
            let mut linear_buf = [0.0_f32; 1024];
            let first = fft_len - self.fft_pos;
            linear_buf[..first].copy_from_slice(&self.fft_ring[self.fft_pos..]);
            linear_buf[first..].copy_from_slice(&self.fft_ring[..self.fft_pos]);
            self.fft
                .compute_spectrum_bars(&linear_buf, sr, &mut self.spectrum_bars);
        }

        let t_len = self.tuner_ring.len();
        for i in 0..frames {
            self.tuner_ring[self.tuner_pos] = 0.5 * (out_left[i] + out_right[i]);
            self.tuner_pos = (self.tuner_pos + 1) % t_len;
        }
        self.tuner_frame_counter += frames;
        let tuner_stride = if self.eco_mode { 4096 } else { 2048 };
        if self.tuner_frame_counter >= tuner_stride {
            self.tuner_frame_counter = 0;
            let mut linear_tuner = [0.0_f32; 2048];
            let first = t_len - self.tuner_pos;
            linear_tuner[..first].copy_from_slice(&self.tuner_ring[self.tuner_pos..]);
            linear_tuner[first..].copy_from_slice(&self.tuner_ring[..self.tuner_pos]);
            self.tuner_reading = self.pitch_detector.analyze(&linear_tuner, sr);
        }

        if self.playing {
            self.playhead_beat = end_beat;
        }
    }

    pub fn snapshot_telemetry(
        &self,
        cpu_load_pct: f32,
        xrun_count: u64,
        buffer_size: usize,
        backend_name: &'static str,
    ) -> EngineTelemetry {
        let mut track_peaks = [0.0_f32; MAX_TRACKS];
        for (i, n) in self.nodes.iter().take(MAX_TRACKS).enumerate() {
            track_peaks[i] = n.peak;
        }
        let mut active_voices = 0_u32;
        for n in &self.nodes {
            if let Some(inst) = &n.instrument {
                active_voices += inst.active_voice_count() as u32;
            }
        }
        active_voices += self.playground_inst.active_voice_count() as u32;
        let mut pg_tel = match &self.playground_inst {
            InstrumentEngine::PlaygroundSynth(s) => s.telemetry(),
            _ => PlaygroundTelemetry::default(),
        };
        pg_tel.active_voices = self.playground_inst.active_voice_count().min(255) as u8;
        pg_tel.seq_playing = self.playground_seq.is_playing();
        pg_tel.seq_progress = self.playground_seq.progress();
        pg_tel.peak_l = self.playground_peak_l;
        pg_tel.peak_r = self.playground_peak_r;
        pg_tel.preview_playing = self.playground_preview_playing;
        pg_tel.preview_progress = if let Some(asset) = &self.playground_preview_asset {
            let len = asset.left.len().max(1);
            (self.playground_preview_pos as f32 / len as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        pg_tel.scope = self.playground_scope;
        let sleeping_tracks = self.nodes.iter().filter(|n| n.idle_blocks > 180).count() as u32;
        EngineTelemetry {
            playing: self.playing,
            playhead_beat: self.playhead_beat,
            cpu_load_pct,
            xrun_count,
            sample_rate: self.sample_rate as u32,
            buffer_size,
            backend_name,
            master_meter: self.master_meter.reading(),
            track_peaks,
            scope_l: self.scope_l,
            scope_r: self.scope_r,
            spectrum_bars: self.spectrum_bars,
            active_voices,
            sleeping_tracks,
            tuner: self.tuner_reading,
            playground: pg_tel,
        }
    }

    pub fn sleeping_tracks_count(&self) -> u32 {
        self.nodes.iter().filter(|n| n.idle_blocks > 180).count() as u32
    }

    pub fn tuner_reading(&self) -> TunerReading {
        self.tuner_reading
    }

    /// Expose find_asset check for callers verifying loaded audio clips.
    pub fn has_asset(&self, id: u64) -> bool {
        self.find_asset(id).is_some()
    }
}
