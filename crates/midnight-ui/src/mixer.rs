//! Studio Mixer Console (track strips + Reverb/Delay Send buses + Master Bus)
//! and interactive FX Rack featuring a real-time 4-band Parametric EQ response graph.

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use midnight_dsp::fx::{
    CompressorParams, DelaySyncMode, EffectParams, EffectSlotParams, EqBandKind, ParametricEq,
    ParametricEqParams, PingPongDelayParams, SaturationMode, SaturatorParams, StereoChorusParams,
    StereoPhaserParams, StereoReverbParams, TapeLoFiParams,
};
use midnight_engine::EngineCommand;
use midnight_model::{MasteringPreset, Project};

use crate::theme::{
    color_from_rgb, knob, pill_toggle, stereo_meter_bar, vertical_fader, ACCENT_AMBER, ACCENT_CYAN,
    ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET, BG_CARD, BG_DARKEST, BG_ELEVATED, BORDER,
    TEXT_MUTED, TEXT_PRIMARY,
};

#[derive(Default)]
pub struct MixerState {
    pub inspect_master: bool,
    pub selected_fx_idx: usize,
    pub last_mastering_preset: Option<MasteringPreset>,
    eq_pts: Vec<Pos2>,
}

#[derive(Default)]
pub struct MixerActions {
    pub sync_project: bool,
    pub push_undo: Option<Project>,
    pub commands: Vec<EngineCommand>,
    pub freeze_track: Option<usize>,
    pub unfreeze_track: Option<usize>,
}

