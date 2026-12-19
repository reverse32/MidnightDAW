//! MidnightDAW lock-free audio engine, offline WAV renderer, track freeze, dynamic audio I/O, and ALSA MIDI input.

pub mod audio_io;
pub mod graph;
pub mod midi_in;
pub mod offline;
pub mod playground_seq;
pub mod spsc;

pub use audio_io::{
    probe_audio_backends, test_live_audio_open_close, AudioBackendInfo, AudioBackendKind,
    AudioEngine, EngineHandle,
};
pub use graph::{
    EngineCommand, EngineTelemetry, RenderGraph, MAX_TRACKS, SCOPE_LEN, SPECTRUM_BARS,
};
pub use midi_in::{probe_midi_input, MidiInputEvent, MidiInputHandle};
pub use offline::{
    freeze_track, render_project_to_buffers, render_project_to_wav, OfflineRenderOptions,
    RenderReport,
};
pub use playground_seq::{PlaygroundSequenceKind, PlaygroundSequencer};
pub use spsc::{spsc_channel, SpscConsumer, SpscProducer};
