//! Built-in multi-track musical demo projects showcasing MidnightDAW's synths, FX, and theory engine.

use midnight_dsp::fx::{
    DelaySyncMode, EffectParams, EffectSlotParams, EqBandKind, EqBandParams, ParametricEqParams,
    PingPongDelayParams, SaturationMode, SaturatorParams, StereoChorusParams, StereoReverbParams,
};
use midnight_dsp::synth::{
    DrumKitParams, DrumPadId, FmPluckParams, InstrumentParams, PolySynthParams,
};

use crate::project::{
    AutomationPoint, AutomationTarget, Clip, ClipContent, DrumPatternClip, MidiClip, MidiNote,
    Project, Track,
};
use crate::theory::{
    arpeggiate_notes, generate_progression_notes, strum_notes, ArpMode, NoteName,
    ProgressionPreset, ScaleKind,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DemoKind {
    #[default]
    MidnightSkyline,
    RainyRooftop,
    EuclideanPolyPulse,
    VelvetStrings,
    BlankProject,
}

impl DemoKind {
    pub const ALL: [Self; 5] = [
        Self::MidnightSkyline,
        Self::RainyRooftop,
        Self::EuclideanPolyPulse,
        Self::VelvetStrings,
        Self::BlankProject,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::MidnightSkyline => "Midnight Skyline (Synthwave)",
            Self::RainyRooftop => "Rainy Rooftop (Lo-Fi Chill)",
            Self::EuclideanPolyPulse => "Euclidean Poly-Pulse",
            Self::VelvetStrings => "Velvet Strings & Harp",
            Self::BlankProject => "Blank Studio Template",
        }
    }
}

fn find_poly_preset(name: &str) -> PolySynthParams {
    PolySynthParams::presets()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, p)| p)
        .unwrap_or_default()
}

fn find_fm_preset(name: &str) -> FmPluckParams {
    FmPluckParams::presets()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, p)| p)
        .unwrap_or_default()
}

fn find_drum_preset(name: &str) -> DrumKitParams {
    DrumKitParams::presets()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, p)| p)
        .unwrap_or_default()
}

fn make_eq_hp_boost(hpf_hz: f32, air_gain_db: f32) -> EffectSlotParams {
    let mut eq = ParametricEqParams {
        hpf_enabled: hpf_hz > 20.0,
        hpf_hz,
        ..Default::default()
    };
    eq.bands[3] = EqBandParams {
        enabled: air_gain_db.abs() > 0.05,
        kind: EqBandKind::HighShelf,
        freq_hz: 8000.0,
        gain_db: air_gain_db,
        q: 0.707,
    };
    EffectSlotParams::new(EffectParams::ParametricEq(eq))
}

pub fn build_demo_project(kind: DemoKind) -> Project {
    match kind {
        DemoKind::MidnightSkyline => build_midnight_skyline(),
        DemoKind::RainyRooftop => build_rainy_rooftop(),
        DemoKind::EuclideanPolyPulse => build_euclidean_polypulse(),
        DemoKind::VelvetStrings => build_velvet_strings(),
        DemoKind::BlankProject => Project::empty_ready(),
    }
}

