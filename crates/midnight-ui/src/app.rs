//! Main MidnightDAW Studio GUI shell (`MidnightApp`): transport, menus, 8GB RAM HUD,
//! timeline + tabbed studio dock + collapsible QWERTY keyboard.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, Key};
use midnight_dsp::synth::{DrumPadId, InstrumentParams};
use midnight_engine::{
    freeze_track, render_project_to_wav, AudioBackendKind, AudioEngine, EngineCommand,
    EngineHandle, MidiInputHandle, OfflineRenderOptions,
};
use midnight_model::{
    build_demo_project, export_midi_file, import_midi_file, read_wav_as_asset, write_wav_stereo,
    AudioAsset, AudioClipRef, BarBeatTick, Clip, ClipContent, DemoKind, GridSnap, HistoryStack,
    MidiClip, MidiNote, NoteName, Project, ScaleKind, Track, TrackKind,
};

use crate::drum_seq::{show_drum_seq, DrumSeqState};
use crate::file_browser::{FileBrowserModal, FileDialogMode, FileDialogResult};
use crate::instrument_rack::{show_instrument_rack, InstrumentRackState};
use crate::keyboard::{show_keyboard_bar, KeyboardState};
use crate::mixer::{show_mixer, MixerState};
use crate::piano_roll::{show_piano_roll, PianoRollState};
use crate::playground::{show_playground, PlaygroundState};
use crate::theme::{
    apply_midnight_theme, badge_pill, pill_toggle, stereo_meter_bar, studio_tab_button,
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET, BG_CARD, BG_DARKEST,
    BG_PANEL, BG_SURFACE, BORDER, TEXT_MUTED, TEXT_PRIMARY,
};
use crate::timeline::{show_timeline, TimelineState};
use crate::visualizer::{show_audio_lab, LabState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioTab {
    PianoRoll,
    DrumSeq,
    Instrument,
    MixerFx,
    AudioLab,
}

impl StudioTab {
    const ALL: [(Self, &str); 5] = [
        (Self::PianoRoll, "🎹 Piano Roll"),
        (Self::DrumSeq, "🥁 Drum Sequencer"),
        (Self::Instrument, "🎛 Instrument"),
        (Self::MixerFx, "🎚 Mixer & FX"),
        (Self::AudioLab, "📊 Lab & Chords"),
    ];
}

#[cfg(target_os = "macos")]
const PRIMARY_MOD: &str = "Cmd";
#[cfg(not(target_os = "macos"))]
const PRIMARY_MOD: &str = "Ctrl";

#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessMemStats {
    pub rss_mb: f32,
    pub pss_mb: f32,
    pub private_dirty_mb: f32,
}

#[cfg(target_os = "linux")]
pub fn read_process_mem_stats() -> ProcessMemStats {
    let mut stats = ProcessMemStats::default();
    if let Ok(rollup) = std::fs::read_to_string("/proc/self/smaps_rollup") {
        for line in rollup.lines() {
            let parse_kb = |prefix: &str| -> Option<f32> {
                line.strip_prefix(prefix)?
                    .split_whitespace()
                    .next()?
                    .parse::<f32>()
                    .ok()
                    .map(|kb| kb / 1024.0)
            };
            if let Some(v) = parse_kb("Rss:") {
                stats.rss_mb = v;
            } else if let Some(v) = parse_kb("Pss:") {
                stats.pss_mb = v;
            } else if let Some(v) = parse_kb("Private_Dirty:") {
                stats.private_dirty_mb = v;
            }
        }
        return stats;
    }
    stats.rss_mb = read_process_rss_mb();
    stats.pss_mb = stats.rss_mb;
    stats
}

#[cfg(target_os = "linux")]
pub fn read_process_rss_mb() -> f32 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                if let Some(kb) = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f32>().ok())
                {
                    return kb / 1024.0;
                }
            }
        }
    }
    0.0
}

#[cfg(target_os = "linux")]
pub fn detect_system_ram_gb() -> Option<f32> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in meminfo.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb = rest.split_whitespace().next()?.parse::<f32>().ok()?;
            return Some(kb / (1024.0 * 1024.0));
        }
    }
    None
}

#[cfg(target_os = "macos")]
pub fn read_process_mem_stats() -> ProcessMemStats {
    let rss = read_process_rss_mb();
    ProcessMemStats {
        rss_mb: rss,
        pss_mb: rss,
        private_dirty_mb: 0.0,
    }
}

#[cfg(target_os = "macos")]
pub fn read_process_rss_mb() -> f32 {
    const MACH_TASK_BASIC_INFO: i32 = 20;

    #[repr(C)]
    struct MachTaskBasicInfo {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: [i32; 2],
        system_time: [i32; 2],
        policy: i32,
        suspend_count: i32,
    }

    extern "C" {
        static mach_task_self_: u32;
        fn task_info(
            target_task: u32,
            flavor: i32,
            task_info_out: *mut u32,
            task_info_out_cnt: *mut u32,
        ) -> i32;
    }

    let mut info = MachTaskBasicInfo {
        virtual_size: 0,
        resident_size: 0,
        resident_size_max: 0,
        user_time: [0, 0],
        system_time: [0, 0],
        policy: 0,
        suspend_count: 0,
    };
    let mut count = (std::mem::size_of::<MachTaskBasicInfo>() / std::mem::size_of::<u32>()) as u32;
    let kr = unsafe {
        task_info(
            mach_task_self_,
            MACH_TASK_BASIC_INFO,
            (&mut info as *mut MachTaskBasicInfo).cast::<u32>(),
            &mut count,
        )
    };
    if kr == 0 {
        info.resident_size as f32 / (1024.0 * 1024.0)
    } else {
        0.0
    }
}

#[cfg(target_os = "macos")]
pub fn detect_system_ram_gb() -> Option<f32> {
    use core::ffi::{c_char, c_void};

    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *const c_void,
            newlen: usize,
        ) -> i32;
    }

    let mut mem_bytes: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let rc = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut mem_bytes as *mut u64).cast::<c_void>(),
            &mut size,
            std::ptr::null(),
            0,
        )
    };
    if rc == 0 && mem_bytes > 0 {
        Some(mem_bytes as f32 / (1024.0 * 1024.0 * 1024.0))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
pub fn read_process_mem_stats() -> ProcessMemStats {
    use core::ffi::c_void;

    #[repr(C)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            ppsmem_counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    let mut counters = ProcessMemoryCountersEx {
        cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
        private_usage: 0,
    };
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    if ok != 0 {
        let rss_mb = counters.working_set_size as f32 / (1024.0 * 1024.0);
        let private_dirty_mb = counters.private_usage as f32 / (1024.0 * 1024.0);
        ProcessMemStats {
            rss_mb,
            pss_mb: rss_mb,
            private_dirty_mb,
        }
    } else {
        ProcessMemStats::default()
    }
}

#[cfg(target_os = "windows")]
pub fn read_process_rss_mb() -> f32 {
    read_process_mem_stats().rss_mb
}

