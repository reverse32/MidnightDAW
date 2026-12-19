//! Integration tests for generalized Multi-Instrument Playground, sequencer,
//! recording capture, and take preview playback.

use std::sync::Arc;

use midnight_dsp::synth::{DrumPadId, InstrumentKind, InstrumentParams, PlaygroundSynthParams};
use midnight_engine::{spsc_channel, EngineCommand, PlaygroundSequenceKind, RenderGraph};
use midnight_model::AudioAsset;

#[test]
fn playground_sequencer_and_recorder_capture_finite_stereo_audio() {
    let sr = 48_000.0;
    let mut graph = RenderGraph::new(sr);
    let (rec_tx, rec_rx) = spsc_channel::<[i16; 2]>(16_384);
    graph.attach_playground_recorder(rec_tx);

    let preset = PlaygroundSynthParams::presets()
        .into_iter()
        .find(|(name, _)| *name == "Dual Morph Lead (XY)")
        .unwrap()
        .1;

    graph.apply_command(EngineCommand::UpdatePlaygroundParams(Box::new(preset)));
    graph.apply_command(EngineCommand::PlaygroundSetXy { x: 0.7, y: 0.6 });
    graph.apply_command(EngineCommand::PlaygroundSetSequence {
        kind: PlaygroundSequenceKind::MidnightPulseDrums,
        playing: true,
    });
    graph.apply_command(EngineCommand::PlaygroundSetRecording(true));

    let mut l = vec![0.0_f32; 512];
    let mut r = vec![0.0_f32; 512];
    let mut energy = 0.0_f32;
    for _ in 0..24 {
        graph.process_block(&mut l, &mut r);
        for (&sl, &sr_s) in l.iter().zip(r.iter()) {
            assert!(sl.is_finite() && sr_s.is_finite());
            energy += sl * sl + sr_s * sr_s;
        }
    }
    assert!(energy > 0.1, "expected audible sequencer + drums output");

    let tel = graph.snapshot_telemetry(1.0, 0, 512, "Null");
    assert!(tel.playground.seq_playing);
    assert!(tel.playground.seq_progress > 0.0);
    assert!(tel.playground.peak_l > 0.01);

    let mut captured_l = Vec::new();
    let mut captured_r = Vec::new();
    let mut non_zero = 0_usize;
    while let Some([cl, cr]) = rec_rx.try_pop() {
        captured_l.push(cl);
        captured_r.push(cr);
        if cl != 0 || cr != 0 {
            non_zero += 1;
        }
    }
    assert_eq!(captured_l.len(), 24 * 512);
    assert!(non_zero > 500, "expected recorded non-zero samples");

    // Stop sequence & verify take preview plays back captured stereo audio and terminates cleanly.
    graph.apply_command(EngineCommand::PlaygroundSetRecording(false));
    graph.apply_command(EngineCommand::PlaygroundSetSequence {
        kind: PlaygroundSequenceKind::MidnightPulseDrums,
        playing: false,
    });
    graph.apply_command(EngineCommand::PlaygroundAllNotesOff);
    let preview = Arc::new(AudioAsset::from_stereo_i16(
        99,
        "Test Take".to_string(),
        48_000,
        captured_l[..2048].to_vec(),
        captured_r[..2048].to_vec(),
    ));
    graph.apply_command(EngineCommand::PlaygroundPreviewTake(Some(preview)));
    let mut preview_energy = 0.0_f32;
    for _ in 0..8 {
        graph.process_block(&mut l, &mut r);
        for (&sl, &sr_s) in l.iter().zip(r.iter()) {
            assert!(sl.is_finite() && sr_s.is_finite());
            preview_energy += sl * sl + sr_s * sr_s;
        }
    }
    assert!(preview_energy > 0.01, "expected audible take preview");
    let tel_after = graph.snapshot_telemetry(1.0, 0, 512, "Null");
    assert!(!tel_after.playground.preview_playing);
}

#[test]
fn playground_switches_across_all_seven_instruments_cleanly() {
    let sr = 48_000.0;
    let mut graph = RenderGraph::new(sr);
    let mut l = vec![0.0_f32; 512];
    let mut r = vec![0.0_f32; 512];

    for kind in InstrumentKind::ALL {
        graph.apply_command(EngineCommand::PlaygroundSetInstrument(Box::new(
            kind.default_params(),
        )));
        if kind == InstrumentKind::DrumKit {
            graph.apply_command(EngineCommand::PlaygroundTriggerDrumPad {
                pad: DrumPadId::Kick,
                velocity: 0.95,
            });
        } else {
            graph.apply_command(EngineCommand::PlaygroundNoteOn {
                note: if kind == InstrumentKind::AcidBass {
                    36
                } else {
                    60
                },
                velocity: 0.9,
            });
        }

        let mut energy = 0.0_f32;
        for _ in 0..8 {
            graph.process_block(&mut l, &mut r);
            for (&sl, &sr_s) in l.iter().zip(r.iter()) {
                assert!(sl.is_finite() && sr_s.is_finite());
                energy += sl * sl + sr_s * sr_s;
            }
        }
        assert!(
            energy > 0.02,
            "expected audible output for instrument tab {}",
            kind.name()
        );
        let tel = graph.snapshot_telemetry(1.0, 0, 512, "Null");
        assert!(
            tel.playground.scope.iter().any(|&s| s.abs() > 1e-4),
            "expected live scope for {}",
            kind.name()
        );
        graph.apply_command(EngineCommand::PlaygroundAllNotesOff);
    }

    // Verify DrumKit groove sequence works without panic
    graph.apply_command(EngineCommand::PlaygroundSetInstrument(Box::new(
        InstrumentParams::DrumKit(midnight_dsp::synth::DrumKitParams::default()),
    )));
    graph.apply_command(EngineCommand::PlaygroundSetSequence {
        kind: PlaygroundSequenceKind::DrumGroove,
        playing: true,
    });
    let mut groove_energy = 0.0_f32;
    for _ in 0..16 {
        graph.process_block(&mut l, &mut r);
        groove_energy += l.iter().map(|s| s * s).sum::<f32>();
    }
    assert!(groove_energy > 0.05, "expected audible drum groove");
}
