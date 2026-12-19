//! Polyrhythmic Euclidean Drum Sequencer (4..32 steps/lane, step probability, swing,
//! kit presets, and per-pad analog drum synth tweaker).

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Sense, Stroke, Ui, Vec2};
use midnight_dsp::synth::{DrumKitParams, DrumPadId, InstrumentParams, NUM_DRUM_PADS};
use midnight_engine::EngineCommand;
use midnight_model::{ClipContent, Project, TrackKind};

use crate::theme::{
    knob, pill_toggle, ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET,
    BG_CARD, BG_DARKEST, BG_ELEVATED, BORDER, TEXT_MUTED, TEXT_PRIMARY,
};

pub struct DrumSeqState {
    pub selected_pad: DrumPadId,
    pub pad_sample_names: HashMap<(usize, DrumPadId), String>,
}

impl Default for DrumSeqState {
    fn default() -> Self {
        Self {
            selected_pad: DrumPadId::Kick,
            pad_sample_names: HashMap::new(),
        }
    }
}

#[derive(Default)]
pub struct DrumSeqActions {
    pub sync_project: bool,
    pub push_undo: Option<Project>,
    pub commands: Vec<EngineCommand>,
    pub load_sample_pad: Option<(usize, DrumPadId)>,
    pub clear_sample_pad: Option<(usize, DrumPadId)>,
}

