//! MidnightDAW project data model, music theory tools, compact `i16` audio assets,
//! pure-Rust WAV & MIDI I/O, and built-in multi-track demo projects.

pub mod audio_clip;
pub mod demos;
pub mod midi_io;
pub mod project;
pub mod theory;
pub mod time;
pub mod wav;

pub use audio_clip::{AudioAsset, MIPMAP_BLOCK_FRAMES};
pub use demos::{build_demo_project, DemoKind};
pub use midi_io::{export_midi_file, import_midi_file};
pub use project::{
    AudioClipRef, AutomationLane, AutomationPoint, AutomationTarget, Clip, ClipContent,
    DrumPatternClip, DrumPatternLane, HistoryStack, MasteringPreset, MidiClip, MidiNote, Project,
    Track, TrackKind,
};
pub use theory::{
    arpeggiate_notes, chord_notes, euclidean_steps, generate_progression_notes, humanize_notes,
    is_in_scale, midi_note_name, mutate_melody_in_scale, quantize_notes, scale_degree_midi,
    snap_to_scale, strum_notes, transpose_notes, ArpMode, ChordKind, NoteName, ProgressionPreset,
    ScaleKind,
};
pub use time::{beats_to_samples, samples_to_beats, BarBeatTick, GridSnap, TimeSignature, PPQ};
pub use wav::{read_wav_as_asset, write_wav_stereo, WavBitDepth};
