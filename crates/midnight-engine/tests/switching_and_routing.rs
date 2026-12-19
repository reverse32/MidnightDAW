//! Regression tests for instrument switching, track-node preservation across
//! track additions/deletions, DrumKit full-range MIDI mapping, Pattern clip
//! note-off on melodic synths, split MIDI clip playback, and play-past-end rewind.

use std::sync::Arc;

use midnight_dsp::synth::{
    AcidBassParams, AcousticKeysParams, DrawbarOrganParams, DrumKitParams, DrumPadId,
    FmPluckParams, InstrumentParams, PlaygroundSynthParams, PolySynthParams,
};
use midnight_engine::{EngineCommand, RenderGraph};
use midnight_model::{
    Clip, ClipContent, DrumPatternClip, MidiClip, MidiNote, Project, Track, TrackKind,
};

fn render_peak(graph: &mut RenderGraph, blocks: usize) -> f32 {
    let mut l = [0.0_f32; 512];
    let mut r = [0.0_f32; 512];
    let mut peak = 0.0_f32;
    for _ in 0..blocks {
        graph.process_block(&mut l, &mut r);
        for (&sl, &sr) in l.iter().zip(r.iter()) {
            assert!(sl.is_finite() && sr.is_finite(), "Non-finite audio sample");
            peak = peak.max(sl.abs()).max(sr.abs());
        }
    }
    peak
}

#[test]
fn switching_between_all_four_instruments_keeps_melodic_clip_audible() {
    let mut proj = Project {
        bpm: 120.0,
        loop_enabled: false,
        ..Default::default()
    };
    proj.tracks[0] = Track::new_instrument(
        1,
        "Lead",
        [56, 189, 248],
        InstrumentParams::PolySynth(PolySynthParams::default()),
    );
    // Upper-octave melodic notes (64, 67, 72) that previously fell silent on DrumKit.
    proj.tracks[0].clips.push(Clip {
        id: 2,
        name: "Melody".to_string(),
        start_beat: 0.0,
        length_beats: 4.0,
        offset_beats: 0.0,
        loop_clip: false,
        color: None,
        content: ClipContent::Midi(MidiClip {
            notes: vec![
                MidiNote {
                    id: 10,
                    pitch: 64,
                    start_beat: 0.0,
                    duration_beats: 0.5,
                    velocity: 0.9,
                },
                MidiNote {
                    id: 11,
                    pitch: 67,
                    start_beat: 0.5,
                    duration_beats: 0.5,
                    velocity: 0.9,
                },
                MidiNote {
                    id: 12,
                    pitch: 72,
                    start_beat: 1.0,
                    duration_beats: 0.5,
                    velocity: 0.9,
                },
            ],
        }),
    });

    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj.clone(), Vec::new());

    let instruments = [
        (
            "PolySynth",
            InstrumentParams::PolySynth(PolySynthParams::default()),
        ),
        (
            "FmPluck",
            InstrumentParams::FmPluck(FmPluckParams::default()),
        ),
        (
            "DrumKit",
            InstrumentParams::DrumKit(DrumKitParams::default()),
        ),
        (
            "PlaygroundSynth",
            InstrumentParams::PlaygroundSynth(PlaygroundSynthParams::default()),
        ),
        (
            "DrawbarOrgan",
            InstrumentParams::DrawbarOrgan(DrawbarOrganParams::default()),
        ),
        (
            "AcidBass",
            InstrumentParams::AcidBass(AcidBassParams::default()),
        ),
        (
            "AcousticKeys",
            InstrumentParams::AcousticKeys(AcousticKeysParams::default()),
        ),
        (
            "PolySynth2",
            InstrumentParams::PolySynth(PolySynthParams::default()),
        ),
    ];

    for (label, inst) in instruments {
        proj.tracks[0].kind = TrackKind::Instrument(Box::new(inst));
        graph.apply_command(EngineCommand::SyncProject(Box::new(proj.clone())));
        graph.seek_beat(0.0);
        graph.set_playing(true);
        let peak = render_peak(&mut graph, 60);
        assert!(
            peak > 0.02,
            "Track went silent after switching instrument to {label}: peak={peak}"
        );
    }
}

#[test]
fn switching_drum_pattern_track_to_melodic_synth_plays_and_releases_cleanly() {
    let mut proj = Project {
        bpm: 120.0,
        loop_enabled: false,
        ..Default::default()
    };
    proj.tracks[0] = Track::new_instrument(
        1,
        "Pattern Track",
        [251, 113, 133],
        InstrumentParams::DrumKit(DrumKitParams::default()),
    );
    let mut pat = DrumPatternClip::default();
    pat.lanes[0].velocities[0] = 110;
    pat.lanes[0].velocities[4] = 110;
    proj.tracks[0].clips.push(Clip {
        id: 2,
        name: "Beat".to_string(),
        start_beat: 0.0,
        length_beats: 4.0,
        offset_beats: 0.0,
        loop_clip: false,
        color: None,
        content: ClipContent::Pattern(Box::new(pat)),
    });

    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj.clone(), Vec::new());

    // Switch instrument from DrumKit to PolySynth
    proj.tracks[0].kind = TrackKind::Instrument(Box::new(InstrumentParams::PolySynth(
        PolySynthParams::default(),
    )));
    graph.apply_command(EngineCommand::SyncProject(Box::new(proj)));
    graph.seek_beat(0.0);
    graph.set_playing(true);

    let peak = render_peak(&mut graph, 40);
    assert!(peak > 0.02, "Pattern clip on PolySynth should be audible");

    // Pause and let release tails decay; scheduled notes must not stay stuck!
    graph.set_playing(false);
    let _ = render_peak(&mut graph, 200);
    let tel = graph.snapshot_telemetry(0.0, 0, 512, "Test");
    assert_eq!(
        tel.active_voices, 0,
        "Pattern notes stayed stuck after switching to PolySynth and pausing"
    );
}