pub fn show_drum_seq(
    ui: &mut Ui,
    state: &mut DrumSeqState,
    project: &mut Project,
    track_idx: usize,
    clip_id: Option<u64>,
    playhead_beat: f64,
    playing: bool,
) -> DrumSeqActions {
    let mut act = DrumSeqActions::default();

    let Some(track) = project.tracks.get(track_idx) else {
        ui.label("Select a track.");
        return act;
    };

    let clip_idx = clip_id
        .and_then(|id| {
            track
                .clips
                .iter()
                .position(|c| c.id == id && matches!(c.content, ClipContent::Pattern(_)))
        })
        .or_else(|| {
            track
                .clips
                .iter()
                .position(|c| matches!(c.content, ClipContent::Pattern(_)))
        });

    let Some(c_idx) = clip_idx else {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("No Drum Pattern clip on this track.").color(TEXT_MUTED));
            if ui.button("+ Create Drum Pattern Clip").clicked() {
                act.push_undo = Some(project.clone());
                let cid = project.alloc_id();
                if project.tracks[track_idx].clips.is_empty()
                    && !matches!(
                        &project.tracks[track_idx].kind,
                        TrackKind::Instrument(p) if matches!(p.as_ref(), InstrumentParams::DrumKit(_))
                    )
                {
                    project.tracks[track_idx].kind = TrackKind::Instrument(Box::new(
                        InstrumentParams::DrumKit(DrumKitParams::default()),
                    ));
                }
                project.tracks[track_idx].clips.push(midnight_model::Clip {
                    id: cid,
                    name: "Drum Beat".to_string(),
                    start_beat: 0.0,
                    length_beats: 16.0,
                    offset_beats: 0.0,
                    loop_clip: true,
                    color: None,
                    content: ClipContent::Pattern(Box::default()),
                });
                act.sync_project = true;
            }
        });
        return act;
    };

    // Header: Kit preset + Swing + Step Resolution
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new("EUCLIDEAN DRUM SEQUENCER")
                .size(11.0)
                .strong()
                .color(ACCENT_ROSE),
        );
        ui.separator();

        if let TrackKind::Instrument(inst_box) = &mut project.tracks[track_idx].kind {
            if let InstrumentParams::DrumKit(kit) = inst_box.as_mut() {
                egui::ComboBox::from_id_salt("drum_kit_preset")
                    .selected_text("Load Kit Preset...")
                    .show_ui(ui, |ui| {
                        for (name, preset) in DrumKitParams::presets() {
                            if ui.button(name).clicked() {
                                *kit = preset;
                                act.commands.push(EngineCommand::UpdateTrackInstrument {
                                    track_idx,
                                    params: Box::new(InstrumentParams::DrumKit(kit.clone())),
                                });
                            }
                        }
                    });
            }
        }

        let mut clear_all = false;
        if let ClipContent::Pattern(pat) = &mut project.tracks[track_idx].clips[c_idx].content {
            ui.label("Swing:");
            if ui
                .add(
                    egui::DragValue::new(&mut pat.swing)
                        .range(0.0..=0.5)
                        .speed(0.01)
                        .fixed_decimals(2),
                )
                .changed()
            {
                act.sync_project = true;
            }

            ui.label("Grid:");
            egui::ComboBox::from_id_salt("drum_step_res")
                .width(64.0)
                .selected_text(if pat.step_beats < 0.3 { "1/16" } else { "1/8" })
                .show_ui(ui, |ui| {
                    if ui.selectable_label(pat.step_beats < 0.3, "1/16").clicked() {
                        pat.step_beats = 0.25;
                        act.sync_project = true;
                    }
                    if ui.selectable_label(pat.step_beats >= 0.3, "1/8").clicked() {
                        pat.step_beats = 0.5;
                        act.sync_project = true;
                    }
                });

            clear_all = ui.small_button("Clear All").clicked();
        }
        if clear_all {
            act.push_undo = Some(project.clone());
            if let ClipContent::Pattern(pat) = &mut project.tracks[track_idx].clips[c_idx].content {
                for lane in &mut pat.lanes {
                    lane.velocities.fill(0);
                }
            }
            act.sync_project = true;
        }
        ui.label(
            egui::RichText::new("L-Click: Hit/Accent | R-Click: Probability %")
                .size(10.5)
                .color(TEXT_MUTED),
        );
    });

    ui.separator();

    let clip_start = project.tracks[track_idx].clips[c_idx].start_beat;
    let step_now =
        if let ClipContent::Pattern(pat) = &project.tracks[track_idx].clips[c_idx].content {
            if playing && playhead_beat >= clip_start {
                Some(((playhead_beat - clip_start) / pat.step_beats.max(0.05)).floor() as usize)
            } else {
                None
            }
        } else {
            None
        };

    let has_drum_kit = matches!(
        &project.tracks[track_idx].kind,
        TrackKind::Instrument(inst) if matches!(inst.as_ref(), InstrumentParams::DrumKit(_))
    );
    let tweaker_reserve = if has_drum_kit { 96.0 } else { 0.0 };
    let lanes_max_h = (ui.available_height() - tweaker_reserve).max(0.0);

    egui::ScrollArea::vertical()
        .id_salt("drum_seq_lanes")
        .min_scrolled_height(0.0)
        .max_height(lanes_max_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut pad_mutes = [false; NUM_DRUM_PADS];
            if let TrackKind::Instrument(inst) = &project.tracks[track_idx].kind {
                if let InstrumentParams::DrumKit(kit) = inst.as_ref() {
                    for i in 0..NUM_DRUM_PADS {
                        pad_mutes[i] = kit.pads[i].mute;
                    }
                }
            }

            let mut toggle_pad_mute: Option<usize> = None;

            if let ClipContent::Pattern(pat) = &mut project.tracks[track_idx].clips[c_idx].content {
                for (lane_idx, lane) in pat.lanes.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let is_sel = state.selected_pad == lane.pad;
                        let pad_btn = egui::Button::new(
                            egui::RichText::new(format!("{:<10}", lane.pad.name()))
                                .size(11.0)
                                .color(if is_sel { BG_DARKEST } else { TEXT_PRIMARY }),
                        )
                        .fill(if is_sel {
                            ACCENT_CYAN
                        } else {
                            BG_ELEVATED
                        });
                        if ui.add_sized([86.0, 22.0], pad_btn).clicked() {
                            state.selected_pad = lane.pad;
                            act.commands.push(EngineCommand::TriggerDrumPad {
                                track_idx,
                                pad: lane.pad,
                                velocity: 0.9,
                            });
                        }

                        if pill_toggle(ui, "M", pad_mutes[lane_idx], ACCENT_AMBER).clicked() {
                            toggle_pad_mute = Some(lane_idx);
                        }

                        // Polyrhythm steps (4..=32) + Euclidean K / Rot
                        let mut st = lane.steps;
                        if ui
                            .add(
                                egui::DragValue::new(&mut st)
                                    .range(4..=32)
                                    .prefix("N:")
                                    .speed(0.15),
                            )
                            .changed()
                        {
                            lane.set_steps(st);
                            act.sync_project = true;
                        }
                        let mut k = lane.euclidean_k.min(lane.steps);
                        if ui
                            .add(
                                egui::DragValue::new(&mut k)
                                    .range(0..=lane.steps)
                                    .prefix("K:")
                                    .speed(0.15),
                            )
                            .changed()
                        {
                            lane.apply_euclidean(k, lane.steps, lane.euclidean_rot, 108);
                            act.sync_project = true;
                        }
                        let mut rot = lane.euclidean_rot;
                        if ui
                            .add(
                                egui::DragValue::new(&mut rot)
                                    .range(0..=31)
                                    .prefix("R:")
                                    .speed(0.15),
                            )
                            .changed()
                        {
                            lane.apply_euclidean(lane.euclidean_k, lane.steps, rot, 108);
                            act.sync_project = true;
                        }

                        // Step grid buttons
                        let active_step = step_now.map(|s| s % lane.steps.max(1) as usize);
                        for s in 0..lane.steps as usize {
                            let vel = lane.velocities.get(s).copied().unwrap_or(0);
                            let prob = lane.probabilities.get(s).copied().unwrap_or(100);
                            let is_play = active_step == Some(s);
                            let beat_group = (s / 4) % 2 == 0;

                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(20.0, 22.0), Sense::click());
                            let fill = if vel >= 115 {
                                ACCENT_ROSE
                            } else if vel > 0 {
                                ACCENT_CYAN
                            } else if beat_group {
                                BG_CARD
                            } else {
                                BG_DARKEST
                            };
                            ui.painter().rect_filled(rect, CornerRadius::same(3), fill);

                            // Probability mini bar at bottom
                            if vel > 0 && prob < 100 {
                                let pw = rect.width() * (prob as f32 / 100.0);
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(
                                        egui::Pos2::new(rect.left(), rect.bottom() - 3.0),
                                        Vec2::new(pw, 3.0),
                                    ),
                                    CornerRadius::same(1),
                                    ACCENT_AMBER,
                                );
                            }

                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(3),
                                Stroke::new(
                                    if is_play { 1.8 } else { 0.8_f32 },
                                    if is_play { Color32::WHITE } else { BORDER },
                                ),
                                egui::StrokeKind::Inside,
                            );

                            if resp.clicked() {
                                let next_v = if vel == 0 {
                                    100
                                } else if vel < 115 {
                                    125
                                } else {
                                    0
                                };
                                lane.velocities[s] = next_v;
                                act.sync_project = true;
                            } else if resp.secondary_clicked() {
                                let next_p = match prob {
                                    100 => 75,
                                    75 => 50,
                                    50 => 25,
                                    _ => 100,
                                };
                                lane.probabilities[s] = next_p;
                                act.sync_project = true;
                            }
                        }
                    });
                }
            }

            if let Some(m_idx) = toggle_pad_mute {
                if let TrackKind::Instrument(inst_box) = &mut project.tracks[track_idx].kind {
                    if let InstrumentParams::DrumKit(kit) = inst_box.as_mut() {
                        kit.pads[m_idx].mute = !kit.pads[m_idx].mute;
                        act.commands.push(EngineCommand::UpdateTrackInstrument {
                            track_idx,
                            params: Box::new(InstrumentParams::DrumKit(kit.clone())),
                        });
                    }
                }
            }
        });

    // Selected Pad Drum Synth Tweaker
    if let TrackKind::Instrument(inst_box) = &mut project.tracks[track_idx].kind {
        if let InstrumentParams::DrumKit(kit) = inst_box.as_mut() {
            ui.separator();
            let pad_idx = state.selected_pad.index();
            let p = &mut kit.pads[pad_idx];
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} Synth:", state.selected_pad.name()))
                        .strong()
                        .color(ACCENT_EMERALD),
                );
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
                changed |= knob(ui, "Tone", &mut p.tone, 0.0..=1.0, 0.55, ACCENT_AMBER, "");
                changed |= knob(ui, "Drive", &mut p.drive, 0.0..=1.0, 0.2, ACCENT_ROSE, "");
                changed |= knob(ui, "Pan", &mut p.pan, -1.0..=1.0, 0.0, ACCENT_CYAN, "");
                changed |= knob(ui, "Gain", &mut p.gain, 0.0..=1.5, 0.9, ACCENT_EMERALD, "");
                ui.separator();
                if ui
                    .small_button("📂 WAV")
                    .on_hover_text("Load custom one-shot WAV onto this drum pad")
                    .clicked()
                {
                    act.load_sample_pad = Some((track_idx, state.selected_pad));
                }
                if let Some(sname) = state.pad_sample_names.get(&(track_idx, state.selected_pad)) {
                    ui.label(egui::RichText::new(sname).size(10.0).color(ACCENT_EMERALD));
                    if ui
                        .small_button("✕")
                        .on_hover_text("Clear custom sample (revert to pure-Rust synth)")
                        .clicked()
                    {
                        act.clear_sample_pad = Some((track_idx, state.selected_pad));
                    }
                }
            });
            if changed {
                act.commands.push(EngineCommand::UpdateTrackInstrument {
                    track_idx,
                    params: Box::new(InstrumentParams::DrumKit(kit.clone())),
                });
            }
        }
    }

    act
}