#[cfg(target_os = "windows")]
pub fn detect_system_ram_gb() -> Option<f32> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok != 0 && status.ull_total_phys > 0 {
        Some(status.ull_total_phys as f32 / (1024.0 * 1024.0 * 1024.0))
    } else {
        None
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn read_process_mem_stats() -> ProcessMemStats {
    ProcessMemStats::default()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn read_process_rss_mb() -> f32 {
    0.0
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn detect_system_ram_gb() -> Option<f32> {
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ZoomTarget {
    Timeline,
    PianoRoll,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ZoomKeyAction {
    In,
    Out,
    Reset,
}

fn classify_zoom_key(key: Key, physical_key: Option<Key>, shift: bool) -> Option<ZoomKeyAction> {
    match key {
        Key::Plus | Key::Equals => Some(ZoomKeyAction::In),
        Key::Minus => Some(ZoomKeyAction::Out),
        Key::Num0 if !shift => Some(ZoomKeyAction::Reset),
        _ => match physical_key {
            Some(Key::Plus | Key::Equals) => Some(ZoomKeyAction::In),
            Some(Key::Minus) => Some(ZoomKeyAction::Out),
            Some(Key::Num0) if !shift => Some(ZoomKeyAction::Reset),
            _ => None,
        },
    }
}

fn consume_zoom_key(input: &mut egui::InputState, require_alt: bool) -> Option<ZoomKeyAction> {
    let mut matched = None;
    input.events.retain(|event| {
        if let egui::Event::Key {
            key,
            physical_key,
            pressed: true,
            modifiers,
            ..
        } = event
        {
            if (modifiers.ctrl || modifiers.command) && modifiers.alt == require_alt {
                if let Some(action) = classify_zoom_key(*key, *physical_key, modifiers.shift) {
                    if matched.is_none() {
                        matched = Some(action);
                    }
                    return false;
                }
            }
        }
        true
    });
    matched
}

pub struct MidnightApp {
    project: Project,
    history: HistoryStack,
    assets: HashMap<u64, Arc<AudioAsset>>,
    engine: EngineHandle,
    backend_kind: AudioBackendKind,
    buffer_size: usize,
    sample_rate: u32,
    eco_mode: bool,

    selected_track: usize,
    selected_clip: Option<(usize, u64)>,
    grid_snap: GridSnap,
    active_tab: StudioTab,
    show_playground: bool,
    show_keyboard: bool,
    show_help: bool,

    timeline: TimelineState,
    piano_roll: PianoRollState,
    last_zoom_target: ZoomTarget,
    drum_seq: DrumSeqState,
    inst_rack: InstrumentRackState,
    mixer: MixerState,
    lab: LabState,
    keyboard: KeyboardState,
    playground: PlaygroundState,
    file_modal: FileBrowserModal,
    pending_wav_track: Option<usize>,
    pending_drum_sample: Option<(usize, DrumPadId)>,
    pending_playground_wav_take: Option<(String, Vec<i16>, Vec<i16>, u32)>,
    midi_in: MidiInputHandle,

    tap_times: Vec<Instant>,
    last_mem_check: Instant,
    cached_mem: ProcessMemStats,
    recording: bool,
    rec_active_notes: HashMap<u8, (usize, f64, f32)>,
    midi_note_tracks: HashMap<u8, usize>,
    rec_undo_pushed: bool,
    status_msg: String,
    last_project_path: Option<PathBuf>,
    copied_clip: Option<Clip>,
    copied_notes: Vec<MidiNote>,
    smoke_test_frames_left: Option<u32>,
}

impl MidnightApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        demo: DemoKind,
        backend: AudioBackendKind,
        smoke_test_frames: Option<u32>,
        force_eco: bool,
    ) -> Self {
        apply_midnight_theme(&cc.egui_ctx);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);

        let ram_gb = detect_system_ram_gb();
        let eco_mode = force_eco || ram_gb.map(|gb| gb <= 8.5).unwrap_or(false);

        let project = build_demo_project(demo);
        let buffer_size = 512;
        let sample_rate = project.sample_rate;
        let engine = AudioEngine::start(backend, buffer_size, sample_rate);
        engine.send(EngineCommand::LoadProject {
            project: Box::new(project.clone()),
            assets: Vec::new(),
        });
        let history = HistoryStack::new(if eco_mode { 24 } else { 64 });
        if eco_mode {
            engine.send(EngineCommand::SetEcoMode(true));
        }
        if smoke_test_frames.is_some() {
            engine.send(EngineCommand::Play);
        }

        let midi_in = MidiInputHandle::start();

        let initial_tab = match project.tracks.first().map(|t| &t.kind) {
            Some(TrackKind::Instrument(p))
                if matches!(p.as_ref(), InstrumentParams::DrumKit(_)) =>
            {
                StudioTab::DrumSeq
            }
            _ => StudioTab::PianoRoll,
        };
        let mut status_msg = if project.tracks.is_empty() {
            format!(
                "Ready for a new project (zero sound) | Audio: {}",
                engine.backend_name
            )
        } else {
            format!("Loaded '{}' | Audio: {}", project.name, engine.backend_name)
        };
        if eco_mode {
            if let Some(gb) = ram_gb {
                status_msg.push_str(&format!(" | 8GB Eco On ({gb:.1}GB RAM)"));
            } else {
                status_msg.push_str(" | Eco On");
            }
        }
        if midi_in.available {
            status_msg.push_str(" | MIDI In Ready");
        }

        Self {
            project,
            history,
            assets: HashMap::new(),
            engine,
            backend_kind: backend,
            buffer_size,
            sample_rate,
            eco_mode,

            selected_track: 0,
            selected_clip: None,
            grid_snap: GridSnap::Sixteenth,
            active_tab: initial_tab,
            show_playground: false,
            show_keyboard: true,
            show_help: false,

            timeline: TimelineState::default(),
            piano_roll: PianoRollState::default(),
            last_zoom_target: if initial_tab == StudioTab::PianoRoll {
                ZoomTarget::PianoRoll
            } else {
                ZoomTarget::Timeline
            },
            drum_seq: DrumSeqState::default(),
            inst_rack: InstrumentRackState::default(),
            mixer: MixerState::default(),
            lab: LabState::default(),
            keyboard: KeyboardState::default(),
            playground: PlaygroundState::default(),
            file_modal: FileBrowserModal::new(),
            pending_wav_track: None,
            pending_drum_sample: None,
            pending_playground_wav_take: None,
            midi_in,

            tap_times: Vec::with_capacity(6),
            last_mem_check: Instant::now() - Duration::from_secs(2),
            cached_mem: read_process_mem_stats(),
            recording: false,
            rec_active_notes: HashMap::new(),
            midi_note_tracks: HashMap::new(),
            rec_undo_pushed: false,
            status_msg,
            last_project_path: None,
            copied_clip: None,
            copied_notes: Vec::new(),
            smoke_test_frames_left: smoke_test_frames,
        }
    }

    fn restart_audio_engine(&mut self) {
        let was_playing = self.engine.poll_telemetry().playing;
        let beat = self.engine.poll_telemetry().playhead_beat;
        let assets_vec: Vec<Arc<AudioAsset>> = self.assets.values().cloned().collect();
        self.engine = AudioEngine::start(self.backend_kind, self.buffer_size, self.sample_rate);
        self.engine.send(EngineCommand::LoadProject {
            project: Box::new(self.project.clone()),
            assets: assets_vec,
        });
        self.engine.send(EngineCommand::SeekBeat(beat));
        self.engine.send(EngineCommand::SetEcoMode(self.eco_mode));
        self.engine
            .send(EngineCommand::PlaygroundSetInstrument(Box::new(
                self.playground.active_params(),
            )));
        self.engine.send(EngineCommand::PlaygroundSetSequence {
            kind: self.playground.sequence,
            playing: self.playground.seq_playing,
        });
        if was_playing {
            self.engine.send(EngineCommand::Play);
        }
        self.status_msg = format!(
            "Audio restarted: {} ({} Hz / {} smp)",
            self.engine.backend_name, self.engine.sample_rate, self.engine.buffer_size
        );
    }

    fn close_playground(&mut self) {
        self.show_playground = false;
        self.playground.reset_active_notes();
        self.engine.send(EngineCommand::PlaygroundSetSequence {
            kind: self.playground.sequence,
            playing: false,
        });
        self.engine.send(EngineCommand::PlaygroundPreviewTake(None));
        self.engine.send(EngineCommand::PlaygroundAllNotesOff);
    }

    fn copy_playground_recording_to_clipboard(
        &mut self,
        name: String,
        left_i16: Vec<i16>,
        right_i16: Vec<i16>,
        sr: u32,
    ) {
        let asset_id = self.project.alloc_id();
        let asset = AudioAsset::from_stereo_i16(asset_id, name.clone(), sr, left_i16, right_i16);
        let dur_beats = ((asset.duration_secs() * self.project.bpm as f64) / 60.0).max(1.0);
        self.assets.insert(asset_id, Arc::new(asset));
        self.sync_assets_to_engine();
        self.copied_clip = Some(Clip {
            id: 0,
            name: name.clone(),
            start_beat: 0.0,
            length_beats: dur_beats,
            offset_beats: 0.0,
            loop_clip: false,
            color: None,
            content: ClipContent::Audio(AudioClipRef {
                asset_id,
                gain_db: 0.0,
                fade_in_beats: 0.02,
                fade_out_beats: 0.05,
            }),
        });
        self.status_msg = format!(
            "Copied recording '{name}' — switch to Main Project & press {PRIMARY_MOD}+V (or click Paste)"
        );
    }

    fn send_playground_recording_to_project(
        &mut self,
        name: String,
        left_i16: Vec<i16>,
        right_i16: Vec<i16>,
        sr: u32,
    ) {
        self.history.push_state(&self.project);
        let asset_id = self.project.alloc_id();
        let asset = AudioAsset::from_stereo_i16(asset_id, name.clone(), sr, left_i16, right_i16);
        let dur_beats = ((asset.duration_secs() * self.project.bpm as f64) / 60.0).max(1.0);
        self.assets.insert(asset_id, Arc::new(asset));
        let tid = self.project.alloc_id();
        let cid = self.project.alloc_id();
        let clip_proto = Clip {
            id: cid,
            name: name.clone(),
            start_beat: 0.0,
            length_beats: dur_beats,
            offset_beats: 0.0,
            loop_clip: false,
            color: None,
            content: ClipContent::Audio(AudioClipRef {
                asset_id,
                gain_db: 0.0,
                fade_in_beats: 0.02,
                fade_out_beats: 0.05,
            }),
        };
        self.copied_clip = Some(clip_proto.clone());
        let mut tr = Track::new_audio(tid, name.clone(), [52, 211, 153]);
        tr.clips.push(clip_proto);
        self.project.tracks.push(tr);
        self.selected_track = self.project.tracks.len() - 1;
        self.selected_clip = Some((self.selected_track, cid));
        self.sync_assets_to_engine();
        self.sync_project_to_engine();
        self.status_msg = format!(
            "Added '{name}' to Timeline (also copied — press {PRIMARY_MOD}+V to paste more copies)"
        );
    }

    fn release_keyboard_notes(&mut self) {
        for c in self.keyboard.release_all() {
            self.engine.send(c);
        }
        for (note, track_idx) in self.midi_note_tracks.drain() {
            self.engine
                .send(EngineCommand::AuditionNoteOff { track_idx, note });
        }
    }

    fn load_demo(&mut self, kind: DemoKind) {
        self.release_keyboard_notes();
        self.recording = false;
        self.rec_active_notes.clear();
        self.rec_undo_pushed = false;
        self.drum_seq.pad_sample_names.clear();
        self.history.clear();
        self.assets.clear();
        self.project = build_demo_project(kind);
        self.selected_track = 0;
        self.selected_clip = None;
        self.last_project_path = None;
        self.engine.send(EngineCommand::Stop);
        self.engine.send(EngineCommand::LoadProject {
            project: Box::new(self.project.clone()),
            assets: Vec::new(),
        });
        self.status_msg = format!("Loaded demo: {}", kind.name());
    }

    fn sync_project_to_engine(&self) {
        self.engine
            .send(EngineCommand::SyncProject(Box::new(self.project.clone())));
    }

    fn sync_assets_to_engine(&self) {
        let list: Vec<Arc<AudioAsset>> = self.assets.values().cloned().collect();
        self.engine.send(EngineCommand::UpdateAssets(list));
    }

    fn do_undo(&mut self) {
        if let Some(prev) = self.history.undo(&self.project) {
            self.project = prev;
            self.selected_track = self
                .selected_track
                .min(self.project.tracks.len().saturating_sub(1));
            self.sync_project_to_engine();
            self.status_msg = "Undo".to_string();
        }
    }

    fn do_redo(&mut self) {
        if let Some(next) = self.history.redo(&self.project) {
            self.project = next;
            self.selected_track = self
                .selected_track
                .min(self.project.tracks.len().saturating_sub(1));
            self.sync_project_to_engine();
            self.status_msg = "Redo".to_string();
        }
    }

    fn active_midi_clip_mut(&mut self) -> Option<(usize, usize)> {
        let track = self.project.tracks.get(self.selected_track)?;
        let sel_id = self
            .selected_clip
            .filter(|(ti, _)| *ti == self.selected_track)
            .map(|(_, cid)| cid);
        let c_idx = sel_id
            .and_then(|id| {
                track
                    .clips
                    .iter()
                    .position(|c| c.id == id && matches!(c.content, ClipContent::Midi(_)))
            })
            .or_else(|| {
                track
                    .clips
                    .iter()
                    .position(|c| matches!(c.content, ClipContent::Midi(_)))
            })?;
        Some((self.selected_track, c_idx))
    }

    fn copy_selection(&mut self) {
        if self.active_tab == StudioTab::PianoRoll && self.piano_roll.hovered {
            if let Some((ti, ci)) = self.active_midi_clip_mut() {
                if let ClipContent::Midi(mc) = &self.project.tracks[ti].clips[ci].content {
                    self.copied_notes = mc.notes.clone();
                    self.status_msg = format!("Copied {} MIDI notes", self.copied_notes.len());
                    return;
                }
            }
        }
        if let Some((ti, cid)) = self.selected_clip {
            if let Some(clip) = self
                .project
                .tracks
                .get(ti)
                .and_then(|t| t.clips.iter().find(|c| c.id == cid))
            {
                self.copied_clip = Some(clip.clone());
                self.status_msg = format!("Copied clip '{}'", clip.name);
                return;
            }
        }
        self.status_msg = "Nothing selected to copy".to_string();
    }

    fn paste_clip_at(
        &mut self,
        target_track: Option<usize>,
        target_beat: Option<f64>,
        force_new_track: bool,
        playhead_beat: f64,
    ) {
        let Some(mut clip) = self.copied_clip.clone() else {
            self.status_msg = "Nothing in clipboard to paste".to_string();
            return;
        };
        self.history.push_state(&self.project);

        let compatible_existing = if force_new_track {
            None
        } else {
            let idx = target_track.unwrap_or(self.selected_track);
            self.project.tracks.get(idx).and_then(|tr| {
                let ok = matches!(
                    (&tr.kind, &clip.content),
                    (TrackKind::Audio, ClipContent::Audio(_))
                        | (
                            TrackKind::Instrument(_),
                            ClipContent::Midi(_) | ClipContent::Pattern(_)
                        )
                );
                ok.then_some(idx)
            })
        };

        let dest_track = match compatible_existing {
            Some(idx) => idx,
            None => {
                let tid = self.project.alloc_id();
                let new_tr = match &clip.content {
                    ClipContent::Audio(_) => {
                        Track::new_audio(tid, clip.name.clone(), [52, 211, 153])
                    }
                    ClipContent::Pattern(_) => Track::new_instrument(
                        tid,
                        format!("Drums {}", self.project.tracks.len() + 1),
                        [251, 113, 133],
                        InstrumentParams::DrumKit(midnight_dsp::synth::DrumKitParams::default()),
                    ),
                    ClipContent::Midi(_) => Track::new_instrument(
                        tid,
                        format!("Synth {}", self.project.tracks.len() + 1),
                        [56, 189, 248],
                        InstrumentParams::default(),
                    ),
                };
                self.project.tracks.push(new_tr);
                self.project.tracks.len() - 1
            }
        };

        let desired_beat = target_beat
            .unwrap_or_else(|| self.grid_snap.snap_beat(playhead_beat))
            .max(0.0);
        let placed_beat = compute_non_overlapping_paste_beat(
            &self.project.tracks[dest_track].clips,
            desired_beat,
            clip.length_beats,
        );

        clip.id = self.project.alloc_id();
        clip.start_beat = placed_beat;
        let pasted_id = clip.id;
        let pasted_name = clip.name.clone();
        self.project.tracks[dest_track].clips.push(clip);
        let clip_count = self.project.tracks[dest_track].clips.len();
        self.selected_track = dest_track;
        self.selected_clip = Some((dest_track, pasted_id));
        self.sync_assets_to_engine();
        self.sync_project_to_engine();
        let bar = (placed_beat / 4.0).floor() as u32 + 1;
        self.status_msg =
            format!("Pasted '{pasted_name}' at Bar {bar} ({clip_count} clips on track)");
    }

    fn paste_selection(&mut self, playhead_beat: f64) {
        if self.active_tab == StudioTab::PianoRoll
            && self.piano_roll.hovered
            && !self.copied_notes.is_empty()
        {
            if let Some((ti, ci)) = self.active_midi_clip_mut() {
                self.history.push_state(&self.project);
                let notes_to_paste = self.copied_notes.clone();
                let count = notes_to_paste.len();
                let mut new_notes = Vec::with_capacity(count);
                for mut n in notes_to_paste {
                    n.id = self.project.alloc_id();
                    new_notes.push(n);
                }
                let clip = &mut self.project.tracks[ti].clips[ci];
                if let ClipContent::Midi(mc) = &mut clip.content {
                    let offset = mc
                        .notes
                        .iter()
                        .map(|n| n.start_beat + n.duration_beats)
                        .fold(0.0_f64, f64::max);
                    let min_s = new_notes
                        .iter()
                        .map(|n| n.start_beat)
                        .fold(f64::MAX, f64::min);
                    let base_shift = if min_s.is_finite() {
                        self.grid_snap.snap_beat(offset) - min_s
                    } else {
                        0.0
                    };
                    for n in &mut new_notes {
                        n.start_beat = (n.start_beat + base_shift).max(0.0);
                        clip.length_beats = clip.length_beats.max(n.start_beat + n.duration_beats);
                    }
                    mc.notes.extend(new_notes);
                }
                self.sync_project_to_engine();
                self.status_msg = format!("Pasted {count} MIDI notes");
                return;
            }
        }
        if self.copied_clip.is_some() {
            self.paste_clip_at(None, None, false, playhead_beat);
        }
    }

    fn duplicate_selection(&mut self) {
        let Some((ti, cid)) = self.selected_clip else {
            return;
        };
        let Some(orig) = self
            .project
            .tracks
            .get(ti)
            .and_then(|t| t.clips.iter().find(|c| c.id == cid))
            .cloned()
        else {
            return;
        };
        self.history.push_state(&self.project);
        let mut copy = orig;
        copy.id = self.project.alloc_id();
        copy.start_beat += copy.length_beats;
        let new_id = copy.id;
        let name = copy.name.clone();
        self.project.tracks[ti].clips.push(copy);
        self.selected_clip = Some((ti, new_id));
        self.sync_project_to_engine();
        self.status_msg = format!("Duplicated clip '{name}'");
    }

    fn quick_save(&mut self) {
        if let Some(path) = self.last_project_path.clone() {
            match self.project.save_json(&path) {
                Ok(()) => self.status_msg = format!("Saved {}", path.display()),
                Err(e) => self.status_msg = e,
            }
        } else {
            self.file_modal
                .open_for(FileDialogMode::SaveProject, &self.project.name);
        }
    }

    fn play_from_start(&mut self) {
        if self.show_playground {
            self.engine.send(EngineCommand::PlaygroundSetSequence {
                kind: self.playground.sequence,
                playing: false,
            });
            self.playground.seq_playing = true;
            self.engine.send(EngineCommand::PlaygroundSetSequence {
                kind: self.playground.sequence,
                playing: true,
            });
            self.status_msg = "Restarted Playground riff".to_string();
        } else {
            self.engine.send(EngineCommand::SeekBeat(0.0));
            self.engine.send(EngineCommand::Play);
            self.timeline.scroll_x_beats = 0.0;
            self.status_msg = "Playing from beginning (Bar 1)".to_string();
        }
    }

    fn freeze_track_now(&mut self, track_idx: usize) {
        let new_id = self.project.alloc_id();
        let assets_vec: Vec<Arc<AudioAsset>> = self.assets.values().cloned().collect();
        match freeze_track(&self.project, &assets_vec, track_idx, new_id) {
            Ok(asset) => {
                let kb = asset.memory_bytes() / 1024;
                self.history.push_state(&self.project);
                self.assets.insert(new_id, Arc::new(asset));
                if let Some(t) = self.project.tracks.get_mut(track_idx) {
                    t.frozen_asset_id = Some(new_id);
                }
                self.sync_assets_to_engine();
                self.sync_project_to_engine();
                self.status_msg = format!("Froze track {} to {kb} KB i16 cache", track_idx + 1);
            }
            Err(e) => {
                self.status_msg = format!("Freeze error: {e}");
            }
        }
    }

    fn unfreeze_track_now(&mut self, track_idx: usize) {
        if let Some(t) = self.project.tracks.get_mut(track_idx) {
            if let Some(fid) = t.frozen_asset_id.take() {
                self.assets.remove(&fid);
                self.sync_assets_to_engine();
                self.sync_project_to_engine();
                self.status_msg = format!("Unfroze track {}", track_idx + 1);
            }
        }
    }

    fn commit_recorded_note(
        &mut self,
        t_idx: usize,
        pitch: u8,
        start_beat: f64,
        end_beat: f64,
        velocity: f32,
    ) {
        if t_idx >= self.project.tracks.len() {
            return;
        }
        if !matches!(self.project.tracks[t_idx].kind, TrackKind::Instrument(_)) {
            return;
        }
        if !self.rec_undo_pushed {
            self.history.push_state(&self.project);
            self.rec_undo_pushed = true;
        }
        let target_cid = self
            .selected_clip
            .filter(|(ti, _)| *ti == t_idx)
            .map(|(_, cid)| cid)
            .or_else(|| {
                self.project.tracks[t_idx]
                    .clips
                    .iter()
                    .find(|c| matches!(c.content, ClipContent::Midi(_)))
                    .map(|c| c.id)
            });

        let c_idx = if let Some(cid) = target_cid {
            self.project.tracks[t_idx]
                .clips
                .iter()
                .position(|c| c.id == cid && matches!(c.content, ClipContent::Midi(_)))
        } else {
            None
        };

        let c_idx = match c_idx {
            Some(idx) => idx,
            None => {
                let cid = self.project.alloc_id();
                let len_b = self.project.arrangement_end_beats().max(16.0);
                self.project.tracks[t_idx].clips.push(Clip {
                    id: cid,
                    name: "Recorded MIDI".to_string(),
                    start_beat: 0.0,
                    length_beats: len_b,
                    offset_beats: 0.0,
                    loop_clip: true,
                    color: None,
                    content: ClipContent::Midi(MidiClip::default()),
                });
                self.selected_clip = Some((t_idx, cid));
                self.project.tracks[t_idx].clips.len() - 1
            }
        };

        let clip_start = self.project.tracks[t_idx].clips[c_idx].start_beat;
        let local_start = (start_beat - clip_start).max(0.0);
        let dur = (end_beat - start_beat).max(0.125);
        let nid = self.project.alloc_id();
        if let ClipContent::Midi(mc) = &mut self.project.tracks[t_idx].clips[c_idx].content {
            mc.notes.push(MidiNote {
                id: nid,
                pitch,
                start_beat: local_start,
                duration_beats: dur,
                velocity,
            });
        }
        self.sync_project_to_engine();
    }

    fn flush_active_recorded_notes(&mut self, end_beat: f64) {
        let active: Vec<(usize, u8, f64, f32)> = self
            .rec_active_notes
            .drain()
            .map(|(p, (ti, sb, vel))| (ti, p, sb, vel))
            .collect();
        for (ti, pitch, sb, vel) in active {
            self.commit_recorded_note(ti, pitch, sb, end_beat, vel);
        }
        self.rec_undo_pushed = false;
    }

    fn handle_file_dialog_result(&mut self, res: FileDialogResult) {
        let assets_vec: Vec<Arc<AudioAsset>> = self.assets.values().cloned().collect();
        match res.mode {
            FileDialogMode::OpenProject => match Project::load_json(&res.path) {
                Ok(p) => {
                    self.release_keyboard_notes();
                    self.recording = false;
                    self.rec_active_notes.clear();
                    self.rec_undo_pushed = false;
                    self.drum_seq.pad_sample_names.clear();
                    self.history.clear();
                    self.assets.clear();
                    self.project = p;
                    self.selected_track = 0;
                    self.selected_clip = None;
                    self.last_project_path = Some(res.path.clone());
                    self.engine.send(EngineCommand::Stop);
                    self.engine.send(EngineCommand::LoadProject {
                        project: Box::new(self.project.clone()),
                        assets: Vec::new(),
                    });
                    self.status_msg = format!("Opened {}", res.path.display());
                }
                Err(e) => self.status_msg = e,
            },
            FileDialogMode::SaveProject => match self.project.save_json(&res.path) {
                Ok(()) => {
                    self.last_project_path = Some(res.path.clone());
                    self.status_msg = format!("Saved {}", res.path.display());
                }
                Err(e) => self.status_msg = e,
            },
            FileDialogMode::ImportWav => {
                let id = self.project.alloc_id();
                if let Some((drum_t_idx, pad)) = self.pending_drum_sample.take() {
                    match read_wav_as_asset(&res.path, id, self.project.sample_rate) {
                        Ok(asset) => {
                            let name = asset.name.clone();
                            let mono: Vec<f32> = asset
                                .left
                                .iter()
                                .zip(asset.right.iter())
                                .map(|(&l, &r)| ((l as f32 + r as f32) * 0.5) / 32768.0)
                                .collect();
                            self.engine.send(EngineCommand::SetDrumPadSample {
                                track_idx: drum_t_idx,
                                pad,
                                samples: Some(Arc::new(mono)),
                            });
                            self.drum_seq
                                .pad_sample_names
                                .insert((drum_t_idx, pad), name.clone());
                            self.status_msg = format!("Loaded '{}' onto {} pad", name, pad.name());
                        }
                        Err(e) => self.status_msg = e,
                    }
                    self.pending_wav_track = None;
                    return;
                }
                match read_wav_as_asset(&res.path, id, self.project.sample_rate) {
                    Ok(asset) => {
                        let dur_beats = (asset.duration_secs() * self.project.bpm as f64) / 60.0;
                        let name = asset.name.clone();
                        self.history.push_state(&self.project);
                        self.assets.insert(id, Arc::new(asset));

                        let t_idx = self.pending_wav_track.unwrap_or_else(|| {
                            let tid = self.project.alloc_id();
                            self.project.tracks.push(Track::new_audio(
                                tid,
                                name.clone(),
                                [52, 211, 153],
                            ));
                            self.project.tracks.len() - 1
                        });
                        let cid = self.project.alloc_id();
                        if let Some(t) = self.project.tracks.get_mut(t_idx) {
                            t.clips.push(Clip {
                                id: cid,
                                name: name.clone(),
                                start_beat: 0.0,
                                length_beats: dur_beats.max(1.0),
                                offset_beats: 0.0,
                                loop_clip: false,
                                color: None,
                                content: ClipContent::Audio(AudioClipRef {
                                    asset_id: id,
                                    gain_db: 0.0,
                                    fade_in_beats: 0.02,
                                    fade_out_beats: 0.05,
                                }),
                            });
                        }
                        self.selected_track = t_idx;
                        self.sync_assets_to_engine();
                        self.sync_project_to_engine();
                        self.status_msg = format!("Imported WAV '{}'", name);
                    }
                    Err(e) => self.status_msg = e,
                }
                self.pending_wav_track = None;
            }
            FileDialogMode::ImportMidi => match import_midi_file(&res.path) {
                Ok(tracks) => {
                    self.history.push_state(&self.project);
                    for (tname, notes) in tracks {
                        let max_b = notes
                            .iter()
                            .map(|n| n.start_beat + n.duration_beats)
                            .fold(16.0_f64, f64::max);
                        let tid = self.project.alloc_id();
                        let cid = self.project.alloc_id();
                        let mut tr = Track::new_instrument(
                            tid,
                            tname.clone(),
                            [56, 189, 248],
                            InstrumentParams::default(),
                        );
                        tr.clips.push(Clip {
                            id: cid,
                            name: tname,
                            start_beat: 0.0,
                            length_beats: ((max_b / 4.0).ceil() * 4.0).max(4.0),
                            offset_beats: 0.0,
                            loop_clip: true,
                            color: None,
                            content: ClipContent::Midi(MidiClip { notes }),
                        });
                        self.project.tracks.push(tr);
                    }
                    self.sync_project_to_engine();
                    self.status_msg = format!("Imported MIDI from {}", res.path.display());
                }
                Err(e) => self.status_msg = e,
            },
            FileDialogMode::ExportWav => {
                if let Some((_name, left_i16, right_i16, sr)) =
                    self.pending_playground_wav_take.take()
                {
                    let left_f: Vec<f32> = left_i16.iter().map(|&s| s as f32 / 32768.0).collect();
                    let right_f: Vec<f32> = right_i16.iter().map(|&s| s as f32 / 32768.0).collect();
                    match write_wav_stereo(
                        &res.path,
                        sr.max(8_000),
                        &left_f,
                        &right_f,
                        res.wav_depth,
                    ) {
                        Ok(()) => {
                            self.status_msg =
                                format!("Saved Playground take to {}", res.path.display());
                        }
                        Err(e) => self.status_msg = e,
                    }
                    return;
                }
                let opts = OfflineRenderOptions {
                    start_beat: 0.0,
                    end_beat: self.project.arrangement_end_beats(),
                    tail_secs: 1.5,
                    bit_depth: res.wav_depth,
                    normalize_db: res.normalize_db,
                };
                match render_project_to_wav(&self.project, &assets_vec, &res.path, &opts) {
                    Ok(rep) => {
                        self.status_msg = format!(
                            "Exported {} ({:.1}s, peak {:.2} dB, {:.1}x RT)",
                            res.path.display(),
                            rep.duration_secs,
                            rep.peak_db,
                            rep.realtime_speedup
                        );
                    }
                    Err(e) => self.status_msg = e,
                }
            }
            FileDialogMode::ExportMidi => match export_midi_file(&self.project, &res.path) {
                Ok(()) => self.status_msg = format!("Exported MIDI {}", res.path.display()),
                Err(e) => self.status_msg = e,
            },
        }
    }
}

impl eframe::App for MidnightApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_mem_check.elapsed() >= Duration::from_secs(1) {
            self.cached_mem = read_process_mem_stats();
            self.last_mem_check = Instant::now();
        }

        // Drain lock-free Playground 60-second recording buffer when active
        if self.playground.recording {
            let max_frames = (self.sample_rate.max(8_000) as usize) * 60;
            self.engine.drain_playground_recording(
                &mut self.playground.rec_left,
                &mut self.playground.rec_right,
                max_frames,
            );
            if self.playground.rec_left.len() >= max_frames {
                self.playground.recording = false;
                self.engine
                    .send(EngineCommand::PlaygroundSetRecording(false));
                if let Some(t_idx) = self.playground.finalize_recording() {
                    let tname = self.playground.takes[t_idx].name.clone();
                    self.status_msg = format!("Reached 60s limit — saved '{tname}'");
                }
            }
        }

        let telemetry = self.engine.poll_telemetry().clone();
        if (!self.recording || !telemetry.playing) && !self.rec_active_notes.is_empty() {
            self.flush_active_recorded_notes(telemetry.playhead_beat);
        }

        // Poll hardware ALSA MIDI input events (route to Playground when open, else selected track)
        for _ in 0..64 {
            let Some(ev) = self.midi_in.poll_event() else {
                break;
            };
            if self.show_playground {
                if ev.is_note_on {
                    self.playground.last_note_label = midnight_model::midi_note_name(ev.note);
                    self.engine.send(EngineCommand::PlaygroundNoteOn {
                        note: ev.note,
                        velocity: ev.velocity,
                    });
                } else {
                    self.engine
                        .send(EngineCommand::PlaygroundNoteOff { note: ev.note });
                }
                continue;
            }
            if ev.is_note_on {
                if self.recording && telemetry.playing {
                    let sb = self.grid_snap.snap_beat(telemetry.playhead_beat);
                    self.rec_active_notes.entry(ev.note).or_insert((
                        self.selected_track,
                        sb,
                        ev.velocity,
                    ));
                }
                self.midi_note_tracks.insert(ev.note, self.selected_track);
                self.engine.send(EngineCommand::AuditionNoteOn {
                    track_idx: self.selected_track,
                    note: ev.note,
                    velocity: ev.velocity,
                });
            } else {
                if self.recording && telemetry.playing {
                    if let Some((ti, sb, vel)) = self.rec_active_notes.remove(&ev.note) {
                        let eb = self.grid_snap.snap_beat(telemetry.playhead_beat);
                        self.commit_recorded_note(ti, ev.note, sb, eb, vel);
                    }
                }
                let off_track = self
                    .midi_note_tracks
                    .remove(&ev.note)
                    .unwrap_or(self.selected_track);
                self.engine.send(EngineCommand::AuditionNoteOff {
                    track_idx: off_track,
                    note: ev.note,
                });
            }
        }

        if self.active_tab != StudioTab::PianoRoll || self.show_playground {
            self.piano_roll.hovered = false;
        }
        if self.show_playground {
            self.timeline.hovered = false;
        }

        let mouse_back_pressed = !self.file_modal.open
            && ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Extra1));
        if mouse_back_pressed {
            self.play_from_start();
        }

        // Global shortcuts when not typing in a text box
        if !ctx.wants_keyboard_input() {
            // Check Ctrl+Alt UI scale before plain Ctrl timeline/piano-roll zoom
            if let Some(ui_zoom) = ctx.input_mut(|i| consume_zoom_key(i, true)) {
                match ui_zoom {
                    ZoomKeyAction::In => egui::gui_zoom::zoom_in(ctx),
                    ZoomKeyAction::Out => egui::gui_zoom::zoom_out(ctx),
                    ZoomKeyAction::Reset => ctx.set_zoom_factor(1.0),
                }
            }

            if let Some(zoom_action) = ctx.input_mut(|i| consume_zoom_key(i, false)) {
                if !self.show_playground {
                    let target = if self.active_tab == StudioTab::PianoRoll {
                        if self.piano_roll.hovered {
                            ZoomTarget::PianoRoll
                        } else if self.timeline.hovered {
                            ZoomTarget::Timeline
                        } else {
                            self.last_zoom_target
                        }
                    } else {
                        ZoomTarget::Timeline
                    };
                    match (target, zoom_action) {
                        (ZoomTarget::PianoRoll, ZoomKeyAction::In) => {
                            self.piano_roll.zoom_by(1.25);
                            let pct = (self.piano_roll.pixels_per_beat / 48.0 * 100.0).round();
                            self.status_msg = format!("Piano Roll zoom: {pct:.0}%");
                        }
                        (ZoomTarget::PianoRoll, ZoomKeyAction::Out) => {
                            self.piano_roll.zoom_by(1.0 / 1.25);
                            let pct = (self.piano_roll.pixels_per_beat / 48.0 * 100.0).round();
                            self.status_msg = format!("Piano Roll zoom: {pct:.0}%");
                        }
                        (ZoomTarget::PianoRoll, ZoomKeyAction::Reset) => {
                            self.piano_roll.reset_zoom();
                            self.status_msg = "Piano Roll zoom reset (100%)".to_string();
                        }
                        (ZoomTarget::Timeline, ZoomKeyAction::In) => {
                            self.timeline.zoom_by(1.25);
                            let pct = (self.timeline.pixels_per_beat / 28.0 * 100.0).round();
                            self.status_msg = format!("Timeline zoom: {pct:.0}%");
                        }
                        (ZoomTarget::Timeline, ZoomKeyAction::Out) => {
                            self.timeline.zoom_by(1.0 / 1.25);
                            let pct = (self.timeline.pixels_per_beat / 28.0 * 100.0).round();
                            self.status_msg = format!("Timeline zoom: {pct:.0}%");
                        }
                        (ZoomTarget::Timeline, ZoomKeyAction::Reset) => {
                            self.timeline.reset_zoom();
                            self.status_msg = "Timeline zoom reset (100%)".to_string();
                        }
                    }
                }
            }

            let shift_space = ctx.input(|i| i.modifiers.shift && i.key_pressed(Key::Space));
            let home_pressed = ctx.input(|i| i.key_pressed(Key::Home));
            let space_pressed = !shift_space && ctx.input(|i| i.key_pressed(Key::Space));
            let loop_pressed = ctx.input(|i| i.key_pressed(Key::L));
            let k_pressed = ctx.input(|i| i.key_pressed(Key::K));
            let undo_pressed =
                ctx.input(|i| i.modifiers.command && !i.modifiers.shift && i.key_pressed(Key::Z));
            let redo_pressed = ctx.input(|i| {
                i.modifiers.command
                    && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z)))
            });
            let copy_pressed = ctx.input(|i| i.modifiers.command && i.key_pressed(Key::C));
            let paste_pressed = ctx.input(|i| i.modifiers.command && i.key_pressed(Key::V));
            let dup_pressed = ctx.input(|i| i.modifiers.command && i.key_pressed(Key::D));
            let save_pressed = ctx.input(|i| i.modifiers.command && i.key_pressed(Key::S));

            if save_pressed {
                self.quick_save();
            }
            if shift_space || home_pressed {
                self.play_from_start();
            }
            if self.show_playground {
                if copy_pressed {
                    if let Some((name, l, r, sr)) = self.playground.active_take_data() {
                        self.copy_playground_recording_to_clipboard(name, l, r, sr);
                    } else {
                        self.status_msg =
                            "Record a take in the Playground first to copy it".to_string();
                    }
                }
            } else {
                if copy_pressed {
                    self.copy_selection();
                }
                if paste_pressed {
                    self.paste_selection(telemetry.playhead_beat);
                }
                if dup_pressed {
                    self.duplicate_selection();
                }
            }

            if space_pressed {
                if self.show_playground {
                    self.playground.seq_playing = !self.playground.seq_playing;
                    self.engine.send(EngineCommand::PlaygroundSetSequence {
                        kind: self.playground.sequence,
                        playing: self.playground.seq_playing,
                    });
                } else {
                    self.engine.send(if telemetry.playing {
                        EngineCommand::Pause
                    } else {
                        EngineCommand::Play
                    });
                }
            }
            if loop_pressed && !self.show_playground {
                self.project.loop_enabled = !self.project.loop_enabled;
                self.engine.send(EngineCommand::SetLoop {
                    enabled: self.project.loop_enabled,
                    start_beat: self.project.loop_start_beat,
                    end_beat: self.project.loop_end_beat,
                });
            }
            if k_pressed && !self.show_playground {
                self.show_keyboard = !self.show_keyboard;
                if !self.show_keyboard {
                    self.release_keyboard_notes();
                }
            }
            if undo_pressed {
                self.do_undo();
            }
            if redo_pressed {
                self.do_redo();
            }
        }

        // --- TOP MENU & TRANSPORT BAR ---
        egui::TopBottomPanel::top("midnight_top_bar")
            .frame(egui::Frame::NONE.fill(BG_PANEL).inner_margin(6))
            .show(ctx, |ui| {
                // Row 1: Brand, Menus, 8GB RAM Performance HUD
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("✦ MidnightDAW")
                            .size(15.0)
                            .strong()
                            .color(ACCENT_CYAN),
                    );
                    ui.separator();

                    ui.menu_button("File", |ui| {
                        if ui.button("New Blank Project").clicked() {
                            self.load_demo(DemoKind::BlankProject);
                            ui.close_menu();
                        }
                        if ui.button("Open Project (.midnight)...").clicked() {
                            self.file_modal
                                .open_for(FileDialogMode::OpenProject, &self.project.name);
                            ui.close_menu();
                        }
                        if ui.button("Save Project (.midnight)...").clicked() {
                            self.file_modal
                                .open_for(FileDialogMode::SaveProject, &self.project.name);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Import WAV Audio...").clicked() {
                            self.pending_wav_track = None;
                            self.file_modal.open_for(FileDialogMode::ImportWav, "audio");
                            ui.close_menu();
                        }
                        if ui.button("Import MIDI (.mid)...").clicked() {
                            self.file_modal.open_for(FileDialogMode::ImportMidi, "midi");
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Export WAV Mixdown...").clicked() {
                            self.file_modal
                                .open_for(FileDialogMode::ExportWav, &self.project.name);
                            ui.close_menu();
                        }
                        if ui.button("Export Standard MIDI (.mid)...").clicked() {
                            self.file_modal
                                .open_for(FileDialogMode::ExportMidi, &self.project.name);
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Demos", |ui| {
                        for d in DemoKind::ALL {
                            if ui.button(d.name()).clicked() {
                                self.load_demo(d);
                                ui.close_menu();
                            }
                        }
                    });

                    ui.menu_button("Edit", |ui| {
                        if ui
                            .add_enabled(
                                self.history.can_undo(),
                                egui::Button::new(format!("Undo ({PRIMARY_MOD}+Z)")),
                            )
                            .clicked()
                        {
                            self.do_undo();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.history.can_redo(),
                                egui::Button::new(format!("Redo ({PRIMARY_MOD}+Y)")),
                            )
                            .clicked()
                        {
                            self.do_redo();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .button(format!("Copy Selection ({PRIMARY_MOD}+C)"))
                            .clicked()
                        {
                            self.copy_selection();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.copied_clip.is_some() || !self.copied_notes.is_empty(),
                                egui::Button::new(format!("Paste ({PRIMARY_MOD}+V)")),
                            )
                            .clicked()
                        {
                            self.paste_selection(telemetry.playhead_beat);
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.copied_clip.is_some(),
                                egui::Button::new("Paste to New Track"),
                            )
                            .clicked()
                        {
                            self.paste_clip_at(None, None, true, telemetry.playhead_beat);
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.selected_clip.is_some(),
                                egui::Button::new(format!("Duplicate Clip ({PRIMARY_MOD}+D)")),
                            )
                            .clicked()
                        {
                            self.duplicate_selection();
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.label("UI Scale:");
                        egui::gui_zoom::zoom_menu_buttons(ui);
                    });

                    ui.menu_button("Audio", |ui| {
                        ui.label("Audio Backend:");
                        for &bk in AudioBackendKind::ALL {
                            if ui
                                .selectable_label(self.backend_kind == bk, bk.name())
                                .clicked()
                            {
                                self.backend_kind = bk;
                                self.restart_audio_engine();
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        ui.label("Buffer Size:");
                        ui.horizontal(|ui| {
                            for sz in [128_usize, 256, 512, 1024] {
                                if ui
                                    .selectable_label(self.buffer_size == sz, format!("{sz}"))
                                    .clicked()
                                {
                                    self.buffer_size = sz;
                                    self.restart_audio_engine();
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                        ui.label("Sample Rate:");
                        ui.horizontal(|ui| {
                            for sr in [44_100_u32, 48_000] {
                                if ui
                                    .selectable_label(self.sample_rate == sr, format!("{sr} Hz"))
                                    .clicked()
                                {
                                    self.sample_rate = sr;
                                    self.project.sample_rate = sr;
                                    self.restart_audio_engine();
                                    ui.close_menu();
                                }
                            }
                        });
                    });

                    if ui.button("Help").clicked() {
                        self.show_help = !self.show_help;
                    }

                    ui.separator();

                    // Segmented Workspace Switcher (Main Project | Tabbed Playground)
                    if pill_toggle(ui, "🎛 Project", !self.show_playground, ACCENT_CYAN)
                        .on_hover_text("Arrangement Timeline, Piano Roll, Mixer & Mastering")
                        .clicked()
                        && self.show_playground
                    {
                        self.close_playground();
                    }
                    if pill_toggle(ui, "🎹 Playground", self.show_playground, ACCENT_EMERALD)
                        .on_hover_text(
                            "Open Tabbed Multi-Instrument Playground (7 instrument tabs, live scope, record & copy to project)",
                        )
                        .clicked()
                        && !self.show_playground
                    {
                        self.release_keyboard_notes();
                        self.show_playground = true;
                        self.playground.synced_on_open = false;
                    }

                    ui.separator();
                    ui.add(
                        egui::TextEdit::singleline(&mut self.project.name)
                            .desired_width(155.0)
                            .frame(false),
                    );

                    // Right-aligned 8GB RAM Performance HUD
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pill_toggle(ui, "Eco", self.eco_mode, ACCENT_EMERALD)
                            .on_hover_text("Reduces UI refresh, FFT rate, and Undo cap for ultra-low RAM/CPU")
                            .clicked()
                        {
                            self.eco_mode = !self.eco_mode;
                            self.history.set_max_entries(if self.eco_mode { 24 } else { 64 });
                            self.engine.send(EngineCommand::SetEcoMode(self.eco_mode));
                        }
                        let lat_ms = (telemetry.buffer_size as f32
                            / telemetry.sample_rate.max(1) as f32)
                            * 1000.0;
                        let hud = format!(
                            "CPU {:4.1}% | RAM {:4.1} MB | Zzz {}/{} | {:.1}ms | XRUN {} | {}",
                            telemetry.cpu_load_pct,
                            self.cached_mem.pss_mb,
                            telemetry.sleeping_tracks,
                            self.project.tracks.len(),
                            lat_ms,
                            telemetry.xrun_count,
                            telemetry.backend_name
                        );
                        ui.label(
                            egui::RichText::new(hud)
                                .size(10.5)
                                .monospace()
                                .color(TEXT_MUTED),
                        )
                        .on_hover_text(format!(
                            "Memory Breakdown (smaps_rollup):\n• Proportional (PSS): {:.2} MB\n• Private Dirty (Heap): {:.2} MB\n• Total Resident (RSS incl. shared GL libs): {:.2} MB\n• Silence Auto-Sleep: {}/{} tracks asleep\n• Hardware MIDI: {}",
                            self.cached_mem.pss_mb,
                            self.cached_mem.private_dirty_mb,
                            self.cached_mem.rss_mb,
                            telemetry.sleeping_tracks,
                            self.project.tracks.len(),
                            self.midi_in.status_label
                        ));
                    });
                });

                ui.add_space(3.0);

                // Row 2: Transport, Clock, BPM + Tap Tempo, Key/Scale, Master Meter
                ui.horizontal(|ui| {
                    let play_txt = if telemetry.playing {
                        "⏸ Pause"
                    } else {
                        "▶ Play"
                    };
                    let play_col = if telemetry.playing {
                        ACCENT_AMBER
                    } else {
                        ACCENT_EMERALD
                    };
                    if ui
                        .button("⏮")
                        .on_hover_text(
                            "Play from Beginning (Mouse Side Back / Home / Shift+Space)",
                        )
                        .clicked()
                    {
                        self.play_from_start();
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(play_txt).color(BG_DARKEST).strong(),
                            )
                            .fill(play_col),
                        )
                        .clicked()
                    {
                        self.engine.send(if telemetry.playing {
                            EngineCommand::Pause
                        } else {
                            EngineCommand::Play
                        });
                    }
                    if ui.button("⏹ Stop").clicked() {
                        self.engine.send(EngineCommand::Stop);
                    }
                    if pill_toggle(ui, "● Rec", self.recording, ACCENT_ROSE)
                        .on_hover_text("Arm MIDI Overdub Recording from QWERTY / on-screen piano while playing")
                        .clicked()
                    {
                        self.recording = !self.recording;
                        if self.recording && !telemetry.playing {
                            self.engine.send(EngineCommand::Play);
                        }
                    }
                    if pill_toggle(ui, "Loop", self.project.loop_enabled, ACCENT_CYAN).clicked() {
                        self.project.loop_enabled = !self.project.loop_enabled;
                        self.engine.send(EngineCommand::SetLoop {
                            enabled: self.project.loop_enabled,
                            start_beat: self.project.loop_start_beat,
                            end_beat: self.project.loop_end_beat,
                        });
                    }
                    if pill_toggle(ui, "Metro", self.project.metronome_enabled, ACCENT_AMBER)
                        .clicked()
                    {
                        self.project.metronome_enabled = !self.project.metronome_enabled;
                        self.engine.send(EngineCommand::SetMetronome {
                            enabled: self.project.metronome_enabled,
                            volume: self.project.metronome_volume,
                        });
                    }

                    ui.separator();
                    let bbt =
                        BarBeatTick::from_beats(telemetry.playhead_beat, self.project.time_sig);
                    egui::Frame::NONE
                        .fill(BG_DARKEST)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(bbt.format_display())
                                    .size(13.5)
                                    .monospace()
                                    .strong()
                                    .color(ACCENT_CYAN),
                            );
                        });

                    ui.label("BPM:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.project.bpm)
                                .range(40.0..=240.0)
                                .speed(0.25)
                                .fixed_decimals(1),
                        )
                        .changed()
                    {
                        self.engine.send(EngineCommand::SetBpm(self.project.bpm));
                    }
                    if ui.small_button("Tap").clicked() {
                        let now = Instant::now();
                        if let Some(&last) = self.tap_times.last() {
                            if now.duration_since(last) > Duration::from_secs(2) {
                                self.tap_times.clear();
                            }
                        }
                        self.tap_times.push(now);
                        if self.tap_times.len() > 5 {
                            self.tap_times.remove(0);
                        }
                        if self.tap_times.len() >= 2 {
                            let span = self
                                .tap_times
                                .last()
                                .unwrap()
                                .duration_since(self.tap_times[0])
                                .as_secs_f32();
                            let avg = span / (self.tap_times.len() - 1) as f32;
                            if avg > 0.2 {
                                self.project.bpm = (60.0 / avg).clamp(40.0, 240.0);
                                self.engine.send(EngineCommand::SetBpm(self.project.bpm));
                            }
                        }
                    }

                    ui.separator();
                    egui::ComboBox::from_id_salt("top_root")
                        .width(48.0)
                        .selected_text(self.project.root_note.name())
                        .show_ui(ui, |ui| {
                            for n in NoteName::ALL {
                                ui.selectable_value(&mut self.project.root_note, n, n.name());
                            }
                        });
                    egui::ComboBox::from_id_salt("top_scale")
                        .width(110.0)
                        .selected_text(self.project.scale.name())
                        .show_ui(ui, |ui| {
                            for s in ScaleKind::ALL {
                                ui.selectable_value(&mut self.project.scale, s, s.name());
                            }
                        });

                    if pill_toggle(ui, "Keys [K]", self.show_keyboard, ACCENT_VIOLET).clicked() {
                        self.show_keyboard = !self.show_keyboard;
                        if !self.show_keyboard {
                            self.release_keyboard_notes();
                        }
                    }

                    // Right-aligned Master Meter + LUFS
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        stereo_meter_bar(
                            ui,
                            telemetry.master_meter.peak_l_db,
                            telemetry.master_meter.peak_r_db,
                            telemetry.master_meter.clipped,
                            18.0,
                            22.0,
                        );
                        let lufs_text = if telemetry.master_meter.momentary_lufs <= -70.0 {
                            "-∞ LUFS".to_string()
                        } else {
                            format!("{:.1} LUFS", telemetry.master_meter.momentary_lufs)
                        };
                        ui.label(
                            egui::RichText::new(lufs_text)
                                .size(11.0)
                                .monospace()
                                .color(
                                    if telemetry.master_meter.clipped {
                                        ACCENT_ROSE
                                    } else {
                                        TEXT_PRIMARY
                                    },
                                ),
                        );
                    });
                });
            });

        // --- SLEEK BOTTOM STATUS & CLIPBOARD BAR ---
        egui::TopBottomPanel::bottom("midnight_status_bar")
            .frame(
                egui::Frame::NONE
                    .fill(BG_SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER))
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (dot_r, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(7.0), egui::Sense::hover());
                    let dot_col = if self.recording || self.playground.recording {
                        ACCENT_ROSE
                    } else if telemetry.playing {
                        ACCENT_EMERALD
                    } else {
                        ACCENT_CYAN
                    };
                    ui.painter().circle_filled(dot_r.center(), 3.0, dot_col);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&self.status_msg)
                                .size(10.5)
                                .color(TEXT_MUTED),
                        )
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{PRIMARY_MOD}+C Copy · {PRIMARY_MOD}+V Paste · {PRIMARY_MOD}+D Dup · Space Play"
                            ))
                            .size(9.5)
                            .monospace()
                            .color(TEXT_MUTED),
                        );
                        if let Some(clip) = &self.copied_clip {
                            let cname = clip.name.clone();
                            if !self.show_playground
                                && ui
                                    .small_button(format!("📌 Paste '{cname}'"))
                                    .on_hover_text("Paste copied recording/clip onto Timeline")
                                    .clicked()
                            {
                                self.paste_clip_at(None, None, false, telemetry.playhead_beat);
                            }
                            badge_pill(ui, &format!("Clipboard: {cname}"), ACCENT_EMERALD);
                        }
                    });
                });
            });

        if self.show_playground {
            let clipboard_name = self.copied_clip.as_ref().map(|c| c.name.clone());
            let has_sel_track = self.selected_track < self.project.tracks.len();
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG_DARKEST).inner_margin(8))
                .show(ctx, |ui| {
                    let act = show_playground(
                        ui,
                        ctx,
                        &mut self.playground,
                        &telemetry,
                        self.sample_rate,
                        clipboard_name.as_deref(),
                        has_sel_track,
                    );
                    for c in act.commands {
                        self.engine.send(c);
                    }
                    if let Some((name, left_i16, right_i16, sr)) = act.copy_recording_to_clipboard {
                        self.copy_playground_recording_to_clipboard(name, left_i16, right_i16, sr);
                    }
                    if let Some((name, left_i16, right_i16, sr)) = act.send_recording_to_project {
                        self.send_playground_recording_to_project(name, left_i16, right_i16, sr);
                    }
                    if let Some((label, params, seq_opt)) = act.send_patch_to_new_track {
                        self.history.push_state(&self.project);
                        let tid = self.project.alloc_id();
                        let rgb = params.kind().accent_rgb();
                        let mut tr =
                            Track::new_instrument(tid, format!("{label} Track"), rgb, params);
                        if let Some(seq_kind) = seq_opt {
                            let id_start = self.project.alloc_id();
                            let (len_b, notes) = seq_kind.to_midi_notes(id_start);
                            for _ in 0..notes.len() {
                                let _ = self.project.alloc_id();
                            }
                            let cid = self.project.alloc_id();
                            tr.clips.push(Clip {
                                id: cid,
                                name: seq_kind.name().to_string(),
                                start_beat: 0.0,
                                length_beats: len_b.max(4.0),
                                offset_beats: 0.0,
                                loop_clip: true,
                                color: None,
                                content: ClipContent::Midi(MidiClip { notes }),
                            });
                        }
                        self.project.tracks.push(tr);
                        self.selected_track = self.project.tracks.len() - 1;
                        self.sync_project_to_engine();
                        self.status_msg = format!("Created {label} track in Main Project");
                    }
                    if let Some(params) = act.apply_patch_to_selected_track {
                        let t_idx = self.selected_track;
                        if t_idx < self.project.tracks.len() {
                            self.history.push_state(&self.project);
                            let tr_name = self.project.tracks[t_idx].name.clone();
                            let kind_name = params.kind_name();
                            self.project.tracks[t_idx].kind =
                                TrackKind::Instrument(Box::new(params));
                            self.project.tracks[t_idx].frozen_asset_id = None;
                            self.sync_project_to_engine();
                            self.status_msg = format!("Applied {kind_name} patch to '{tr_name}'");
                        }
                    }
                    if let Some((name, l, r, sr)) = act.export_recording_wav {
                        let default_name = name.replace(' ', "_");
                        self.pending_playground_wav_take = Some((name, l, r, sr));
                        self.file_modal
                            .open_for(FileDialogMode::ExportWav, &default_name);
                    }
                    if let Some(msg) = act.status_msg {
                        self.status_msg = msg;
                    }
                    if act.close_playground {
                        self.close_playground();
                    }
                });
        } else {
            // --- OPTIONAL COLLAPSIBLE QWERTY PIANO KEYBOARD ---
            if self.show_keyboard {
                egui::TopBottomPanel::bottom("midnight_keyboard_panel")
                    .frame(egui::Frame::NONE.fill(BG_PANEL).inner_margin(6))
                    .show(ctx, |ui| {
                        let cmds =
                            show_keyboard_bar(ui, ctx, &mut self.keyboard, self.selected_track);
                        for c in cmds {
                            if self.recording && telemetry.playing {
                                match &c {
                                    EngineCommand::AuditionNoteOn {
                                        track_idx,
                                        note,
                                        velocity,
                                    } => {
                                        let sb = self.grid_snap.snap_beat(telemetry.playhead_beat);
                                        self.rec_active_notes
                                            .entry(*note)
                                            .or_insert((*track_idx, sb, *velocity));
                                    }
                                    EngineCommand::AuditionNoteOff { note, .. } => {
                                        if let Some((ti, sb, vel)) =
                                            self.rec_active_notes.remove(note)
                                        {
                                            let eb =
                                                self.grid_snap.snap_beat(telemetry.playhead_beat);
                                            self.commit_recorded_note(ti, *note, sb, eb, vel);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            self.engine.send(c);
                        }
                    });
            }

            // --- BOTTOM STUDIO DOCK (Piano Roll / Drum Seq / Instrument / Mixer / Lab) ---
            egui::TopBottomPanel::bottom("midnight_studio_dock")
                .resizable(true)
                .default_height(330.0)
                .min_height(210.0)
                .frame(egui::Frame::NONE.fill(BG_PANEL).inner_margin(8))
                .show(ctx, |ui| {
                    // Preserve the user's resized dock height across tab/track switches:
                    // egui's TopBottomPanel stores `inner_response.rect` back into PanelState,
                    // so without locking min_height to the current panel height, switching to
                    // shorter tab content (or an empty track) shrinks the dock and overwrites
                    // the user's chosen height.
                    let dock_inner_h = ui.available_height();
                    ui.set_min_height(dock_inner_h);

                    let dock_hovered = ui.rect_contains_pointer(ui.max_rect());
                    ui.horizontal(|ui| {
                        for (tab, label) in StudioTab::ALL {
                            let active = self.active_tab == tab;
                            if studio_tab_button(ui, label, active, ACCENT_CYAN).clicked() {
                                self.active_tab = tab;
                                if tab == StudioTab::PianoRoll {
                                    self.last_zoom_target = ZoomTarget::PianoRoll;
                                }
                            }
                        }
                    });
                    ui.separator();

                    let sel_clip_id = self
                        .selected_clip
                        .filter(|(ti, _)| *ti == self.selected_track)
                        .map(|(_, cid)| cid);

                    match self.active_tab {
                        StudioTab::PianoRoll => {
                            let act = show_piano_roll(
                                ui,
                                &mut self.piano_roll,
                                &mut self.project,
                                self.selected_track,
                                sel_clip_id,
                                telemetry.playhead_beat,
                                &mut self.grid_snap,
                            );
                            self.piano_roll.hovered |= dock_hovered;
                            if self.piano_roll.hovered && ui.input(|i| i.pointer.any_pressed()) {
                                self.last_zoom_target = ZoomTarget::PianoRoll;
                            }
                            if let Some(prev) = act.push_undo {
                                self.history.push_state(&prev);
                            }
                            for c in act.commands {
                                self.engine.send(c);
                            }
                            if act.sync_project {
                                self.sync_project_to_engine();
                            }
                        }
                        StudioTab::DrumSeq => {
                            let act = show_drum_seq(
                                ui,
                                &mut self.drum_seq,
                                &mut self.project,
                                self.selected_track,
                                sel_clip_id,
                                telemetry.playhead_beat,
                                telemetry.playing,
                            );
                            if let Some(prev) = act.push_undo {
                                self.history.push_state(&prev);
                            }
                            for c in act.commands {
                                self.engine.send(c);
                            }
                            if let Some((ti, pad)) = act.load_sample_pad {
                                self.pending_drum_sample = Some((ti, pad));
                                self.file_modal
                                    .open_for(FileDialogMode::ImportWav, "drum_sample");
                            }
                            if let Some((ti, pad)) = act.clear_sample_pad {
                                self.drum_seq.pad_sample_names.remove(&(ti, pad));
                                self.engine.send(EngineCommand::SetDrumPadSample {
                                    track_idx: ti,
                                    pad,
                                    samples: None,
                                });
                                self.status_msg = format!("Reverted {} pad to synth", pad.name());
                            }
                            if act.sync_project {
                                self.sync_project_to_engine();
                            }
                        }
                        StudioTab::Instrument => {
                            let act = show_instrument_rack(
                                ui,
                                &mut self.inst_rack,
                                &mut self.project,
                                self.selected_track,
                            );
                            if let Some(prev) = act.push_undo {
                                self.history.push_state(&prev);
                            }
                            for c in act.commands {
                                self.engine.send(c);
                            }
                            if let Some(inst_params) = act.open_playground_with {
                                self.release_keyboard_notes();
                                self.playground.load_instrument_params(inst_params);
                                self.show_playground = true;
                            }
                            if act.sync_project {
                                self.sync_project_to_engine();
                            }
                        }
                        StudioTab::MixerFx => {
                            let act = egui::ScrollArea::vertical()
                                .id_salt("mixer_dock_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    show_mixer(
                                        ui,
                                        &mut self.mixer,
                                        &mut self.project,
                                        &mut self.selected_track,
                                        &telemetry.track_peaks,
                                        telemetry.master_meter.peak_l_db,
                                        telemetry.master_meter.peak_r_db,
                                        telemetry.master_meter.clipped,
                                    )
                                })
                                .inner;
                            if let Some(prev) = act.push_undo {
                                self.history.push_state(&prev);
                            }
                            for c in act.commands {
                                self.engine.send(c);
                            }
                            if let Some(fi) = act.freeze_track {
                                self.freeze_track_now(fi);
                            }
                            if let Some(ui_idx) = act.unfreeze_track {
                                self.unfreeze_track_now(ui_idx);
                            }
                            if act.sync_project {
                                self.sync_project_to_engine();
                            }
                        }
                        StudioTab::AudioLab => {
                            let act = egui::ScrollArea::vertical()
                                .id_salt("audio_lab_dock_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    show_audio_lab(
                                        ui,
                                        &mut self.lab,
                                        &telemetry,
                                        &mut self.project,
                                        self.selected_track,
                                    )
                                })
                                .inner;
                            if let Some(prev) = act.push_undo {
                                self.history.push_state(&prev);
                            }
                            if act.sync_project {
                                self.sync_project_to_engine();
                            }
                        }
                    }
                });

            // --- CENTER ARRANGEMENT TIMELINE ---
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG_DARKEST).inner_margin(8))
                .show(ctx, |ui| {
                    let cb_name = self.copied_clip.as_ref().map(|c| c.name.as_str());
                    let act = show_timeline(
                        ui,
                        &mut self.timeline,
                        &mut self.project,
                        &self.assets,
                        &mut self.selected_track,
                        &mut self.selected_clip,
                        telemetry.playhead_beat,
                        &telemetry.track_peaks,
                        self.grid_snap,
                        cb_name,
                    );
                    if self.timeline.hovered && ui.input(|i| i.pointer.any_pressed()) {
                        self.last_zoom_target = ZoomTarget::Timeline;
                    }
                    if let Some(prev) = act.push_undo {
                        self.history.push_state(&prev);
                    }
                    for c in act.commands {
                        self.engine.send(c);
                    }
                    if let Some(fi) = act.freeze_track {
                        self.freeze_track_now(fi);
                    }
                    if let Some(ui_idx) = act.unfreeze_track {
                        self.unfreeze_track_now(ui_idx);
                    }
                    if let Some(wav_track) = act.import_audio_for_track {
                        self.pending_wav_track = Some(wav_track);
                        self.file_modal.open_for(FileDialogMode::ImportWav, "audio");
                    }
                    if act.open_clip_editor {
                        if let Some((ti, cid)) = self.selected_clip {
                            if let Some(c) = self
                                .project
                                .tracks
                                .get(ti)
                                .and_then(|t| t.clips.iter().find(|c| c.id == cid))
                            {
                                self.active_tab = match c.content {
                                    ClipContent::Midi(_) => {
                                        self.last_zoom_target = ZoomTarget::PianoRoll;
                                        StudioTab::PianoRoll
                                    }
                                    ClipContent::Pattern(_) => StudioTab::DrumSeq,
                                    ClipContent::Audio(_) => StudioTab::MixerFx,
                                };
                            }
                        }
                    }
                    if let Some((ti, cid)) = act.copy_clip {
                        self.selected_track = ti;
                        self.selected_clip = Some((ti, cid));
                        self.copy_selection();
                    }
                    if act.duplicate_clip {
                        self.duplicate_selection();
                    }
                    if act.paste_clip {
                        self.paste_clip_at(None, None, false, telemetry.playhead_beat);
                    }
                    if let Some((ti, beat)) = act.paste_clip_at {
                        self.paste_clip_at(Some(ti), Some(beat), false, telemetry.playhead_beat);
                    }
                    if act.paste_clip_new_track {
                        self.paste_clip_at(None, None, true, telemetry.playhead_beat);
                    }
                    if act.open_playground {
                        self.release_keyboard_notes();
                        self.show_playground = true;
                        self.playground.synced_on_open = false;
                    }
                    if let Some(del_idx) = act.deleted_track {
                        let old = std::mem::take(&mut self.drum_seq.pad_sample_names);
                        for ((ti, pad), name) in old {
                            if ti < del_idx {
                                self.drum_seq.pad_sample_names.insert((ti, pad), name);
                            } else if ti > del_idx {
                                self.drum_seq.pad_sample_names.insert((ti - 1, pad), name);
                            }
                        }
                    }
                    if act.sync_project {
                        self.sync_project_to_engine();
                    }
                });
        }

        // File Browser Modal
        if let Some(res) = self.file_modal.show(ctx) {
            self.handle_file_dialog_result(res);
        }
        if !self.file_modal.open {
            self.pending_playground_wav_take = None;
        }

        // Help Modal
        if self.show_help {
            let mut open = self.show_help;
            egui::Window::new("MidnightDAW Quick-Start & Shortcuts")
                .open(&mut open)
                .collapsible(false)
                .default_width(440.0)
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Keyboard Shortcuts").strong().color(ACCENT_CYAN));
                    ui.label("• Space: Play / Pause");
                    ui.label("• Mouse Side Back (Extra1) / Home / Shift+Space: Play from Beginning (Bar 1)");
                    ui.label("• L: Toggle Loop");
                    ui.label("• K: Toggle On-Screen QWERTY Keyboard");
                    ui.label("• Z..M / Q..U: Play 2-Octave Live Synth Keys ([ / ] shifts octave)");
                    ui.label(format!("• {PRIMARY_MOD}+Z / {PRIMARY_MOD}+Y: Undo / Redo"));
                    ui.label(format!("• {PRIMARY_MOD}+C / {PRIMARY_MOD}+V / {PRIMARY_MOD}+D: Copy / Paste / Duplicate clip or Piano Roll notes"));
                    ui.label(format!("• {PRIMARY_MOD}+S: Quick Save project"));
                    ui.label(format!("• {PRIMARY_MOD} + + / - / 0: Zoom In / Out / Reset (Piano Roll or Timeline; Alt+Wheel = Piano Roll height)"));
                    ui.label(format!("• {PRIMARY_MOD} + Wheel: Zoom Timeline / Piano Roll at cursor ({PRIMARY_MOD}+Alt +/-/0 = UI scale)"));
                    ui.separator();
                    ui.label(egui::RichText::new("Mouse Controls").strong().color(ACCENT_VIOLET));
                    ui.label("• Knobs & Faders: Vertical drag (Shift = fine, Double-click = reset)");
                    ui.label("• Timeline: Double-click lane = new clip, Drag loop edges = resize loop, R-click clip = split/dup/del");
                    ui.label("• Live Recording: Arm ● Rec + Play, then jam on QWERTY keys to overdub MIDI notes");
                    ui.label("• Mixer EQ: Drag colored band nodes on the EQ curve (scroll wheel = Q)");
                    ui.label("• Piano Roll: Click = draw note/chord, Drag right edge = resize, Right-click = delete");
                    ui.label("• Drum Seq: L-Click = hit/accent, R-Click = probability %, N/K/R = Euclidean rhythms");
                    ui.label("• Track Freeze (Frz): Bounces track to compact i16 RAM cache (great for 8GB systems!)");
                    ui.label("• Tabbed Playground: Switch between all 7 instruments (PolySynth, FM/Pluck, Drum Kit, Midnight Synth, Tonewheel Organ, Acid/Sub Bass, Acoustic Keys)");
                    ui.label(format!("• Recordings: Record in Playground -> Copy ({PRIMARY_MOD}+C) -> switch to Project -> Paste ({PRIMARY_MOD}+V) repeatedly to multiply clips without overlap!"));
                });
            self.show_help = open;
        }

        // Smoke test auto-exit after N real GUI frames
        if let Some(rem) = self.smoke_test_frames_left {
            if rem == 0 {
                self.smoke_test_frames_left = None;
                let mem = read_process_mem_stats();
                println!(
                    "GUI_SMOKE_TEST_OK: frames_rendered=20 playhead_beat={:.3} peak_l_db={:.2} backend='{}' Pss={:.2}MB PrivateDirty={:.2}MB VmRSS={:.2}MB eco={}",
                    telemetry.playhead_beat,
                    telemetry.master_meter.peak_l_db,
                    telemetry.backend_name,
                    mem.pss_mb,
                    mem.private_dirty_mb,
                    mem.rss_mb,
                    self.eco_mode
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.smoke_test_frames_left = Some(rem - 1);
                ctx.request_repaint();
            }
            return;
        }

        // Smart 8GB-RAM repaint discipline: idle = 0% CPU, active = 60fps (or 30fps Eco)
        let audio_active = telemetry.playing
            || telemetry.active_voices > 0
            || self.show_playground
            || telemetry.master_meter.peak_l_db > -70.0
            || telemetry.master_meter.peak_r_db > -70.0;
        if audio_active {
            let interval = if self.eco_mode { 33 } else { 16 };
            ctx.request_repaint_after(Duration::from_millis(interval));
        }
    }
}