#[allow(clippy::too_many_arguments)]
pub fn show_mixer(
    ui: &mut Ui,
    state: &mut MixerState,
    project: &mut Project,
    selected_track: &mut usize,
    track_peaks: &[f32],
    master_peak_l_db: f32,
    master_peak_r_db: f32,
    master_clipped: bool,
) -> MixerActions {
    let mut act = MixerActions::default();

    ui.columns(2, |cols| {
        // --- LEFT: Channel Strips + Sends + Master ---
        cols[0].horizontal(|ui| {
            ui.label(
                egui::RichText::new("MIXER CONSOLE")
                    .size(11.0)
                    .strong()
                    .color(ACCENT_CYAN),
            );
            ui.separator();
            if pill_toggle(ui, "Track FX", !state.inspect_master, ACCENT_CYAN).clicked() {
                state.inspect_master = false;
                state.selected_fx_idx = 0;
            }
            if pill_toggle(ui, "Master FX", state.inspect_master, ACCENT_VIOLET).clicked() {
                state.inspect_master = true;
                state.selected_fx_idx = 0;
            }
        });
        cols[0].separator();

        egui::ScrollArea::horizontal()
            .id_salt("mixer_strips_scroll")
            .show(&mut cols[0], |ui| {
                ui.horizontal_top(|ui| {
                    for t_idx in 0..project.tracks.len() {
                        let is_sel = !state.inspect_master && *selected_track == t_idx;
                        let peak_lin = track_peaks.get(t_idx).copied().unwrap_or(0.0);
                        let peak_db = midnight_dsp::math::linear_to_db(peak_lin);
                        let t = &mut project.tracks[t_idx];
                        let accent = color_from_rgb(t.color);

                        let strip_resp = egui::Frame::NONE
                            .fill(if is_sel { BG_ELEVATED } else { BG_CARD })
                            .stroke(Stroke::new(1.0_f32, if is_sel { accent } else { BORDER }))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(6)
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(82.0);
                                    if ui
                                        .selectable_label(
                                            is_sel,
                                            egui::RichText::new(&t.name).size(11.0).color(accent),
                                        )
                                        .clicked()
                                    {
                                        *selected_track = t_idx;
                                        state.inspect_master = false;
                                    }

                                    let mut mx_changed = false;
                                    mx_changed |=
                                        knob(ui, "Pan", &mut t.pan, -1.0..=1.0, 0.0, accent, "");
                                    ui.horizontal(|ui| {
                                        let mut sr = t.send_reverb;
                                        let mut sd = t.send_delay;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut sr)
                                                    .range(0.0..=1.0)
                                                    .speed(0.01)
                                                    .prefix("R:"),
                                            )
                                            .changed()
                                        {
                                            t.send_reverb = sr;
                                            mx_changed = true;
                                        }
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut sd)
                                                    .range(0.0..=1.0)
                                                    .speed(0.01)
                                                    .prefix("D:"),
                                            )
                                            .changed()
                                        {
                                            t.send_delay = sd;
                                            mx_changed = true;
                                        }
                                    });

                                    ui.horizontal(|ui| {
                                        if pill_toggle(ui, "M", t.mute, ACCENT_AMBER).clicked() {
                                            t.mute = !t.mute;
                                            mx_changed = true;
                                        }
                                        if pill_toggle(ui, "S", t.solo, ACCENT_CYAN).clicked() {
                                            t.solo = !t.solo;
                                            mx_changed = true;
                                        }
                                    });

                                    ui.horizontal(|ui| {
                                        mx_changed |= vertical_fader(ui, &mut t.volume_db, 118.0);
                                        stereo_meter_bar(
                                            ui,
                                            peak_db,
                                            peak_db,
                                            peak_lin > 1.0,
                                            14.0,
                                            118.0,
                                        );
                                    });

                                    ui.label(
                                        egui::RichText::new(format!("{:.1} dB", t.volume_db))
                                            .size(10.0)
                                            .monospace(),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!("FX: {}", t.fx_chain.len()))
                                            .size(9.5)
                                            .color(TEXT_MUTED),
                                    );

                                    if mx_changed {
                                        act.commands.push(EngineCommand::UpdateTrackMixer {
                                            track_idx: t_idx,
                                            volume_db: t.volume_db,
                                            pan: t.pan,
                                            mute: t.mute,
                                            solo: t.solo,
                                            send_reverb: t.send_reverb,
                                            send_delay: t.send_delay,
                                        });
                                    }
                                });
                            });
                        let sr = strip_resp.response.rect;
                        ui.painter().line_segment(
                            [
                                Pos2::new(sr.left() + 5.0, sr.top() + 1.0),
                                Pos2::new(sr.right() - 5.0, sr.top() + 1.0),
                            ],
                            Stroke::new(2.2_f32, accent),
                        );
                    }

                    // Send A (Reverb) & Send B (Delay) Cards
                    egui::Frame::NONE
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, ACCENT_VIOLET))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(118.0);
                                ui.label(
                                    egui::RichText::new("SEND A: REVERB")
                                        .size(10.5)
                                        .strong()
                                        .color(ACCENT_VIOLET),
                                );
                                let mut rev_changed = false;
                                rev_changed |= knob(
                                    ui,
                                    "Size",
                                    &mut project.send_reverb.room_size,
                                    0.1..=0.96,
                                    0.78,
                                    ACCENT_VIOLET,
                                    "",
                                );
                                rev_changed |= knob(
                                    ui,
                                    "Damp",
                                    &mut project.send_reverb.damping,
                                    0.0..=0.95,
                                    0.42,
                                    ACCENT_VIOLET,
                                    "",
                                );
                                rev_changed |= knob(
                                    ui,
                                    "Shimmer",
                                    &mut project.send_reverb.shimmer,
                                    0.0..=0.6,
                                    0.12,
                                    ACCENT_CYAN,
                                    "",
                                );
                                if rev_changed {
                                    act.sync_project = true;
                                }
                            });
                        });

                    egui::Frame::NONE
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, ACCENT_AMBER))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(118.0);
                                ui.label(
                                    egui::RichText::new("SEND B: DELAY")
                                        .size(10.5)
                                        .strong()
                                        .color(ACCENT_AMBER),
                                );
                                let mut del_changed = false;
                                egui::ComboBox::from_id_salt("send_del_sync")
                                    .width(86.0)
                                    .selected_text(project.send_delay.sync.name())
                                    .show_ui(ui, |ui| {
                                        for m in DelaySyncMode::ALL {
                                            del_changed |= ui
                                                .selectable_value(
                                                    &mut project.send_delay.sync,
                                                    m,
                                                    m.name(),
                                                )
                                                .changed();
                                        }
                                    });
                                del_changed |= knob(
                                    ui,
                                    "Feedbk",
                                    &mut project.send_delay.feedback,
                                    0.0..=0.9,
                                    0.42,
                                    ACCENT_AMBER,
                                    "",
                                );
                                del_changed |= knob(
                                    ui,
                                    "ToneLP",
                                    &mut project.send_delay.tone_lp_hz,
                                    800.0..=14000.0,
                                    4500.0,
                                    ACCENT_AMBER,
                                    "Hz",
                                );
                                if del_changed {
                                    act.sync_project = true;
                                }
                            });
                        });

                    // Master Bus Strip
                    egui::Frame::NONE
                        .fill(BG_ELEVATED)
                        .stroke(Stroke::new(1.4_f32, ACCENT_EMERALD))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(88.0);
                                if ui
                                    .selectable_label(
                                        state.inspect_master,
                                        egui::RichText::new("MASTER")
                                            .strong()
                                            .color(ACCENT_EMERALD),
                                    )
                                    .clicked()
                                {
                                    state.inspect_master = true;
                                    state.selected_fx_idx = 0;
                                }
                                let mut m_changed = false;
                                let preset_label = state
                                    .last_mastering_preset
                                    .map(|p| p.name())
                                    .unwrap_or("Master...");
                                egui::ComboBox::from_id_salt("mastering_preset_combo")
                                    .width(82.0)
                                    .selected_text(preset_label)
                                    .show_ui(ui, |ui| {
                                        for mp in MasteringPreset::ALL {
                                            if ui
                                                .selectable_label(
                                                    state.last_mastering_preset == Some(mp),
                                                    mp.name(),
                                                )
                                                .clicked()
                                            {
                                                act.push_undo = Some(project.clone());
                                                mp.apply_to_project(project);
                                                state.last_mastering_preset = Some(mp);
                                                state.inspect_master = true;
                                                state.selected_fx_idx = 0;
                                                act.sync_project = true;
                                            }
                                        }
                                    });
                                m_changed |= knob(
                                    ui,
                                    "Ceiling",
                                    &mut project.master_limiter.ceiling_db,
                                    -6.0..=-0.1,
                                    -0.3,
                                    ACCENT_ROSE,
                                    "dB",
                                );
                                ui.horizontal(|ui| {
                                    m_changed |=
                                        vertical_fader(ui, &mut project.master_volume_db, 118.0);
                                    stereo_meter_bar(
                                        ui,
                                        master_peak_l_db,
                                        master_peak_r_db,
                                        master_clipped,
                                        16.0,
                                        118.0,
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{:.1} dB",
                                        project.master_volume_db
                                    ))
                                    .size(10.0)
                                    .monospace(),
                                );
                                if m_changed {
                                    act.sync_project = true;
                                }
                            });
                        });
                });
            });

        // --- RIGHT: FX Rack & Interactive 4-Band EQ Inspector ---
        let target_label = if state.inspect_master {
            "Master Bus FX Rack".to_string()
        } else if let Some(t) = project.tracks.get(*selected_track) {
            format!("{} FX Rack", t.name)
        } else {
            "FX Rack".to_string()
        };

        cols[1].horizontal(|ui| {
            ui.label(
                egui::RichText::new(&target_label)
                    .size(11.0)
                    .strong()
                    .color(ACCENT_VIOLET),
            );
            ui.separator();
            let can_add_fx = state.inspect_master || project.tracks.get(*selected_track).is_some();
            ui.add_enabled_ui(can_add_fx, |ui| {
                egui::ComboBox::from_id_salt("add_fx_combo")
                    .selected_text("+ Add FX")
                    .show_ui(ui, |ui| {
                        let candidates = [
                            (
                                "Parametric EQ",
                                EffectParams::ParametricEq(ParametricEqParams::default()),
                            ),
                            (
                                "Compressor",
                                EffectParams::Compressor(CompressorParams::default()),
                            ),
                            (
                                "Stereo Reverb",
                                EffectParams::StereoReverb(StereoReverbParams::default()),
                            ),
                            (
                                "Ping-Pong Delay",
                                EffectParams::PingPongDelay(PingPongDelayParams::default()),
                            ),
                            (
                                "Saturator / Lo-Fi",
                                EffectParams::Saturator(SaturatorParams::default()),
                            ),
                            (
                                "Stereo Chorus",
                                EffectParams::StereoChorus(StereoChorusParams::default()),
                            ),
                            (
                                "Tape Lo-Fi (Wow/Flutter)",
                                EffectParams::TapeLoFi(TapeLoFiParams::default()),
                            ),
                            (
                                "Phaser (Analog Sweep)",
                                EffectParams::StereoPhaser(StereoPhaserParams::default()),
                            ),
                        ];
                        for (name, params) in candidates {
                            if ui.button(name).clicked() {
                                act.push_undo = Some(project.clone());
                                if state.inspect_master {
                                    project.master_fx.push(EffectSlotParams::new(params));
                                    state.selected_fx_idx = project.master_fx.len() - 1;
                                    act.sync_project = true;
                                } else if let Some(tr) = project.tracks.get_mut(*selected_track) {
                                    tr.fx_chain.push(EffectSlotParams::new(params));
                                    state.selected_fx_idx = tr.fx_chain.len() - 1;
                                    act.sync_project = true;
                                }
                            }
                        }
                    });
            });
        });
        cols[1].separator();

        let track_names: Vec<(usize, String)> = project
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.name.clone()))
            .collect();

        let chain = if state.inspect_master {
            &mut project.master_fx
        } else if let Some(t) = project.tracks.get_mut(*selected_track) {
            &mut t.fx_chain
        } else {
            return;
        };

        if chain.is_empty() {
            cols[1].label(
                egui::RichText::new("No insert FX loaded. Click '+ Add FX' above.")
                    .color(TEXT_MUTED),
            );
            return;
        }
        state.selected_fx_idx = state.selected_fx_idx.min(chain.len() - 1);

        let mut remove_idx = None;
        let mut move_up = None;
        cols[1].horizontal_wrapped(|ui| {
            for (idx, slot) in chain.iter_mut().enumerate() {
                let sel = state.selected_fx_idx == idx;
                let col = if slot.bypassed {
                    TEXT_MUTED
                } else if sel {
                    ACCENT_CYAN
                } else {
                    TEXT_PRIMARY
                };
                if ui
                    .selectable_label(sel, egui::RichText::new(slot.params.kind_name()).color(col))
                    .clicked()
                {
                    state.selected_fx_idx = idx;
                }
            }
        });

        let sel_idx = state.selected_fx_idx;
        let slot = &mut chain[sel_idx];
        cols[1].horizontal(|ui| {
            if pill_toggle(
                ui,
                if slot.bypassed { "Bypassed" } else { "Active" },
                !slot.bypassed,
                ACCENT_EMERALD,
            )
            .clicked()
            {
                slot.bypassed = !slot.bypassed;
                act.sync_project = true;
            }
            if sel_idx > 0 && ui.small_button("◀ Move").clicked() {
                move_up = Some(sel_idx);
            }
            if ui.small_button("✕ Remove").clicked() {
                remove_idx = Some(sel_idx);
            }
        });

        let mut fx_changed = false;
        match &mut slot.params {
            EffectParams::ParametricEq(eqp) => {
                fx_changed |= draw_eq_response_graph(&mut cols[1], eqp, &mut state.eq_pts);
                cols[1].horizontal(|ui| {
                    fx_changed |= ui.checkbox(&mut eqp.hpf_enabled, "HPF").changed();
                    fx_changed |= ui
                        .add(
                            egui::DragValue::new(&mut eqp.hpf_hz)
                                .range(20.0..=300.0)
                                .suffix(" Hz"),
                        )
                        .changed();
                });
                cols[1].horizontal_wrapped(|ui| {
                    let band_colors = [ACCENT_AMBER, ACCENT_CYAN, ACCENT_VIOLET, ACCENT_EMERALD];
                    for (bi, b) in eqp.bands.iter_mut().enumerate() {
                        egui::Frame::NONE
                            .fill(BG_DARKEST)
                            .stroke(Stroke::new(1.0_f32, band_colors[bi]))
                            .corner_radius(4)
                            .inner_margin(4)
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        fx_changed |= ui
                                            .checkbox(&mut b.enabled, format!("B{}", bi + 1))
                                            .changed();
                                        let kname = match b.kind {
                                            EqBandKind::LowShelf => "LS",
                                            EqBandKind::Peak => "PK",
                                            EqBandKind::HighShelf => "HS",
                                        };
                                        ui.label(
                                            egui::RichText::new(kname)
                                                .size(10.0)
                                                .color(band_colors[bi]),
                                        );
                                    });
                                    fx_changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut b.freq_hz)
                                                .range(25.0..=18_000.0)
                                                .speed(10.0)
                                                .suffix(" Hz"),
                                        )
                                        .changed();
                                    fx_changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut b.gain_db)
                                                .range(-18.0..=18.0)
                                                .speed(0.15)
                                                .suffix(" dB"),
                                        )
                                        .changed();
                                    fx_changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut b.q)
                                                .range(0.3..=8.0)
                                                .speed(0.05)
                                                .prefix("Q:"),
                                        )
                                        .changed();
                                });
                            });
                    }
                });
            }
            EffectParams::Compressor(cp) => {
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(
                        ui,
                        "Thresh",
                        &mut cp.threshold_db,
                        -48.0..=0.0,
                        -14.0,
                        ACCENT_AMBER,
                        "dB",
                    );
                    fx_changed |= knob(
                        ui,
                        "Ratio",
                        &mut cp.ratio,
                        1.0..=16.0,
                        3.5,
                        ACCENT_CYAN,
                        ":1",
                    );
                    fx_changed |= knob(
                        ui,
                        "Attack",
                        &mut cp.attack_ms,
                        0.5..=80.0,
                        8.0,
                        ACCENT_VIOLET,
                        "ms",
                    );
                    fx_changed |= knob(
                        ui,
                        "Release",
                        &mut cp.release_ms,
                        15.0..=400.0,
                        110.0,
                        ACCENT_VIOLET,
                        "ms",
                    );
                    fx_changed |= knob(
                        ui,
                        "Makeup",
                        &mut cp.makeup_db,
                        -6.0..=18.0,
                        2.0,
                        ACCENT_EMERALD,
                        "dB",
                    );
                });
                if !state.inspect_master {
                    cols[1].horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Sidechain:")
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                        let sc_label = cp
                            .sidechain_track
                            .and_then(|idx| {
                                track_names
                                    .iter()
                                    .find(|(i, _)| *i == idx)
                                    .map(|(_, n)| n.as_str())
                            })
                            .unwrap_or("Off (Self)");
                        egui::ComboBox::from_id_salt("comp_sidechain_combo")
                            .width(150.0)
                            .selected_text(sc_label)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(cp.sidechain_track.is_none(), "Off (Self)")
                                    .clicked()
                                {
                                    cp.sidechain_track = None;
                                    fx_changed = true;
                                }
                                for (ti, tname) in &track_names {
                                    if *ti == *selected_track {
                                        continue;
                                    }
                                    if ui
                                        .selectable_label(cp.sidechain_track == Some(*ti), tname)
                                        .clicked()
                                    {
                                        cp.sidechain_track = Some(*ti);
                                        fx_changed = true;
                                    }
                                }
                            });
                    });
                }
            }
            EffectParams::MasterLimiter(lp) => {
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(
                        ui,
                        "InGain",
                        &mut lp.input_gain_db,
                        -6.0..=18.0,
                        0.0,
                        ACCENT_CYAN,
                        "dB",
                    );
                    fx_changed |= knob(
                        ui,
                        "Ceiling",
                        &mut lp.ceiling_db,
                        -6.0..=-0.1,
                        -0.3,
                        ACCENT_ROSE,
                        "dB",
                    );
                    fx_changed |= knob(
                        ui,
                        "Release",
                        &mut lp.release_ms,
                        20.0..=300.0,
                        80.0,
                        ACCENT_VIOLET,
                        "ms",
                    );
                });
            }
            EffectParams::StereoReverb(rp) => {
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(
                        ui,
                        "Size",
                        &mut rp.room_size,
                        0.05..=0.96,
                        0.72,
                        ACCENT_VIOLET,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "Damp",
                        &mut rp.damping,
                        0.0..=0.95,
                        0.42,
                        ACCENT_VIOLET,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "PreDel",
                        &mut rp.pre_delay_ms,
                        0.0..=100.0,
                        14.0,
                        ACCENT_CYAN,
                        "ms",
                    );
                    fx_changed |= knob(
                        ui,
                        "Shimmer",
                        &mut rp.shimmer,
                        0.0..=0.6,
                        0.0,
                        ACCENT_CYAN,
                        "",
                    );
                    fx_changed |= knob(ui, "Mix", &mut rp.mix, 0.0..=1.0, 0.28, ACCENT_EMERALD, "");
                });
            }
            EffectParams::PingPongDelay(dp) => {
                cols[1].horizontal(|ui| {
                    egui::ComboBox::from_id_salt("fx_delay_sync")
                        .selected_text(dp.sync.name())
                        .show_ui(ui, |ui| {
                            for m in DelaySyncMode::ALL {
                                fx_changed |=
                                    ui.selectable_value(&mut dp.sync, m, m.name()).changed();
                            }
                        });
                    fx_changed |= ui.checkbox(&mut dp.ping_pong, "Ping-Pong").changed();
                });
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(
                        ui,
                        "Time",
                        &mut dp.delay_ms,
                        20.0..=1500.0,
                        375.0,
                        ACCENT_AMBER,
                        "ms",
                    );
                    fx_changed |= knob(
                        ui,
                        "Feedbk",
                        &mut dp.feedback,
                        0.0..=0.92,
                        0.42,
                        ACCENT_AMBER,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "LPF",
                        &mut dp.tone_lp_hz,
                        500.0..=16000.0,
                        4500.0,
                        ACCENT_CYAN,
                        "Hz",
                    );
                    fx_changed |= knob(ui, "Mix", &mut dp.mix, 0.0..=1.0, 0.25, ACCENT_EMERALD, "");
                });
            }
            EffectParams::Saturator(sp) => {
                cols[1].horizontal(|ui| {
                    for m in SaturationMode::ALL {
                        if pill_toggle(ui, m.name(), sp.mode == m, ACCENT_ROSE).clicked() {
                            sp.mode = m;
                            fx_changed = true;
                        }
                    }
                    ui.separator();
                    if pill_toggle(ui, "2x HQ", sp.oversample_2x, ACCENT_CYAN)
                        .on_hover_text("2x oversampling anti-aliasing for Warm Tape / Tube Drive")
                        .clicked()
                    {
                        sp.oversample_2x = !sp.oversample_2x;
                        fx_changed = true;
                    }
                });
                cols[1].horizontal(|ui| {
                    fx_changed |=
                        knob(ui, "Drive", &mut sp.drive, 1.0..=16.0, 2.2, ACCENT_ROSE, "");
                    fx_changed |= knob(ui, "Tone", &mut sp.tone, 0.1..=1.0, 0.72, ACCENT_AMBER, "");
                    fx_changed |= knob(
                        ui,
                        "Bits",
                        &mut sp.bit_depth,
                        4.0..=24.0,
                        10.0,
                        ACCENT_CYAN,
                        "",
                    );
                    fx_changed |= knob(ui, "Mix", &mut sp.mix, 0.0..=1.0, 0.55, ACCENT_EMERALD, "");
                });
            }
            EffectParams::StereoChorus(cp) => {
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(
                        ui,
                        "Rate",
                        &mut cp.rate_hz,
                        0.1..=6.0,
                        0.85,
                        ACCENT_CYAN,
                        "Hz",
                    );
                    fx_changed |= knob(
                        ui,
                        "Depth",
                        &mut cp.depth_ms,
                        0.5..=10.0,
                        4.5,
                        ACCENT_VIOLET,
                        "ms",
                    );
                    fx_changed |= knob(
                        ui,
                        "Feedbk",
                        &mut cp.feedback,
                        0.0..=0.65,
                        0.15,
                        ACCENT_AMBER,
                        "",
                    );
                    fx_changed |= knob(ui, "Mix", &mut cp.mix, 0.0..=1.0, 0.35, ACCENT_EMERALD, "");
                });
            }
            EffectParams::TapeLoFi(tp) => {
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(ui, "Wow", &mut tp.wow, 0.0..=1.0, 0.32, ACCENT_AMBER, "");
                    fx_changed |= knob(
                        ui,
                        "Flutter",
                        &mut tp.flutter,
                        0.0..=1.0,
                        0.22,
                        ACCENT_ROSE,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "Tape Sat",
                        &mut tp.saturation,
                        0.0..=1.0,
                        0.35,
                        ACCENT_ROSE,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "Tone",
                        &mut tp.tone_hz,
                        800.0..=18_000.0,
                        6_200.0,
                        ACCENT_CYAN,
                        "Hz",
                    );
                    fx_changed |= knob(
                        ui,
                        "Hiss",
                        &mut tp.noise,
                        0.0..=1.0,
                        0.08,
                        ACCENT_VIOLET,
                        "",
                    );
                    fx_changed |= knob(ui, "Mix", &mut tp.mix, 0.0..=1.0, 1.0, ACCENT_EMERALD, "");
                });
            }
            EffectParams::StereoPhaser(pp) => {
                cols[1].horizontal(|ui| {
                    for stages in [4_u8, 6_u8, 8_u8] {
                        let label = match stages {
                            4 => "4-Stage",
                            6 => "6-Stage",
                            _ => "8-Stage",
                        };
                        if pill_toggle(ui, label, pp.stages == stages, ACCENT_VIOLET).clicked() {
                            pp.stages = stages;
                            fx_changed = true;
                        }
                    }
                });
                cols[1].horizontal(|ui| {
                    fx_changed |= knob(
                        ui,
                        "Rate",
                        &mut pp.rate_hz,
                        0.05..=8.0,
                        0.38,
                        ACCENT_CYAN,
                        "Hz",
                    );
                    fx_changed |= knob(
                        ui,
                        "Depth",
                        &mut pp.depth,
                        0.0..=1.0,
                        0.78,
                        ACCENT_VIOLET,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "Center",
                        &mut pp.center_hz,
                        150.0..=4_000.0,
                        820.0,
                        ACCENT_AMBER,
                        "Hz",
                    );
                    fx_changed |= knob(
                        ui,
                        "Feedbk",
                        &mut pp.feedback,
                        -0.85..=0.85,
                        0.55,
                        ACCENT_ROSE,
                        "",
                    );
                    fx_changed |= knob(
                        ui,
                        "Stereo",
                        &mut pp.stereo_phase,
                        0.0..=0.5,
                        0.30,
                        ACCENT_CYAN,
                        "",
                    );
                    fx_changed |= knob(ui, "Mix", &mut pp.mix, 0.0..=1.0, 0.50, ACCENT_EMERALD, "");
                });
            }
        }

        if fx_changed {
            act.sync_project = true;
        }
        if let Some(up_i) = move_up {
            chain.swap(up_i, up_i - 1);
            state.selected_fx_idx = up_i - 1;
            act.sync_project = true;
        }
        if let Some(rem_i) = remove_idx {
            chain.remove(rem_i);
            state.selected_fx_idx = 0;
            act.sync_project = true;
        }
    });

    act
}