fn build_midnight_skyline() -> Project {
    let mut proj = Project {
        name: "Midnight Skyline".to_string(),
        bpm: 118.0,
        root_note: NoteName::A,
        scale: ScaleKind::Minor,
        loop_enabled: true,
        loop_start_beat: 0.0,
        loop_end_beat: 32.0,
        send_reverb: StereoReverbParams {
            room_size: 0.84,
            damping: 0.38,
            pre_delay_ms: 22.0,
            width: 0.95,
            shimmer: 0.16,
            mix: 1.0,
        },
        send_delay: PingPongDelayParams {
            sync: DelaySyncMode::DottedEighth,
            feedback: 0.44,
            ping_pong: true,
            tone_lp_hz: 4200.0,
            tone_hp_hz: 180.0,
            mix: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };
    proj.tracks.clear();
    proj.next_id = 1;

    // 1. Drums (Synthwave Linndrum)
    let id = proj.alloc_id();
    let mut drums = Track::new_instrument(
        id,
        "Linndrum Kit",
        [235, 96, 130],
        InstrumentParams::DrumKit(find_drum_preset("Synthwave Linndrum")),
    );
    drums.volume_db = -2.5;
    drums.send_reverb = 0.22;
    let mut pat = DrumPatternClip::default();
    pat.lanes[DrumPadId::Kick.index()].velocities =
        vec![122, 0, 0, 0, 118, 0, 0, 0, 122, 0, 0, 0, 118, 0, 82, 0];
    pat.lanes[DrumPadId::Snare.index()].velocities =
        vec![0, 0, 0, 0, 115, 0, 0, 0, 0, 0, 0, 0, 118, 0, 0, 72];
    pat.lanes[DrumPadId::Clap.index()].velocities =
        vec![0, 0, 0, 0, 95, 0, 0, 0, 0, 0, 0, 0, 98, 0, 0, 0];
    pat.lanes[DrumPadId::ClosedHat.index()].velocities = vec![
        70, 50, 95, 55, 70, 50, 95, 55, 70, 50, 95, 55, 70, 50, 95, 65,
    ];
    pat.lanes[DrumPadId::OpenHat.index()].velocities =
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 90, 0];
    let clip_id = proj.alloc_id();
    drums.clips.push(Clip {
        id: clip_id,
        name: "Neon Beat".to_string(),
        start_beat: 0.0,
        length_beats: 32.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Pattern(Box::new(pat)),
    });
    proj.tracks.push(drums);

    // 2. Driving 8th-note Synthwave Bass (A - F - C - G)
    let id = proj.alloc_id();
    let mut bass = Track::new_instrument(
        id,
        "Cyber Bass",
        [82, 198, 255],
        InstrumentParams::PolySynth(find_poly_preset("Cyber Bass")),
    );
    bass.volume_db = -4.5;
    bass.send_reverb = 0.04;
    bass.fx_chain.push(make_eq_hp_boost(30.0, -1.5));
    let mut bass_notes = Vec::new();
    let bass_roots = [45_u8, 41, 48, 43, 45, 41, 48, 43]; // A2, F2, C3, G2
    for (bar, &root) in bass_roots.iter().enumerate() {
        for step in 0..8 {
            let nid = proj.alloc_id();
            let pitch = if step == 7 { root + 12 } else { root };
            bass_notes.push(MidiNote {
                id: nid,
                pitch,
                start_beat: bar as f64 * 4.0 + step as f64 * 0.5,
                duration_beats: 0.42,
                velocity: if step % 2 == 0 { 0.92 } else { 0.72 },
            });
        }
    }
    let clip_id = proj.alloc_id();
    bass.clips.push(Clip {
        id: clip_id,
        name: "Driving 8ths".to_string(),
        start_beat: 0.0,
        length_beats: 32.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: bass_notes }),
    });
    proj.tracks.push(bass);

    // 3. Warm Analog Pad with Filter Cutoff Automation
    let id = proj.alloc_id();
    let mut pad = Track::new_instrument(
        id,
        "Warm Analog Pad",
        [152, 118, 255],
        InstrumentParams::PolySynth(find_poly_preset("Warm Analog Pad")),
    );
    pad.volume_db = -7.0;
    pad.send_reverb = 0.45;
    pad.fx_chain
        .push(EffectSlotParams::new(EffectParams::StereoChorus(
            StereoChorusParams::default(),
        )));
    let pad_notes = generate_progression_notes(
        NoteName::A,
        ScaleKind::Minor,
        ProgressionPreset::MidnightSynthwave,
        3,
        8,
        &mut proj.next_id,
    );
    let clip_id = proj.alloc_id();
    pad.clips.push(Clip {
        id: clip_id,
        name: "Skyline Chords".to_string(),
        start_beat: 0.0,
        length_beats: 32.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: pad_notes }),
    });
    if let Some(lane) = pad
        .automation
        .iter_mut()
        .find(|l| l.target == AutomationTarget::FilterCutoff)
    {
        lane.visible = true;
        lane.points = vec![
            AutomationPoint {
                beat: 0.0,
                value: 0.28,
            },
            AutomationPoint {
                beat: 16.0,
                value: 0.72,
            },
            AutomationPoint {
                beat: 28.0,
                value: 0.85,
            },
            AutomationPoint {
                beat: 32.0,
                value: 0.32,
            },
        ];
    }
    proj.tracks.push(pad);

    // 4. Sparkling Starlight Arp
    let id = proj.alloc_id();
    let mut arp = Track::new_instrument(
        id,
        "Starlight Arp",
        [116, 232, 192],
        InstrumentParams::PolySynth(find_poly_preset("Dreamy Arp Lead")),
    );
    arp.volume_db = -7.5;
    arp.pan = 0.18;
    arp.send_reverb = 0.38;
    arp.send_delay = 0.42;
    let seed_chords = generate_progression_notes(
        NoteName::A,
        ScaleKind::Minor,
        ProgressionPreset::MidnightSynthwave,
        4,
        8,
        &mut proj.next_id,
    );
    let arp_notes = arpeggiate_notes(&seed_chords, 0.25, ArpMode::UpDown, &mut proj.next_id);
    let clip_id = proj.alloc_id();
    arp.clips.push(Clip {
        id: clip_id,
        name: "Starlight Arp".to_string(),
        start_beat: 0.0,
        length_beats: 32.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: arp_notes }),
    });
    proj.tracks.push(arp);

    proj
}