/// Returns the earliest non-overlapping beat position `>= desired_beat` for a clip of length `clip_len`.
pub fn compute_non_overlapping_paste_beat(clips: &[Clip], desired_beat: f64, clip_len: f64) -> f64 {
    let mut beat = desired_beat.max(0.0);
    let len = clip_len.max(0.25);
    loop {
        let mut collided_end: Option<f64> = None;
        for c in clips {
            let c_end = c.start_beat + c.length_beats;
            if c.start_beat < beat + len - 1.0e-4 && c_end > beat + 1.0e-4 {
                collided_end = Some(collided_end.map_or(c_end, |prev| prev.max(c_end)));
            }
        }
        match collided_end {
            Some(next) if next > beat + 1.0e-4 => beat = next,
            _ => return beat,
        }
    }
}

#[allow(dead_code)]
fn unused_colors_guard() -> (Color32, Color32, Color32) {
    (BG_CARD, TEXT_PRIMARY, Color32::TRANSPARENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    fn key_event(key: Key, physical_key: Option<Key>, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn ctrl_zoom_shortcuts_match_plus_equals_minus_and_numpad() {
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let ctrl_shift = ctrl | Modifiers::SHIFT;
        let ctrl_alt = ctrl | Modifiers::ALT;

        let mut input = egui::InputState::default();
        input
            .events
            .push(key_event(Key::Plus, Some(Key::Equals), ctrl_shift));
        assert_eq!(consume_zoom_key(&mut input, false), Some(ZoomKeyAction::In));
        assert!(input.events.is_empty());

        input
            .events
            .push(key_event(Key::Equals, Some(Key::Equals), ctrl));
        assert_eq!(consume_zoom_key(&mut input, false), Some(ZoomKeyAction::In));

        input
            .events
            .push(key_event(Key::Minus, Some(Key::Minus), ctrl));
        assert_eq!(
            consume_zoom_key(&mut input, false),
            Some(ZoomKeyAction::Out)
        );

        input
            .events
            .push(key_event(Key::Num0, Some(Key::Num0), ctrl));
        assert_eq!(
            consume_zoom_key(&mut input, false),
            Some(ZoomKeyAction::Reset)
        );

        // Ctrl+Alt should only match require_alt = true
        input
            .events
            .push(key_event(Key::Plus, Some(Key::Plus), ctrl_alt));
        assert_eq!(consume_zoom_key(&mut input, false), None);
        assert_eq!(consume_zoom_key(&mut input, true), Some(ZoomKeyAction::In));
    }

    #[test]
    fn playground_recording_copy_paste_multiplies_in_empty_project() {
        let mut project = Project::empty_ready();
        let mut assets: HashMap<u64, Arc<AudioAsset>> = HashMap::new();
        assert!(project.tracks.is_empty());

        // Simulate copying a Playground stereo recording to clipboard
        let asset_id = project.alloc_id();
        let sr = 48_000_u32;
        let len_frames = sr as usize * 2; // 2s = 4 beats at 120 BPM
        let asset = AudioAsset::from_stereo_i16(
            asset_id,
            "Organ Take 1".to_string(),
            sr,
            vec![1500; len_frames],
            vec![-1500; len_frames],
        );
        let dur_beats = ((asset.duration_secs() * project.bpm as f64) / 60.0).max(1.0);
        assets.insert(asset_id, Arc::new(asset));
        let clipboard_clip = Clip {
            id: 0,
            name: "Organ Take 1".to_string(),
            start_beat: 0.0,
            length_beats: dur_beats,
            offset_beats: 0.0,
            loop_clip: false,
            color: None,
            content: ClipContent::Audio(AudioClipRef {
                asset_id,
                gain_db: 0.0,
                fade_in_beats: 0.02,
                fade_out_beats: 0.05,
            }),
        };

        // Paste 3 times into the initially empty project (auto-creates Audio track, tiles cleanly)
        let mut selected_track = 0_usize;
        for paste_num in 0..3 {
            let compatible = project
                .tracks
                .get(selected_track)
                .map(|t| matches!(t.kind, TrackKind::Audio))
                .unwrap_or(false);
            let dest_track = if compatible {
                selected_track
            } else {
                let tid = project.alloc_id();
                project.tracks.push(Track::new_audio(
                    tid,
                    clipboard_clip.name.clone(),
                    [52, 211, 153],
                ));
                project.tracks.len() - 1
            };
            let mut copy = clipboard_clip.clone();
            copy.id = project.alloc_id();
            copy.start_beat = compute_non_overlapping_paste_beat(
                &project.tracks[dest_track].clips,
                0.0,
                copy.length_beats,
            );
            project.tracks[dest_track].clips.push(copy);
            selected_track = dest_track;
            assert_eq!(project.tracks[dest_track].clips.len(), paste_num + 1);
        }

        assert_eq!(project.tracks.len(), 1);
        let clips = &project.tracks[0].clips;
        assert_eq!(clips.len(), 3);
        assert!(assets.contains_key(&asset_id));
        assert!((clips[0].start_beat - 0.0).abs() < 1e-4);
        assert!((clips[1].start_beat - dur_beats).abs() < 1e-4);
        assert!((clips[2].start_beat - dur_beats * 2.0).abs() < 1e-4);
    }

    #[test]
    fn non_overlapping_paste_tiles_recordings_back_to_back() {
        let make_clip = |id: u64, start: f64, len: f64| Clip {
            id,
            name: format!("Take {id}"),
            start_beat: start,
            length_beats: len,
            offset_beats: 0.0,
            loop_clip: false,
            color: None,
            content: ClipContent::Audio(AudioClipRef {
                asset_id: 1,
                gain_db: 0.0,
                fade_in_beats: 0.02,
                fade_out_beats: 0.05,
            }),
        };

        let mut clips = Vec::new();
        let b1 = compute_non_overlapping_paste_beat(&clips, 0.0, 4.0);
        assert!((b1 - 0.0).abs() < 1e-6);
        clips.push(make_clip(1, b1, 4.0));

        let b2 = compute_non_overlapping_paste_beat(&clips, 0.0, 4.0);
        assert!((b2 - 4.0).abs() < 1e-6);
        clips.push(make_clip(2, b2, 4.0));

        let b3 = compute_non_overlapping_paste_beat(&clips, 0.0, 4.0);
        assert!((b3 - 8.0).abs() < 1e-6);
        clips.push(make_clip(3, b3, 4.0));
        assert_eq!(clips.len(), 3);
    }

    #[test]
    fn studio_dock_preserves_resized_height_across_all_tabs() {
        let ctx = egui::Context::default();
        let dock_id = egui::Id::new("midnight_studio_dock");
        let mut project = midnight_model::build_demo_project(DemoKind::ALL[0]);
        let mut piano_roll = PianoRollState::default();
        let mut drum_seq = DrumSeqState::default();
        let mut inst_rack = InstrumentRackState::default();
        let mut mixer = MixerState::default();
        let mut lab = LabState::default();
        let mut grid_snap = GridSnap::Sixteenth;
        let telemetry = midnight_engine::EngineTelemetry::default();

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };

        for target_h in [520.0_f32, 230.0_f32, 210.0_f32] {
            for track_idx in 0..project.tracks.len().min(3) {
                let mut selected_track = track_idx;
                // Simulate the user having resized the dock to `target_h`.
                ctx.data_mut(|d| {
                    d.insert_persisted(
                        dock_id,
                        egui::panel::PanelState {
                            rect: egui::Rect::from_min_max(
                                egui::pos2(0.0, 900.0 - target_h),
                                egui::pos2(1400.0, 900.0),
                            ),
                        },
                    );
                });

                for (tab, _) in StudioTab::ALL {
                    // Run 2 frames per tab so PanelState round-trips through egui memory.
                    for _ in 0..2 {
                        let _ = ctx.run(raw_input.clone(), |ctx| {
                            egui::TopBottomPanel::bottom("midnight_studio_dock")
                                .resizable(true)
                                .default_height(330.0)
                                .min_height(210.0)
                                .frame(egui::Frame::NONE.fill(BG_PANEL).inner_margin(8))
                                .show(ctx, |ui| {
                                    let dock_inner_h = ui.available_height();
                                    ui.set_min_height(dock_inner_h);
                                    ui.horizontal(|ui| {
                                        for (t, label) in StudioTab::ALL {
                                            let _ = pill_toggle(ui, label, t == tab, ACCENT_CYAN);
                                        }
                                    });
                                    ui.separator();
                                    match tab {
                                        StudioTab::PianoRoll => {
                                            let _ = show_piano_roll(
                                                ui,
                                                &mut piano_roll,
                                                &mut project,
                                                selected_track,
                                                None,
                                                0.0,
                                                &mut grid_snap,
                                            );
                                        }
                                        StudioTab::DrumSeq => {
                                            let _ = show_drum_seq(
                                                ui,
                                                &mut drum_seq,
                                                &mut project,
                                                selected_track,
                                                None,
                                                0.0,
                                                false,
                                            );
                                        }
                                        StudioTab::Instrument => {
                                            let _ = show_instrument_rack(
                                                ui,
                                                &mut inst_rack,
                                                &mut project,
                                                selected_track,
                                            );
                                        }
                                        StudioTab::MixerFx => {
                                            let _ = egui::ScrollArea::vertical()
                                                .id_salt("mixer_dock_scroll")
                                                .auto_shrink([false, false])
                                                .show(ui, |ui| {
                                                    show_mixer(
                                                        ui,
                                                        &mut mixer,
                                                        &mut project,
                                                        &mut selected_track,
                                                        &telemetry.track_peaks,
                                                        telemetry.master_meter.peak_l_db,
                                                        telemetry.master_meter.peak_r_db,
                                                        telemetry.master_meter.clipped,
                                                    )
                                                });
                                        }
                                        StudioTab::AudioLab => {
                                            let _ = egui::ScrollArea::vertical()
                                                .id_salt("audio_lab_dock_scroll")
                                                .auto_shrink([false, false])
                                                .show(ui, |ui| {
                                                    show_audio_lab(
                                                        ui,
                                                        &mut lab,
                                                        &telemetry,
                                                        &mut project,
                                                        selected_track,
                                                    )
                                                });
                                        }
                                    }
                                });
                            egui::CentralPanel::default().show(ctx, |_ui| {});
                        });
                    }

                    let state = egui::panel::PanelState::load(&ctx, dock_id)
                        .expect("dock PanelState should be persisted");
                    assert!(
                        (state.rect.height() - target_h).abs() <= 1.0,
                        "dock height drifted on tab {:?} (track {}): expected {}, got {}",
                        tab,
                        track_idx,
                        target_h,
                        state.rect.height()
                    );
                }
            }
        }
    }
}
