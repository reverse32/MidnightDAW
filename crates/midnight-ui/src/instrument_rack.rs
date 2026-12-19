//! Built-in Instrument Rack editor for PolySynth, FM / Karplus-Strong Hybrid, and DrumKit,
//! featuring live vector ADSR envelope curves and a Karplus string pluck-position visualizer.

use egui::{Color32, CornerRadius, Pos2, Sense, Stroke, Ui, Vec2};
use midnight_dsp::envelope::AdsrParams;
use midnight_dsp::filter::FilterMode;
use midnight_dsp::osc::Waveform;
use midnight_dsp::synth::{
    AcidBassParams, AcousticKeysParams, DrawbarOrganParams, DrumKitParams, DrumPadId, FmAlgorithm,
    FmPluckParams, HybridMode, InstrumentKind, InstrumentParams, KeysModel, PlaygroundLfoShape,
    PolySynthParams,
};
use midnight_engine::EngineCommand;
use midnight_model::{Project, TrackKind};

use crate::theme::{
    instrument_accent, knob, pill_toggle, section_card, ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD,
    ACCENT_GOLD, ACCENT_ORANGE, ACCENT_ROSE, ACCENT_TEAL, ACCENT_VIOLET, BG_DARKEST, BG_ELEVATED,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub struct InstrumentRackState {
    pub selected_op: usize,
    pub selected_drum_pad: DrumPadId,
}

impl Default for InstrumentRackState {
    fn default() -> Self {
        Self {
            selected_op: 0,
            selected_drum_pad: DrumPadId::Kick,
        }
    }
}

#[derive(Default)]
pub struct InstrumentRackActions {
    pub sync_project: bool,
    pub push_undo: Option<Project>,
    pub commands: Vec<EngineCommand>,
    pub open_playground_with: Option<InstrumentParams>,
}

pub fn show_instrument_rack(
    ui: &mut Ui,
    state: &mut InstrumentRackState,
    project: &mut Project,
    track_idx: usize,
) -> InstrumentRackActions {
    let mut act = InstrumentRackActions::default();
    let Some(track) = project.tracks.get(track_idx) else {
        ui.label(
            egui::RichText::new(
                "No track selected — add a track in the Arrangement timeline above.",
            )
            .color(TEXT_MUTED),
        );
        return act;
    };
    if !matches!(track.kind, TrackKind::Instrument(_)) {
        ui.label(
            egui::RichText::new("Selected track is an Audio track (no software instrument).")
                .color(TEXT_MUTED),
        );
        return act;
    }

    // Instrument Type Switcher Header (all 7 built-in instruments)
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!("INSTRUMENT — {}", project.tracks[track_idx].name))
                .size(11.0)
                .strong()
                .color(ACCENT_CYAN),
        );
        ui.separator();

        let current_kind = match &project.tracks[track_idx].kind {
            TrackKind::Instrument(p) => p.kind(),
            TrackKind::Audio => InstrumentKind::PolySynth,
        };
        for kind in InstrumentKind::ALL {
            let active = current_kind == kind;
            if pill_toggle(ui, kind.short_name(), active, instrument_accent(kind)).clicked()
                && !active
            {
                act.push_undo = Some(project.clone());
                project.tracks[track_idx].kind =
                    TrackKind::Instrument(Box::new(kind.default_params()));
                project.tracks[track_idx].frozen_asset_id = None;
                act.sync_project = true;
            }
        }
        ui.separator();
        if pill_toggle(ui, "Open in Playground ↗", false, ACCENT_CYAN).clicked() {
            if let TrackKind::Instrument(p) = &project.tracks[track_idx].kind {
                act.open_playground_with = Some(p.as_ref().clone());
            }
        }
    });

    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt("inst_rack_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut updated_params: Option<InstrumentParams> = None;

            if let TrackKind::Instrument(inst_box) = &mut project.tracks[track_idx].kind {
                match inst_box.as_mut() {
                    InstrumentParams::PolySynth(p) => {
                        let mut changed = false;

                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("poly_preset_combo")
                                .selected_text("Choose Patch (16)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in PolySynthParams::presets() {
                                        if ui.button(name).clicked() {
                                            *p = preset;
                                            changed = true;
                                        }
                                    }
                                });
                            ui.separator();
                            changed |= knob(
                                ui,
                                "Gain",
                                &mut p.master_gain_db,
                                -24.0..=6.0,
                                -6.0,
                                ACCENT_EMERALD,
                                "dB",
                            );
                            changed |= knob(
                                ui,
                                "Width",
                                &mut p.stereo_width,
                                0.0..=2.0,
                                1.0,
                                ACCENT_CYAN,
                                "",
                            );
                            changed |= knob(
                                ui,
                                "Glide",
                                &mut p.glide_s,
                                0.0..=0.5,
                                0.0,
                                ACCENT_VIOLET,
                                "s",
                            );
                        });

                        ui.horizontal_top(|ui| {
                            // OSC A Card
                            section_card(ui, "OSC A", ACCENT_CYAN, |ui| {
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("osc_a_wf")
                                        .width(96.0)
                                        .selected_text(p.osc_a_wave.name())
                                        .show_ui(ui, |ui| {
                                            for wf in Waveform::ALL {
                                                changed |= ui
                                                    .selectable_value(
                                                        &mut p.osc_a_wave,
                                                        wf,
                                                        wf.name(),
                                                    )
                                                    .changed();
                                            }
                                        });
                                    let mut oct = p.osc_a_octave as i32;
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut oct)
                                                .range(-2..=2)
                                                .prefix("Oct:"),
                                        )
                                        .changed()
                                    {
                                        p.osc_a_octave = oct as i8;
                                        changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Level",
                                        &mut p.osc_a_level,
                                        0.0..=1.0,
                                        0.75,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Detune",
                                        &mut p.osc_a_detune_cents,
                                        -50.0..=50.0,
                                        0.0,
                                        ACCENT_CYAN,
                                        "c",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Unison",
                                        &mut p.osc_a_unison,
                                        0.0..=1.0,
                                        0.35,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "PW",
                                        &mut p.osc_a_pw,
                                        0.1..=0.9,
                                        0.5,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                });
                            });

                            // OSC B + Sub Card
                            section_card(ui, "OSC B & SUB", ACCENT_VIOLET, |ui| {
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("osc_b_wf")
                                        .width(96.0)
                                        .selected_text(p.osc_b_wave.name())
                                        .show_ui(ui, |ui| {
                                            for wf in Waveform::ALL {
                                                changed |= ui
                                                    .selectable_value(
                                                        &mut p.osc_b_wave,
                                                        wf,
                                                        wf.name(),
                                                    )
                                                    .changed();
                                            }
                                        });
                                    let mut oct = p.osc_b_octave as i32;
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut oct)
                                                .range(-2..=2)
                                                .prefix("Oct:"),
                                        )
                                        .changed()
                                    {
                                        p.osc_b_octave = oct as i8;
                                        changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Level",
                                        &mut p.osc_b_level,
                                        0.0..=1.0,
                                        0.45,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Detune",
                                        &mut p.osc_b_detune_cents,
                                        -50.0..=50.0,
                                        7.0,
                                        ACCENT_VIOLET,
                                        "c",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Sub",
                                        &mut p.sub_level,
                                        0.0..=1.0,
                                        0.2,
                                        ACCENT_EMERALD,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Noise",
                                        &mut p.noise_level,
                                        0.0..=0.5,
                                        0.0,
                                        TEXT_MUTED,
                                        "",
                                    );
                                });
                            });

                            // ZDF Filter Card
                            section_card(ui, "ZDF FILTER", ACCENT_AMBER, |ui| {
                                egui::ComboBox::from_id_salt("poly_flt_mode")
                                    .width(105.0)
                                    .selected_text(p.filter_mode.name())
                                    .show_ui(ui, |ui| {
                                        for fm in FilterMode::ALL {
                                            changed |= ui
                                                .selectable_value(&mut p.filter_mode, fm, fm.name())
                                                .changed();
                                        }
                                    });
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Cutoff",
                                        &mut p.cutoff_hz,
                                        30.0..=18_000.0,
                                        4500.0,
                                        ACCENT_AMBER,
                                        "Hz",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Res",
                                        &mut p.resonance,
                                        0.0..=0.95,
                                        0.22,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Drive",
                                        &mut p.filter_drive,
                                        0.0..=1.0,
                                        0.15,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "EnvAmt",
                                        &mut p.filter_env_amount,
                                        -1.0..=1.0,
                                        0.35,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                });
                            });
                        });

                        ui.horizontal_top(|ui| {
                            // Amp ADSR + live preview curve
                            section_card(ui, "AMP ENVELOPE", ACCENT_EMERALD, |ui| {
                                draw_adsr_preview(ui, &p.amp_env, ACCENT_EMERALD);
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Attack",
                                        &mut p.amp_env.attack_s,
                                        0.001..=2.0,
                                        0.005,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Decay",
                                        &mut p.amp_env.decay_s,
                                        0.01..=2.5,
                                        0.25,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Sustain",
                                        &mut p.amp_env.sustain,
                                        0.0..=1.0,
                                        0.75,
                                        ACCENT_EMERALD,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Release",
                                        &mut p.amp_env.release_s,
                                        0.01..=3.0,
                                        0.22,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                });
                            });

                            // Filter ADSR + LFO
                            section_card(ui, "FILTER ENV & LFO", ACCENT_ROSE, |ui| {
                                draw_adsr_preview(ui, &p.filter_env, ACCENT_ROSE);
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "F.Att",
                                        &mut p.filter_env.attack_s,
                                        0.001..=2.0,
                                        0.008,
                                        ACCENT_ROSE,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "F.Dec",
                                        &mut p.filter_env.decay_s,
                                        0.01..=2.5,
                                        0.35,
                                        ACCENT_ROSE,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "LFO Hz",
                                        &mut p.lfo_rate_hz,
                                        0.1..=20.0,
                                        3.5,
                                        ACCENT_VIOLET,
                                        "Hz",
                                    );
                                    changed |= knob(
                                        ui,
                                        "LFO->Cut",
                                        &mut p.lfo_to_filter,
                                        0.0..=1.0,
                                        0.0,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "LFO->Pit",
                                        &mut p.lfo_to_pitch_cents,
                                        0.0..=50.0,
                                        0.0,
                                        ACCENT_VIOLET,
                                        "c",
                                    );
                                });
                            });
                        });

                        if changed {
                            updated_params = Some(InstrumentParams::PolySynth(p.clone()));
                        }
                    }

                    InstrumentParams::FmPluck(p) => {
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("fm_preset_combo")
                                .selected_text("Choose Patch (8)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in FmPluckParams::presets() {
                                        if ui.button(name).clicked() {
                                            *p = preset;
                                            changed = true;
                                        }
                                    }
                                });

                            ui.separator();
                            if pill_toggle(
                                ui,
                                "4-Op FM",
                                p.mode == HybridMode::Fm4Op,
                                ACCENT_VIOLET,
                            )
                            .clicked()
                            {
                                p.mode = HybridMode::Fm4Op;
                                changed = true;
                            }
                            if pill_toggle(
                                ui,
                                "Karplus String",
                                p.mode == HybridMode::KarplusPluck,
                                ACCENT_EMERALD,
                            )
                            .clicked()
                            {
                                p.mode = HybridMode::KarplusPluck;
                                changed = true;
                            }
                            changed |= knob(
                                ui,
                                "Spread",
                                &mut p.stereo_spread,
                                0.0..=1.0,
                                0.35,
                                ACCENT_CYAN,
                                "",
                            );
                            changed |= knob(
                                ui,
                                "Gain",
                                &mut p.master_gain_db,
                                -24.0..=6.0,
                                -6.0,
                                ACCENT_EMERALD,
                                "dB",
                            );
                        });

                        match p.mode {
                            HybridMode::Fm4Op => {
                                ui.horizontal(|ui| {
                                    ui.label("Algorithm:");
                                    egui::ComboBox::from_id_salt("fm_alg_combo")
                                        .selected_text(p.algorithm.name())
                                        .show_ui(ui, |ui| {
                                            for alg in FmAlgorithm::ALL {
                                                changed |= ui
                                                    .selectable_value(
                                                        &mut p.algorithm,
                                                        alg,
                                                        alg.name(),
                                                    )
                                                    .changed();
                                            }
                                        });
                                    changed |= knob(
                                        ui,
                                        "Op4 FB",
                                        &mut p.op4_feedback,
                                        0.0..=1.0,
                                        0.12,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                });
                                ui.horizontal(|ui| {
                                    for op_i in 0..4 {
                                        let is_sel = state.selected_op == op_i;
                                        if pill_toggle(
                                            ui,
                                            &format!("Op {}", op_i + 1),
                                            is_sel,
                                            ACCENT_VIOLET,
                                        )
                                        .clicked()
                                        {
                                            state.selected_op = op_i;
                                        }
                                    }
                                });
                                let op = &mut p.ops[state.selected_op.min(3)];
                                section_card(
                                    ui,
                                    &format!("OPERATOR {}", state.selected_op + 1),
                                    ACCENT_VIOLET,
                                    |ui| {
                                        ui.horizontal(|ui| {
                                            changed |= knob(
                                                ui,
                                                "Ratio",
                                                &mut op.ratio,
                                                0.25..=16.0,
                                                1.0,
                                                ACCENT_CYAN,
                                                "x",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Level",
                                                &mut op.level,
                                                0.0..=1.0,
                                                0.85,
                                                ACCENT_EMERALD,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "ModIdx",
                                                &mut op.mod_index,
                                                0.0..=4.0,
                                                1.2,
                                                ACCENT_VIOLET,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Attack",
                                                &mut op.env.attack_s,
                                                0.001..=1.0,
                                                0.002,
                                                ACCENT_AMBER,
                                                "s",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Decay",
                                                &mut op.env.decay_s,
                                                0.02..=3.0,
                                                0.45,
                                                ACCENT_AMBER,
                                                "s",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Sustain",
                                                &mut op.env.sustain,
                                                0.0..=1.0,
                                                0.2,
                                                ACCENT_AMBER,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Release",
                                                &mut op.env.release_s,
                                                0.02..=3.0,
                                                0.3,
                                                ACCENT_AMBER,
                                                "s",
                                            );
                                        });
                                    },
                                );
                            }
                            HybridMode::KarplusPluck => {
                                section_card(
                                    ui,
                                    "KARPLUS-STRONG PHYSICAL STRING MODEL",
                                    ACCENT_EMERALD,
                                    |ui| {
                                        draw_string_pluck_preview(ui, p.karplus.pluck_position);
                                        ui.horizontal(|ui| {
                                            changed |= knob(
                                                ui,
                                                "PluckPos",
                                                &mut p.karplus.pluck_position,
                                                0.05..=0.5,
                                                0.24,
                                                ACCENT_CYAN,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Bright",
                                                &mut p.karplus.brightness,
                                                0.05..=0.99,
                                                0.72,
                                                ACCENT_AMBER,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "Decay",
                                                &mut p.karplus.decay,
                                                0.80..=0.999,
                                                0.992,
                                                ACCENT_EMERALD,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "PickHard",
                                                &mut p.karplus.pick_hardness,
                                                0.1..=1.0,
                                                0.65,
                                                ACCENT_ROSE,
                                                "",
                                            );
                                            changed |= knob(
                                                ui,
                                                "BodyRes",
                                                &mut p.karplus.body_resonance,
                                                0.0..=1.0,
                                                0.30,
                                                ACCENT_VIOLET,
                                                "",
                                            );
                                        });
                                    },
                                );
                            }
                        }

                        if changed {
                            updated_params = Some(InstrumentParams::FmPluck(p.clone()));
                        }
                    }

                    InstrumentParams::DrumKit(kit) => {
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Kit Preset:");
                            egui::ComboBox::from_id_salt("rack_drum_preset")
                                .selected_text("Choose Kit (3)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in DrumKitParams::presets() {
                                        if ui.button(name).clicked() {
                                            *kit = preset;
                                            changed = true;
                                        }
                                    }
                                });
                            changed |= knob(
                                ui,
                                "Master",
                                &mut kit.master_gain_db,
                                -18.0..=6.0,
                                -3.0,
                                ACCENT_EMERALD,
                                "dB",
                            );
                        });

                        ui.horizontal_wrapped(|ui| {
                            for pad in DrumPadId::ALL {
                                let sel = state.selected_drum_pad == pad;
                                let btn = egui::Button::new(
                                    egui::RichText::new(pad.name()).color(if sel {
                                        BG_DARKEST
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                                )
                                .fill(if sel {
                                    ACCENT_ROSE
                                } else {
                                    BG_ELEVATED
                                });
                                if ui.add_sized([92.0, 34.0], btn).clicked() {
                                    state.selected_drum_pad = pad;
                                    act.commands.push(EngineCommand::TriggerDrumPad {
                                        track_idx,
                                        pad,
                                        velocity: 0.9,
                                    });
                                }
                            }
                        });

                        let p = &mut kit.pads[state.selected_drum_pad.index()];
                        section_card(
                            ui,
                            &format!("PAD: {}", state.selected_drum_pad.name()),
                            ACCENT_ROSE,
                            |ui| {
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Tune",
                                        &mut p.tune_semitones,
                                        -12.0..=12.0,
                                        0.0,
                                        ACCENT_CYAN,
                                        "st",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Decay",
                                        &mut p.decay,
                                        0.05..=1.0,
                                        0.5,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Tone",
                                        &mut p.tone,
                                        0.0..=1.0,
                                        0.55,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Drive",
                                        &mut p.drive,
                                        0.0..=1.0,
                                        0.2,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Pan",
                                        &mut p.pan,
                                        -1.0..=1.0,
                                        0.0,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Gain",
                                        &mut p.gain,
                                        0.0..=1.5,
                                        0.9,
                                        ACCENT_EMERALD,
                                        "",
                                    );
                                });
                            },
                        );

                        if changed {
                            updated_params = Some(InstrumentParams::DrumKit(kit.clone()));
                        }
                    }

                    InstrumentParams::PlaygroundSynth(pg) => {
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("rack_pg_preset_combo")
                                .selected_text("Choose Patch (18)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in
                                        midnight_dsp::synth::PlaygroundSynthParams::presets()
                                    {
                                        if ui.button(name).clicked() {
                                            *pg = preset;
                                            changed = true;
                                        }
                                    }
                                });
                            ui.separator();
                            if pill_toggle(ui, "Open Midnight Synth Tab ↗", false, ACCENT_CYAN)
                                .clicked()
                            {
                                act.open_playground_with =
                                    Some(InstrumentParams::PlaygroundSynth(*pg));
                            }
                        });

                        ui.horizontal_top(|ui| {
                            section_card(ui, "OSCILLATORS & PITCH", ACCENT_CYAN, |ui| {
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Sq Amp",
                                        &mut pg.square_amp,
                                        0.0..=1.0,
                                        1.0,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Sq Width",
                                        &mut pg.square_width,
                                        -1.0..=1.0,
                                        0.0,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Saw Amp",
                                        &mut pg.saw_amp,
                                        0.0..=1.0,
                                        0.0,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Noise",
                                        &mut pg.noise_amp,
                                        0.0..=1.0,
                                        0.0,
                                        TEXT_MUTED,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Glide",
                                        &mut pg.glide_s,
                                        0.0..=5.0,
                                        0.0,
                                        ACCENT_VIOLET,
                                        "s",
                                    );
                                });
                            });
                            section_card(ui, "FILTER, DRIVE & FX", ACCENT_AMBER, |ui| {
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("rack_pg_filter_mode")
                                        .width(86.0)
                                        .selected_text(pg.filter_mode.name())
                                        .show_ui(ui, |ui| {
                                            for m in FilterMode::ALL {
                                                changed |= ui
                                                    .selectable_value(
                                                        &mut pg.filter_mode,
                                                        m,
                                                        m.name(),
                                                    )
                                                    .changed();
                                            }
                                        });
                                    changed |= knob(
                                        ui,
                                        "Cutoff",
                                        &mut pg.filter_freq_hz,
                                        20.0..=20_000.0,
                                        3000.0,
                                        ACCENT_AMBER,
                                        "Hz",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Res",
                                        &mut pg.filter_resonance,
                                        0.0..=1.0,
                                        0.2,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Drive",
                                        &mut pg.filter_drive,
                                        0.0..=1.0,
                                        0.18,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Chorus",
                                        &mut pg.chorus_mix,
                                        0.0..=1.0,
                                        0.0,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Delay",
                                        &mut pg.delay_mix,
                                        0.0..=1.0,
                                        0.0,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    egui::ComboBox::from_id_salt("rack_pg_lfo_shape")
                                        .width(86.0)
                                        .selected_text(pg.lfo_shape.name())
                                        .show_ui(ui, |ui| {
                                            for sh in PlaygroundLfoShape::ALL {
                                                changed |= ui
                                                    .selectable_value(
                                                        &mut pg.lfo_shape,
                                                        sh,
                                                        sh.name(),
                                                    )
                                                    .changed();
                                            }
                                        });
                                });
                            });
                            section_card(ui, "AMP ENVELOPE", ACCENT_EMERALD, |ui| {
                                draw_adsr_preview(ui, &pg.amp_env, ACCENT_EMERALD);
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Attack",
                                        &mut pg.amp_env.attack_s,
                                        0.0..=5.0,
                                        0.03,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Decay",
                                        &mut pg.amp_env.decay_s,
                                        0.001..=5.0,
                                        0.2,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Sustain",
                                        &mut pg.amp_env.sustain,
                                        0.0..=1.0,
                                        0.5,
                                        ACCENT_EMERALD,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Release",
                                        &mut pg.amp_env.release_s,
                                        0.001..=20.0,
                                        0.3,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                });
                            });
                        });

                        if changed {
                            updated_params = Some(InstrumentParams::PlaygroundSynth(*pg));
                        }
                    }

                    InstrumentParams::DrawbarOrgan(o) => {
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("rack_organ_preset")
                                .selected_text("Choose Organ Patch (8)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in DrawbarOrganParams::presets() {
                                        if ui.button(name).clicked() {
                                            *o = preset;
                                            changed = true;
                                        }
                                    }
                                });
                        });
                        ui.horizontal_top(|ui| {
                            section_card(ui, "9 DRAWBARS", ACCENT_ORANGE, |ui| {
                                ui.horizontal(|ui| {
                                    for (i, bar) in o.drawbars.iter_mut().enumerate() {
                                        ui.vertical(|ui| {
                                            ui.set_width(30.0);
                                            let sl = egui::Slider::new(bar, 0.0..=1.0)
                                                .vertical()
                                                .show_value(false);
                                            changed |= ui.add_sized([22.0, 74.0], sl).changed();
                                            ui.label(
                                                egui::RichText::new(
                                                    DrawbarOrganParams::drawbar_label(i),
                                                )
                                                .size(9.0)
                                                .monospace()
                                                .color(TEXT_MUTED),
                                            );
                                        });
                                    }
                                });
                            });
                            section_card(ui, "PERCUSSION & ROTARY", ACCENT_AMBER, |ui| {
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Click",
                                        &mut o.key_click,
                                        0.0..=1.0,
                                        0.32,
                                        ACCENT_ORANGE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Perc",
                                        &mut o.percussion_level,
                                        0.0..=1.0,
                                        0.35,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Drive",
                                        &mut o.drive,
                                        0.0..=1.0,
                                        0.22,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Vibrato",
                                        &mut o.vibrato_depth,
                                        0.0..=1.0,
                                        0.20,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Rotary",
                                        &mut o.rotary_mix,
                                        0.0..=1.0,
                                        0.55,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Tone",
                                        &mut o.tone_hz,
                                        400.0..=12_000.0,
                                        6200.0,
                                        ACCENT_AMBER,
                                        "Hz",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Gain",
                                        &mut o.master_gain_db,
                                        -24.0..=6.0,
                                        -6.0,
                                        ACCENT_EMERALD,
                                        "dB",
                                    );
                                    if pill_toggle(
                                        ui,
                                        if o.rotary_fast { "FAST" } else { "SLOW" },
                                        o.rotary_fast,
                                        ACCENT_CYAN,
                                    )
                                    .clicked()
                                    {
                                        o.rotary_fast = !o.rotary_fast;
                                        changed = true;
                                    }
                                });
                            });
                        });
                        if changed {
                            updated_params = Some(InstrumentParams::DrawbarOrgan(o.clone()));
                        }
                    }

                    InstrumentParams::AcidBass(b) => {
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("rack_bass_preset")
                                .selected_text("Choose Bass Patch (8)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in AcidBassParams::presets() {
                                        if ui.button(name).clicked() {
                                            *b = preset;
                                            changed = true;
                                        }
                                    }
                                });
                        });
                        ui.horizontal_top(|ui| {
                            section_card(ui, "OSC & SUB", ACCENT_GOLD, |ui| {
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("rack_bass_wf")
                                        .width(84.0)
                                        .selected_text(b.osc_wave.name())
                                        .show_ui(ui, |ui| {
                                            for wf in Waveform::ALL {
                                                changed |= ui
                                                    .selectable_value(
                                                        &mut b.osc_wave,
                                                        wf,
                                                        wf.name(),
                                                    )
                                                    .changed();
                                            }
                                        });
                                    changed |= knob(
                                        ui,
                                        "Osc1",
                                        &mut b.osc_level,
                                        0.0..=1.0,
                                        0.85,
                                        ACCENT_GOLD,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Osc2",
                                        &mut b.osc2_level,
                                        0.0..=1.0,
                                        0.25,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Detune",
                                        &mut b.osc2_detune_cents,
                                        -40.0..=40.0,
                                        8.0,
                                        ACCENT_CYAN,
                                        "c",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Sub",
                                        &mut b.sub_level,
                                        0.0..=1.0,
                                        0.55,
                                        ACCENT_EMERALD,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Glide",
                                        &mut b.glide_s,
                                        0.0..=0.4,
                                        0.045,
                                        ACCENT_VIOLET,
                                        "s",
                                    );
                                });
                            });
                            section_card(ui, "24DB ACID FILTER", ACCENT_ROSE, |ui| {
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Cutoff",
                                        &mut b.cutoff_hz,
                                        40.0..=12_000.0,
                                        520.0,
                                        ACCENT_GOLD,
                                        "Hz",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Res",
                                        &mut b.resonance,
                                        0.0..=0.95,
                                        0.58,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "EnvAmt",
                                        &mut b.env_depth,
                                        0.0..=1.0,
                                        0.72,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "F.Dec",
                                        &mut b.filter_decay_s,
                                        0.03..=1.5,
                                        0.24,
                                        ACCENT_CYAN,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Accent",
                                        &mut b.accent,
                                        0.0..=1.0,
                                        0.45,
                                        ACCENT_ORANGE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Drive",
                                        &mut b.drive,
                                        0.0..=1.0,
                                        0.36,
                                        ACCENT_ROSE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Gain",
                                        &mut b.master_gain_db,
                                        -24.0..=6.0,
                                        -5.0,
                                        ACCENT_EMERALD,
                                        "dB",
                                    );
                                });
                            });
                        });
                        if changed {
                            updated_params = Some(InstrumentParams::AcidBass(b.clone()));
                        }
                    }

                    InstrumentParams::AcousticKeys(k) => {
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Preset:");
                            egui::ComboBox::from_id_salt("rack_keys_preset")
                                .selected_text("Choose Keys Patch (8)...")
                                .show_ui(ui, |ui| {
                                    for (name, preset) in AcousticKeysParams::presets() {
                                        if ui.button(name).clicked() {
                                            *k = preset;
                                            changed = true;
                                        }
                                    }
                                });
                            ui.separator();
                            for model in KeysModel::ALL {
                                if pill_toggle(ui, model.name(), k.model == model, ACCENT_TEAL)
                                    .clicked()
                                {
                                    k.model = model;
                                    changed = true;
                                }
                            }
                        });
                        ui.horizontal_top(|ui| {
                            section_card(ui, "HAMMER & BODY", ACCENT_TEAL, |ui| {
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Bright",
                                        &mut k.brightness,
                                        0.0..=1.0,
                                        0.65,
                                        ACCENT_AMBER,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Hammer",
                                        &mut k.hammer_noise,
                                        0.0..=1.0,
                                        0.22,
                                        ACCENT_ORANGE,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Inharm",
                                        &mut k.inharmonicity,
                                        0.0..=1.0,
                                        0.18,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Decay",
                                        &mut k.decay_s,
                                        0.15..=4.0,
                                        1.85,
                                        ACCENT_TEAL,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Release",
                                        &mut k.release_s,
                                        0.05..=2.0,
                                        0.32,
                                        ACCENT_EMERALD,
                                        "s",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Tone",
                                        &mut k.tone_hz,
                                        800.0..=14_000.0,
                                        7200.0,
                                        ACCENT_CYAN,
                                        "Hz",
                                    );
                                });
                            });
                            section_card(ui, "TREMOLO & ROOM", ACCENT_VIOLET, |ui| {
                                ui.horizontal(|ui| {
                                    changed |= knob(
                                        ui,
                                        "Trem Hz",
                                        &mut k.tremolo_rate_hz,
                                        0.2..=12.0,
                                        3.6,
                                        ACCENT_VIOLET,
                                        "Hz",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Trem %",
                                        &mut k.tremolo_depth,
                                        0.0..=1.0,
                                        0.0,
                                        ACCENT_VIOLET,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Room",
                                        &mut k.room_mix,
                                        0.0..=0.85,
                                        0.24,
                                        ACCENT_CYAN,
                                        "",
                                    );
                                    changed |= knob(
                                        ui,
                                        "Gain",
                                        &mut k.master_gain_db,
                                        -24.0..=6.0,
                                        -4.5,
                                        ACCENT_EMERALD,
                                        "dB",
                                    );
                                });
                            });
                        });
                        if changed {
                            updated_params = Some(InstrumentParams::AcousticKeys(k.clone()));
                        }
                    }
                }
            }

            if let Some(params) = updated_params {
                act.commands.push(EngineCommand::UpdateTrackInstrument {
                    track_idx,
                    params: Box::new(params),
                });
            }
        });

    act
}