fn build_rainy_rooftop() -> Project {
    let mut proj = Project {
        name: "Rainy Rooftop".to_string(),
        bpm: 82.0,
        root_note: NoteName::F,
        scale: ScaleKind::Minor,
        loop_enabled: true,
        loop_start_beat: 0.0,
        loop_end_beat: 16.0,
        send_reverb: StereoReverbParams {
            room_size: 0.65,
            damping: 0.62,
            pre_delay_ms: 14.0,
            width: 0.80,
            shimmer: 0.0,
            mix: 1.0,
        },
        ..Default::default()
    };
    proj.tracks.clear();
    proj.next_id = 1;

    // 1. Dusty Lo-Fi Drums with Swing
    let id = proj.alloc_id();
    let mut drums = Track::new_instrument(
        id,
        "Dusty Kit",
        [232, 165, 92],
        InstrumentParams::DrumKit(find_drum_preset("Lo-Fi Dusty Kit")),
    );
    drums.volume_db = -3.0;
    drums.send_reverb = 0.14;
    let mut pat = DrumPatternClip {
        swing: 0.26,
        ..Default::default()
    };
    pat.lanes[DrumPadId::Kick.index()].velocities =
        vec![115, 0, 0, 0, 0, 0, 92, 0, 0, 0, 110, 0, 0, 70, 0, 0];
    pat.lanes[DrumPadId::Snare.index()].velocities =
        vec![0, 0, 0, 0, 105, 0, 0, 0, 0, 0, 0, 0, 108, 0, 0, 50];
    pat.lanes[DrumPadId::ClosedHat.index()].velocities =
        vec![65, 0, 55, 45, 70, 0, 60, 42, 68, 0, 55, 45, 70, 0, 62, 50];
    pat.lanes[DrumPadId::Rimshot.index()].velocities =
        vec![0, 0, 0, 0, 0, 0, 0, 68, 0, 0, 0, 0, 0, 0, 0, 0];
    let cid = proj.alloc_id();
    drums.clips.push(Clip {
        id: cid,
        name: "Swung Boom-Bap".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Pattern(Box::new(pat)),
    });
    proj.tracks.push(drums);

    // 2. DX Electric Piano Chords (strummed + WarmTape)
    let id = proj.alloc_id();
    let mut rhodes = Track::new_instrument(
        id,
        "Chill Rhodes",
        [244, 206, 118],
        InstrumentParams::FmPluck(find_fm_preset("DX Electric Piano")),
    );
    rhodes.volume_db = -4.5;
    rhodes.send_reverb = 0.28;
    rhodes.send_delay = 0.16;
    rhodes
        .fx_chain
        .push(EffectSlotParams::new(EffectParams::Saturator(
            SaturatorParams {
                mode: SaturationMode::WarmTape,
                drive: 2.0,
                tone: 0.58,
                mix: 0.45,
                ..Default::default()
            },
        )));
    rhodes
        .fx_chain
        .push(EffectSlotParams::new(EffectParams::StereoChorus(
            StereoChorusParams {
                rate_hz: 0.65,
                depth_ms: 4.0,
                feedback: 0.12,
                mix: 0.30,
            },
        )));
    let mut chords = generate_progression_notes(
        NoteName::F,
        ScaleKind::Minor,
        ProgressionPreset::LoFiChill,
        3,
        4,
        &mut proj.next_id,
    );
    strum_notes(&mut chords, 0.045);
    let cid = proj.alloc_id();
    rhodes.clips.push(Clip {
        id: cid,
        name: "Lo-Fi 7ths".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: chords }),
    });
    proj.tracks.push(rhodes);

    // 3. Warm Sub Bass
    let id = proj.alloc_id();
    let mut sub = Track::new_instrument(
        id,
        "Warm 808 Sub",
        [104, 176, 240],
        InstrumentParams::PolySynth(find_poly_preset("Deep 808 Sub")),
    );
    sub.volume_db = -4.0;
    sub.send_reverb = 0.0;
    let mut sub_notes = Vec::new();
    for (bar, &p) in [43_u8, 36, 41, 38].iter().enumerate() {
        let nid = proj.alloc_id();
        sub_notes.push(MidiNote {
            id: nid,
            pitch: p,
            start_beat: bar as f64 * 4.0,
            duration_beats: 3.5,
            velocity: 0.85,
        });
    }
    let cid = proj.alloc_id();
    sub.clips.push(Clip {
        id: cid,
        name: "Sub Roots".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: sub_notes }),
    });
    proj.tracks.push(sub);

    // 4. Nylon Guitar Melody
    let id = proj.alloc_id();
    let mut guitar = Track::new_instrument(
        id,
        "Nylon Guitar",
        [124, 218, 168],
        InstrumentParams::FmPluck(find_fm_preset("Nylon Acoustic Guitar")),
    );
    guitar.volume_db = -4.5;
    guitar.pan = -0.18;
    guitar.send_reverb = 0.35;
    guitar.send_delay = 0.25;
    let melody_pitches = [
        (0.5, 65, 1.0),
        (1.5, 68, 1.0),
        (2.5, 72, 1.2),
        (4.5, 70, 1.0),
        (6.0, 68, 1.5),
        (8.5, 65, 0.75),
        (9.5, 68, 0.75),
        (10.5, 75, 1.5),
        (12.5, 72, 1.0),
        (14.0, 68, 1.5),
    ];
    let g_notes: Vec<MidiNote> = melody_pitches
        .iter()
        .map(|&(start, pitch, dur)| {
            let nid = proj.alloc_id();
            MidiNote {
                id: nid,
                pitch,
                start_beat: start,
                duration_beats: dur,
                velocity: 0.82,
            }
        })
        .collect();
    let cid = proj.alloc_id();
    guitar.clips.push(Clip {
        id: cid,
        name: "Rooftop Melody".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: g_notes }),
    });
    proj.tracks.push(guitar);

    proj
}