fn draw_eq_response_graph(
    ui: &mut Ui,
    params: &mut ParametricEqParams,
    pts: &mut Vec<Pos2>,
) -> bool {
    let mut changed = false;
    let mut eq = ParametricEq::new(48_000.0);
    eq.set_params(params.clone());

    let (rect, graph_resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(260.0), 108.0),
        Sense::hover(),
    );
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), BG_DARKEST);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER),
        egui::StrokeKind::Inside,
    );

    // 0 dB center line
    let cy = rect.center().y;
    p.line_segment(
        [Pos2::new(rect.left(), cy), Pos2::new(rect.right(), cy)],
        Stroke::new(1.0_f32, BORDER),
    );

    // Frequency grid lines
    let log_span = (20_000.0_f32 / 20.0).ln();
    for &f in &[50.0_f32, 100.0, 500.0, 1000.0, 5000.0, 10000.0] {
        let t = (f / 20.0).ln() / log_span;
        let x = rect.left() + t * rect.width();
        p.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(0.6_f32, Color32::from_rgb(24, 31, 48)),
        );
        let lbl = if f >= 1000.0 {
            format!("{}k", (f / 1000.0) as i32)
        } else {
            format!("{}", f as i32)
        };
        p.text(
            Pos2::new(x + 2.0, rect.bottom() - 2.0),
            egui::Align2::LEFT_BOTTOM,
            lbl,
            FontId::monospace(8.5),
            TEXT_MUTED,
        );
    }

    // Response curve (-18..+18 dB)
    let samples = 96;
    pts.clear();
    if pts.capacity() < samples {
        pts.reserve(samples - pts.capacity());
    }
    for i in 0..samples {
        let t = i as f32 / (samples - 1) as f32;
        let freq = 20.0 * (20_000.0_f32 / 20.0).powf(t);
        let db = eq.total_magnitude_db(freq).clamp(-18.0, 18.0);
        let x = rect.left() + t * rect.width();
        let y = cy - (db / 18.0) * (rect.height() * 0.44);
        pts.push(Pos2::new(x, y));
    }
    for w in pts.windows(2) {
        p.line_segment([w[0], w[1]], Stroke::new(2.0_f32, ACCENT_CYAN));
    }

    // Draggable band handles (drag X=freq, Y=gain, scroll=Q)
    let band_colors = [ACCENT_AMBER, ACCENT_CYAN, ACCENT_VIOLET, ACCENT_EMERALD];
    let half_h = rect.height() * 0.44;
    for (i, b) in params.bands.iter_mut().enumerate() {
        if !b.enabled {
            continue;
        }
        let t = (b.freq_hz.clamp(20.0, 20_000.0) / 20.0).ln() / log_span;
        let x = rect.left() + t * rect.width();
        let y = cy - (b.gain_db.clamp(-18.0, 18.0) / 18.0) * half_h;
        let dot_pos = Pos2::new(x, y);
        let hit_rect = Rect::from_center_size(dot_pos, Vec2::splat(16.0));
        let dot_resp = ui.interact(hit_rect, ui.id().with(("eq_band_dot", i)), Sense::drag());
        if dot_resp.dragged() {
            if let Some(ptr) = dot_resp.interact_pointer_pos() {
                let nt = ((ptr.x - rect.left()) / rect.width()).clamp(0.01, 0.99);
                b.freq_hz = (20.0 * (20_000.0_f32 / 20.0).powf(nt)).clamp(25.0, 18_000.0);
                b.gain_db = (((cy - ptr.y) / half_h) * 18.0).clamp(-18.0, 18.0);
                changed = true;
            }
        }
        if dot_resp.hovered() {
            let scroll = ui.input(|inp| inp.smooth_scroll_delta.y);
            if scroll.abs() > 0.2 {
                b.q = (b.q + scroll * 0.02).clamp(0.3, 8.0);
                changed = true;
            }
        }
        let r = if dot_resp.hovered() || dot_resp.dragged() {
            6.0
        } else {
            4.5
        };
        p.circle_filled(dot_pos, r, band_colors[i]);
        p.circle_stroke(dot_pos, r, Stroke::new(1.0_f32, TEXT_PRIMARY));
    }
    let _ = graph_resp;
    changed
}