// section_card is now provided by crate::theme::section_card

fn draw_adsr_preview(ui: &mut Ui, env: &AdsrParams, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(220.0, 42.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), BG_DARKEST);

    let total = (env.attack_s + env.decay_s + 0.35 + env.release_s).max(0.2);
    let ax = rect.left() + (env.attack_s / total) * rect.width();
    let dx = ax + (env.decay_s / total) * rect.width();
    let sx = dx + (0.35 / total) * rect.width();
    let rx = (sx + (env.release_s / total) * rect.width()).min(rect.right());

    let top = rect.top() + 5.0;
    let bot = rect.bottom() - 4.0;
    let sus_y = bot - env.sustain.clamp(0.0, 1.0) * (bot - top);

    let pts = vec![
        Pos2::new(rect.left(), bot),
        Pos2::new(ax, top),
        Pos2::new(dx, sus_y),
        Pos2::new(sx, sus_y),
        Pos2::new(rx, bot),
    ];
    p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, color)));
}

fn draw_string_pluck_preview(ui: &mut Ui, pluck_pos: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(300.0, 34.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), BG_DARKEST);

    let cy = rect.center().y;
    let px = rect.left() + pluck_pos.clamp(0.05, 0.5) * 1.8 * (rect.width() - 20.0) + 10.0;
    let pts = vec![
        Pos2::new(rect.left() + 8.0, cy),
        Pos2::new(px, rect.top() + 6.0),
        Pos2::new(rect.right() - 8.0, cy),
    ];
    p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, ACCENT_EMERALD)));
    p.circle_filled(Pos2::new(px, rect.top() + 6.0), 4.0, ACCENT_CYAN);
}