fn build_euclidean_polypulse() -> Project {
    let mut proj = Project {
        name: "Euclidean Poly-Pulse".to_string(),
        bpm: 126.0,
        root_note: NoteName::D,
        scale: ScaleKind::Dorian,
        loop_enabled: true,
        loop_start_beat: 0.0,
        loop_end_beat: 16.0,
        send_reverb: StereoReverbParams {
            room_size: 0.88,
            damping: 0.35,
            pre_delay_ms: 18.0,
            width: 1.0,
            shimmer: 0.32,
            mix: 1.0,
        },
        ..Default::default()
    };
    proj.tracks.clear();
    proj.next_id = 1;

    // 1. Euclidean Polyrhythm Drums
    let id = proj.alloc_id();
    let mut drums = Track::new_instrument(
        id,
        "Euclidean Drums",
        [255, 118, 92],
        InstrumentParams::DrumKit(find_drum_preset("808 Punch")),
    );
    drums.volume_db = -2.5;
    drums.send_reverb = 0.16;
    let mut pat = DrumPatternClip::default();
    pat.lanes[DrumPadId::Kick.index()].apply_euclidean(4, 16, 0, 122);
    pat.lanes[DrumPadId::Rimshot.index()].apply_euclidean(5, 16, 2, 96);
    pat.lanes[DrumPadId::ClosedHat.index()].apply_euclidean(7, 16, 1, 88);
    pat.lanes[DrumPadId::Perc.index()].apply_euclidean(5, 12, 0, 84); // 12-step polyrhythm!
    let cid = proj.alloc_id();
    drums.clips.push(Clip {
        id: cid,
        name: "Bjorklund Poly".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Pattern(Box::new(pat)),
    });
    proj.tracks.push(drums);

    // 2. Acid 303 Bassline with Filter Automation Sweep
    let id = proj.alloc_id();
    let mut acid = Track::new_instrument(
        id,
        "Acid 303",
        [104, 240, 152],
        InstrumentParams::PolySynth(find_poly_preset("Acid 303 Bass")),
    );
    acid.volume_db = -5.5;
    acid.send_delay = 0.22;
    let pattern_pitches = [38_u8, 38, 50, 38, 41, 38, 45, 48];
    let mut acid_notes = Vec::new();
    for step in 0..64 {
        if step % 3 == 2 {
            continue;
        }
        let nid = proj.alloc_id();
        acid_notes.push(MidiNote {
            id: nid,
            pitch: pattern_pitches[step % pattern_pitches.len()],
            start_beat: step as f64 * 0.25,
            duration_beats: 0.20,
            velocity: if step % 4 == 0 { 0.95 } else { 0.72 },
        });
    }
    let cid = proj.alloc_id();
    acid.clips.push(Clip {
        id: cid,
        name: "Dorian 303".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: acid_notes }),
    });
    if let Some(lane) = acid
        .automation
        .iter_mut()
        .find(|l| l.target == AutomationTarget::FilterCutoff)
    {
        lane.visible = true;
        lane.points = vec![
            AutomationPoint {
                beat: 0.0,
                value: 0.12,
            },
            AutomationPoint {
                beat: 12.0,
                value: 0.75,
            },
            AutomationPoint {
                beat: 16.0,
                value: 0.15,
            },
        ];
    }
    proj.tracks.push(acid);

    // 3. Crystal FM Bell Shimmer Arp
    let id = proj.alloc_id();
    let mut bell = Track::new_instrument(
        id,
        "FM Shimmer Bell",
        [152, 206, 255],
        InstrumentParams::FmPluck(find_fm_preset("Crystal FM Bell")),
    );
    bell.volume_db = -8.0;
    bell.send_reverb = 0.55;
    bell.send_delay = 0.40;
    let seed = generate_progression_notes(
        NoteName::D,
        ScaleKind::Dorian,
        ProgressionPreset::DreamyAmbient,
        4,
        4,
        &mut proj.next_id,
    );
    let bell_notes = arpeggiate_notes(&seed, 0.5, ArpMode::Up, &mut proj.next_id);
    let cid = proj.alloc_id();
    bell.clips.push(Clip {
        id: cid,
        name: "Shimmer Arp".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: bell_notes }),
    });
    proj.tracks.push(bell);

    proj
}

