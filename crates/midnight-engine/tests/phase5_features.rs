//! Integration tests for Phase 5 features: silence-aware FX auto-sleep,
//! seamless MIDI clip looping, Mastering Presets, and custom DrumKit sample pads.

use std::sync::Arc;

use midnight_dsp::fx::{EffectParams, EffectSlotParams, StereoReverbParams};
use midnight_dsp::synth::{DrumKitParams, DrumPadId, InstrumentParams, PolySynthParams};
use midnight_engine::{
    render_project_to_buffers, EngineCommand, OfflineRenderOptions, RenderGraph,
};
use midnight_model::{
    Clip, ClipContent, MasteringPreset, MidiClip, MidiNote, Project, Track, WavBitDepth,
};

#[test]
fn silence_aware_fx_auto_sleep_and_wakeup() {
    let mut proj = Project::default();
    proj.tracks[0]
        .fx_chain
        .push(EffectSlotParams::new(EffectParams::StereoReverb(
            StereoReverbParams::default(),
        )));
    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj, Vec::new());

    let mut l = [0.0_f32; 512];
    let mut r = [0.0_f32; 512];
    for _ in 0..200 {
        graph.process_block(&mut l, &mut r);
    }
    assert_eq!(graph.sleeping_tracks_count(), 1);

    // Triggering a live note wakes the track instantaneously!
    graph.apply_command(EngineCommand::AuditionNoteOn {
        track_idx: 0,
        note: 60,
        velocity: 0.9,
    });
    graph.process_block(&mut l, &mut r);
    assert_eq!(graph.sleeping_tracks_count(), 0);
}

#[test]
fn midi_clip_loop_repeats_pattern_into_bars_5_to_8() {
    let mut proj = Project {
        loop_enabled: false,
        ..Default::default()
    };
    proj.tracks[0] = Track::new_instrument(
        1,
        "Loop Synth",
        [56, 189, 248],
        InstrumentParams::PolySynth(PolySynthParams::default()),
    );
    // 4-beat (1 bar) clip stretched to 16 beats (4 bars)
    proj.tracks[0].clips.push(Clip {
        id: 2,
        name: "1-Bar Loop".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip {
            notes: vec![MidiNote {
                id: 3,
                pitch: 64,
                start_beat: 0.0,
                duration_beats: 0.5,
                velocity: 0.9,
            }],
        }),
    });

    let opts = OfflineRenderOptions {
        start_beat: 12.0, // Bar 4 (repeated iteration k=3!)
        end_beat: 16.0,
        tail_secs: 0.2,
        bit_depth: WavBitDepth::Float32,
        normalize_db: None,
    };
    let (l, _) = render_project_to_buffers(&proj, &[], &opts);
    let peak = l.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(peak > 0.05, "Looped bar 4 was silent: peak={peak}");
}

#[test]
fn all_mastering_presets_render_bounded_audio() {
    for preset in MasteringPreset::ALL {
        let mut proj = Project::default();
        proj.tracks[0].clips.push(Clip {
            id: 10,
            name: "Note".to_string(),
            start_beat: 0.0,
            length_beats: 4.0,
            offset_beats: 0.0,
            loop_clip: false,
            color: None,
            content: ClipContent::Midi(MidiClip {
                notes: vec![MidiNote {
                    id: 11,
                    pitch: 60,
                    start_beat: 0.0,
                    duration_beats: 2.0,
                    velocity: 0.95,
                }],
            }),
        });
        preset.apply_to_project(&mut proj);
        let opts = OfflineRenderOptions {
            start_beat: 0.0,
            end_beat: 4.0,
            tail_secs: 0.2,
            bit_depth: WavBitDepth::Float32,
            normalize_db: None,
        };
        let (l, r) = render_project_to_buffers(&proj, &[], &opts);
        let peak = l
            .iter()
            .chain(r.iter())
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        assert!(
            peak > 0.05 && peak <= 1.0,
            "Preset {:?} peak={peak}",
            preset
        );
    }
}

#[test]
fn custom_drum_pad_sample_command_plays_audio() {
    let mut proj = Project::default();
    proj.tracks[0] = Track::new_instrument(
        1,
        "Drums",
        [251, 113, 133],
        InstrumentParams::DrumKit(DrumKitParams::default()),
    );
    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj, Vec::new());

    let custom = Arc::new(vec![0.75_f32; 2048]);
    graph.apply_command(EngineCommand::SetDrumPadSample {
        track_idx: 0,
        pad: DrumPadId::Kick,
        samples: Some(custom),
    });
    graph.apply_command(EngineCommand::TriggerDrumPad {
        track_idx: 0,
        pad: DrumPadId::Kick,
        velocity: 1.0,
    });
    let mut l = [0.0_f32; 512];
    let mut r = [0.0_f32; 512];
    graph.process_block(&mut l, &mut r);
    let peak = l.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(peak > 0.1, "Custom drum pad sample silent: peak={peak}");
}