#[test]
fn adding_and_deleting_tracks_preserves_live_voices_and_custom_drum_samples() {
    let mut proj = Project {
        bpm: 120.0,
        loop_enabled: false,
        ..Default::default()
    };
    proj.tracks = vec![
        Track::new_instrument(
            10,
            "Pad",
            [56, 189, 248],
            InstrumentParams::PolySynth(PolySynthParams::default()),
        ),
        Track::new_instrument(
            20,
            "Drums",
            [251, 113, 133],
            InstrumentParams::DrumKit(DrumKitParams::default()),
        ),
    ];

    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj.clone(), Vec::new());

    // Start a live held note on Track 0 and load a custom drum sample on Track 1
    graph.apply_command(EngineCommand::AuditionNoteOn {
        track_idx: 0,
        note: 60,
        velocity: 0.9,
    });
    let custom_sample = Arc::new(vec![0.75_f32; 4000]);
    graph.apply_command(EngineCommand::SetDrumPadSample {
        track_idx: 1,
        pad: DrumPadId::Kick,
        samples: Some(custom_sample),
    });
    assert!(render_peak(&mut graph, 4) > 0.02);

    // Add Track 2 and sync project: Track 0's live voice MUST keep sounding!
    proj.tracks.push(Track::new_instrument(
        30,
        "Pluck",
        [167, 139, 250],
        InstrumentParams::FmPluck(FmPluckParams::default()),
    ));
    graph.apply_command(EngineCommand::SyncProject(Box::new(proj.clone())));
    let peak_after_add = render_peak(&mut graph, 4);
    assert!(
        peak_after_add > 0.02,
        "Adding a new track silenced Track 0's live voice: peak={peak_after_add}"
    );

    // Delete Track 0 (Drums moves from index 1 -> 0): custom drum sample MUST survive!
    proj.tracks.remove(0);
    graph.apply_command(EngineCommand::SyncProject(Box::new(proj)));
    graph.apply_command(EngineCommand::TriggerDrumPad {
        track_idx: 0,
        pad: DrumPadId::Kick,
        velocity: 1.0,
    });
    let drum_peak = render_peak(&mut graph, 6);
    assert!(
        drum_peak > 0.1,
        "Custom drum sample was lost when another track was deleted: peak={drum_peak}"
    );
}

#[test]
fn split_midi_clip_second_half_plays_audible_audio() {
    let mut proj = Project {
        bpm: 120.0,
        loop_enabled: false,
        ..Default::default()
    };
    proj.tracks[0] = Track::new_instrument(
        1,
        "Split Synth",
        [56, 189, 248],
        InstrumentParams::PolySynth(PolySynthParams::default()),
    );
    // Right half of a 16-beat clip split at beat 8: start=8, len=8, offset=8, note at 10.0
    proj.tracks[0].clips.push(Clip {
        id: 2,
        name: "Right Half".to_string(),
        start_beat: 8.0,
        length_beats: 8.0,
        offset_beats: 8.0,
        loop_clip: false,
        color: None,
        content: ClipContent::Midi(MidiClip {
            notes: vec![MidiNote {
                id: 1,
                pitch: 60,
                start_beat: 10.0,
                duration_beats: 1.0,
                velocity: 0.9,
            }],
        }),
    });

    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj, Vec::new());
    graph.seek_beat(9.5);
    graph.set_playing(true);

    let peak = render_peak(&mut graph, 80);
    assert!(
        peak > 0.02,
        "Second half of split MIDI clip was silent: peak={peak}"
    );
}

#[test]
fn play_past_arrangement_end_rewinds_to_start() {
    let mut proj = Project {
        bpm: 120.0,
        loop_enabled: false,
        ..Default::default()
    };
    proj.tracks[0] = Track::new_instrument(
        1,
        "Synth",
        [56, 189, 248],
        InstrumentParams::PolySynth(PolySynthParams::default()),
    );
    proj.tracks[0].clips.push(Clip {
        id: 2,
        name: "Short".to_string(),
        start_beat: 0.0,
        length_beats: 4.0,
        offset_beats: 0.0,
        loop_clip: false,
        color: None,
        content: ClipContent::Midi(MidiClip {
            notes: vec![MidiNote {
                id: 1,
                pitch: 60,
                start_beat: 0.0,
                duration_beats: 1.0,
                velocity: 0.9,
            }],
        }),
    });

    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj, Vec::new());
    graph.seek_beat(24.0);
    graph.apply_command(EngineCommand::Play);

    assert!(graph.playhead_beat() < 0.01);
    let peak = render_peak(&mut graph, 30);
    assert!(peak > 0.02, "Rewound playback should be audible");
}