fn build_velvet_strings() -> Project {
    let mut proj = Project {
        name: "Velvet Strings & Harp".to_string(),
        bpm: 96.0,
        root_note: NoteName::C,
        scale: ScaleKind::Major,
        loop_enabled: true,
        loop_start_beat: 0.0,
        loop_end_beat: 16.0,
        send_reverb: StereoReverbParams {
            room_size: 0.85,
            damping: 0.45,
            pre_delay_ms: 20.0,
            width: 0.95,
            shimmer: 0.08,
            mix: 1.0,
        },
        ..Default::default()
    };
    proj.tracks.clear();
    proj.next_id = 1;

    // 1. Concert Harp Arpeggios
    let id = proj.alloc_id();
    let mut harp = Track::new_instrument(
        id,
        "Concert Harp",
        [244, 186, 128],
        InstrumentParams::FmPluck(find_fm_preset("Concert Harp")),
    );
    harp.volume_db = -3.5;
    harp.pan = -0.22;
    harp.send_reverb = 0.45;
    harp.send_delay = 0.20;
    let seed = generate_progression_notes(
        NoteName::C,
        ScaleKind::Major,
        ProgressionPreset::PopAnthem,
        4,
        4,
        &mut proj.next_id,
    );
    let harp_notes = arpeggiate_notes(&seed, 0.25, ArpMode::UpDown, &mut proj.next_id);
    let cid = proj.alloc_id();
    harp.clips.push(Clip {
        id: cid,
        name: "Harp Flow".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: harp_notes }),
    });
    proj.tracks.push(harp);

    // 2. PWM Strings
    let id = proj.alloc_id();
    let mut strings = Track::new_instrument(
        id,
        "PWM Strings",
        [176, 146, 255],
        InstrumentParams::PolySynth(find_poly_preset("PWM Strings")),
    );
    strings.volume_db = -6.5;
    strings.send_reverb = 0.48;
    let str_notes = generate_progression_notes(
        NoteName::C,
        ScaleKind::Major,
        ProgressionPreset::PopAnthem,
        3,
        4,
        &mut proj.next_id,
    );
    let cid = proj.alloc_id();
    strings.clips.push(Clip {
        id: cid,
        name: "String Bed".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: str_notes }),
    });
    proj.tracks.push(strings);

    // 3. Acoustic Guitar Counterline
    let id = proj.alloc_id();
    let mut gtr = Track::new_instrument(
        id,
        "Acoustic Guitar",
        [114, 212, 168],
        InstrumentParams::FmPluck(find_fm_preset("Nylon Acoustic Guitar")),
    );
    gtr.volume_db = -4.5;
    gtr.pan = 0.24;
    gtr.send_reverb = 0.30;
    let g_notes = vec![
        MidiNote {
            id: proj.alloc_id(),
            pitch: 64,
            start_beat: 0.0,
            duration_beats: 1.5,
            velocity: 0.85,
        },
        MidiNote {
            id: proj.alloc_id(),
            pitch: 67,
            start_beat: 2.0,
            duration_beats: 1.5,
            velocity: 0.82,
        },
        MidiNote {
            id: proj.alloc_id(),
            pitch: 71,
            start_beat: 4.0,
            duration_beats: 2.0,
            velocity: 0.88,
        },
        MidiNote {
            id: proj.alloc_id(),
            pitch: 69,
            start_beat: 8.0,
            duration_beats: 2.0,
            velocity: 0.84,
        },
        MidiNote {
            id: proj.alloc_id(),
            pitch: 65,
            start_beat: 12.0,
            duration_beats: 2.5,
            velocity: 0.86,
        },
    ];
    let cid = proj.alloc_id();
    gtr.clips.push(Clip {
        id: cid,
        name: "Guitar Theme".to_string(),
        start_beat: 0.0,
        length_beats: 16.0,
        offset_beats: 0.0,
        loop_clip: true,
        color: None,
        content: ClipContent::Midi(MidiClip { notes: g_notes }),
    });
    proj.tracks.push(gtr);

    proj
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_demo_projects_are_non_empty_and_valid() {
        for demo in DemoKind::ALL {
            let p = build_demo_project(demo);
            assert!(p.bpm >= 60.0 && p.bpm <= 180.0);
            if demo == DemoKind::BlankProject {
                assert!(p.tracks.is_empty());
                assert!(!p.metronome_enabled);
            } else {
                assert!(p.tracks.len() >= 3);
                assert!(p.tracks.iter().all(|t| !t.clips.is_empty()));
            }
        }
    }
}
