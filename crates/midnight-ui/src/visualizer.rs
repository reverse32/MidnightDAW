//! Audio Lab & Chord Progression Studio:
//! 48-band FFT Spectrum Analyzer, Stabilized Stereo Oscilloscope, Lissajous Phase Vectorscope,
//! and 1-Click Musical Chord Progression / Arp Generator.

use egui::{CornerRadius, FontId, Pos2, Sense, Stroke, Ui, Vec2};
use midnight_engine::{EngineTelemetry, SCOPE_LEN, SPECTRUM_BARS};
use midnight_model::{
    arpeggiate_notes, generate_progression_notes, ArpMode, Clip, ClipContent, MidiClip, NoteName,
    ProgressionPreset, Project, ScaleKind, TrackKind,
};

use crate::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET, BG_CARD, BG_DARKEST,
    BORDER, TEXT_MUTED, TEXT_PRIMARY,
};

pub struct LabState {
    pub prog_preset: ProgressionPreset,
    pub prog_octave: i8,
    pub prog_bars: u32,
    pub arp_mode: ArpMode,
    peak_hold_bars: [f32; SPECTRUM_BARS],
    pts_l: Vec<Pos2>,
    pts_r: Vec<Pos2>,
}

impl Default for LabState {
    fn default() -> Self {
        Self {
            prog_preset: ProgressionPreset::MidnightSynthwave,
            prog_octave: 3,
            prog_bars: 4,
            arp_mode: ArpMode::UpDown,
            peak_hold_bars: [-96.0; SPECTRUM_BARS],
            pts_l: Vec::with_capacity(256),
            pts_r: Vec::with_capacity(256),
        }
    }
}

pub struct LabActions {
    pub sync_project: bool,
    pub push_undo: Option<Project>,
}

pub fn show_audio_lab(
    ui: &mut Ui,
    state: &mut LabState,
    telemetry: &EngineTelemetry,
    project: &mut Project,
    selected_track: usize,
) -> LabActions {
    let mut act = LabActions {
        sync_project: false,
        push_undo: None,
    };

    ui.columns(2, |cols| {
        // --- LEFT: Spectrum Analyzer + Oscilloscope ---
        cols[0].label(
            egui::RichText::new("48-BAND SPECTRUM ANALYZER (20 Hz – 20 kHz)")
                .size(11.0)
                .strong()
                .color(ACCENT_CYAN),
        );
        let (spec_rect, _) = cols[0].allocate_exact_size(
            Vec2::new(cols[0].available_width().max(240.0), 118.0),
            Sense::hover(),
        );
        let sp = cols[0].painter_at(spec_rect);
        sp.rect_filled(spec_rect, CornerRadius::same(5), BG_DARKEST);
        sp.rect_stroke(
            spec_rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );

        let bar_w = (spec_rect.width() - 8.0) / SPECTRUM_BARS as f32;
        for (i, &db) in telemetry.spectrum_bars.iter().enumerate() {
            state.peak_hold_bars[i] = (state.peak_hold_bars[i] - 0.6).max(db);
            let norm = ((db + 72.0) / 72.0).clamp(0.0, 1.0);
            let h = norm * (spec_rect.height() - 10.0);
            let x = spec_rect.left() + 4.0 + i as f32 * bar_w;
            if h > 1.0 {
                let col = if i < 12 {
                    ACCENT_VIOLET
                } else if i < 32 {
                    ACCENT_CYAN
                } else {
                    ACCENT_EMERALD
                };
                sp.rect_filled(
                    egui::Rect::from_min_size(
                        Pos2::new(x + 1.0, spec_rect.bottom() - 4.0 - h),
                        Vec2::new((bar_w - 2.0).max(2.0), h),
                    ),
                    CornerRadius::same(1),
                    col,
                );
            }
            let p_norm = ((state.peak_hold_bars[i] + 72.0) / 72.0).clamp(0.0, 1.0);
            if p_norm > 0.02 {
                let py = spec_rect.bottom() - 4.0 - p_norm * (spec_rect.height() - 10.0);
                sp.line_segment(
                    [Pos2::new(x + 1.0, py), Pos2::new(x + bar_w - 1.0, py)],
                    Stroke::new(1.2_f32, TEXT_PRIMARY),
                );
            }
        }

        cols[0].add_space(4.0);
        cols[0].label(
            egui::RichText::new("STEREO OSCILLOSCOPE (Cyan=L, Violet=R)")
                .size(11.0)
                .strong()
                .color(ACCENT_VIOLET),
        );
        let (osc_rect, _) = cols[0].allocate_exact_size(
            Vec2::new(cols[0].available_width().max(240.0), 102.0),
            Sense::hover(),
        );
        let op = cols[0].painter_at(osc_rect);
        op.rect_filled(osc_rect, CornerRadius::same(5), BG_DARKEST);
        op.rect_stroke(
            osc_rect,
            CornerRadius::same(5),
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );
        let cy = osc_rect.center().y;
        op.line_segment(
            [
                Pos2::new(osc_rect.left(), cy),
                Pos2::new(osc_rect.right(), cy),
            ],
            Stroke::new(0.8_f32, BORDER),
        );

        // Rising zero-crossing trigger in first half of scope buffer
        let trigger = (1..SCOPE_LEN / 2)
            .find(|&i| telemetry.scope_l[i - 1] <= 0.0 && telemetry.scope_l[i] > 0.0)
            .unwrap_or(0);
        let draw_count = (SCOPE_LEN - trigger).min(256);
        if draw_count >= 2 {
            state.pts_l.clear();
            state.pts_r.clear();
            for i in 0..draw_count {
                let x = osc_rect.left() + (i as f32 / (draw_count - 1) as f32) * osc_rect.width();
                let yl = cy
                    - telemetry.scope_l[trigger + i].clamp(-1.0, 1.0) * (osc_rect.height() * 0.44);
                let yr = cy
                    - telemetry.scope_r[trigger + i].clamp(-1.0, 1.0) * (osc_rect.height() * 0.44);
                state.pts_l.push(Pos2::new(x, yl));
                state.pts_r.push(Pos2::new(x, yr));
            }
            for w in state.pts_r.windows(2) {
                op.line_segment([w[0], w[1]], Stroke::new(1.3_f32, ACCENT_VIOLET));
            }
            for w in state.pts_l.windows(2) {
                op.line_segment([w[0], w[1]], Stroke::new(1.6_f32, ACCENT_CYAN));
            }
        }

        // --- RIGHT: Lissajous Vectorscope + Chord Progression Studio ---
        cols[1].horizontal_top(|ui| {
            // Vectorscope box
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("PHASE VECTORSCOPE")
                        .size(11.0)
                        .strong()
                        .color(ACCENT_EMERALD),
                );
                let (vrect, _) = ui.allocate_exact_size(Vec2::new(132.0, 132.0), Sense::hover());
                let vp = ui.painter_at(vrect);
                vp.rect_filled(vrect, CornerRadius::same(5), BG_DARKEST);
                vp.rect_stroke(
                    vrect,
                    CornerRadius::same(5),
                    Stroke::new(1.0_f32, BORDER),
                    egui::StrokeKind::Inside,
                );
                let c = vrect.center();
                vp.line_segment(
                    [Pos2::new(vrect.left(), c.y), Pos2::new(vrect.right(), c.y)],
                    Stroke::new(0.6_f32, BORDER),
                );
                vp.line_segment(
                    [Pos2::new(c.x, vrect.top()), Pos2::new(c.x, vrect.bottom())],
                    Stroke::new(0.6_f32, BORDER),
                );

                let rad = vrect.width() * 0.42;
                for i in (0..SCOPE_LEN).step_by(2) {
                    let l = telemetry.scope_l[i];
                    let r = telemetry.scope_r[i];
                    // Rotate 45 deg: M = (L+R), S = (L-R)
                    let x = c.x + (l - r) * 0.707 * rad;
                    let y = c.y - (l + r) * 0.707 * rad;
                    if vrect.contains(Pos2::new(x, y)) {
                        vp.circle_filled(Pos2::new(x, y), 1.3, ACCENT_EMERALD);
                    }
                }
                ui.label(
                    egui::RichText::new(format!(
                        "Corr: {:+.2} | {:.1} LUFS",
                        telemetry.master_meter.correlation, telemetry.master_meter.momentary_lufs
                    ))
                    .size(10.5)
                    .monospace()
                    .color(if telemetry.master_meter.correlation < 0.0 {
                        ACCENT_ROSE
                    } else {
                        TEXT_MUTED
                    }),
                );

                // Live Pure-Rust YIN Chromatic Tuner
                ui.add_space(4.0);
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_width(120.0);
                        ui.label(
                            egui::RichText::new("CHROMATIC TUNER")
                                .size(9.5)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        let t = telemetry.tuner;
                        const NOTE_NAMES: [&str; 12] = [
                            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                        ];
                        let (note_str, freq_str, note_col, norm_cents) = if t.detected {
                            let name = NOTE_NAMES[(t.midi_note % 12) as usize];
                            let oct = (t.midi_note as i32 / 12) - 1;
                            let col = if t.cents.abs() < 6.0 {
                                ACCENT_EMERALD
                            } else if t.cents.abs() < 18.0 {
                                ACCENT_AMBER
                            } else {
                                ACCENT_ROSE
                            };
                            (
                                format!("{name}{oct}"),
                                format!("{:.1} Hz {:+.0}c", t.freq_hz, t.cents),
                                col,
                                (t.cents / 50.0).clamp(-1.0, 1.0),
                            )
                        } else {
                            ("--".to_string(), "--.- Hz".to_string(), TEXT_MUTED, 0.0)
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(note_str)
                                    .size(16.0)
                                    .strong()
                                    .monospace()
                                    .color(note_col),
                            );
                            ui.label(
                                egui::RichText::new(freq_str)
                                    .size(10.0)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                        });
                        let (grect, _) =
                            ui.allocate_exact_size(Vec2::new(118.0, 10.0), Sense::hover());
                        let gp = ui.painter_at(grect);
                        gp.rect_filled(grect, CornerRadius::same(3), BG_DARKEST);
                        let gcx = grect.center().x;
                        gp.line_segment(
                            [Pos2::new(gcx, grect.top()), Pos2::new(gcx, grect.bottom())],
                            Stroke::new(1.0_f32, BORDER),
                        );
                        if t.detected {
                            let nx = gcx + norm_cents * (grect.width() * 0.44);
                            gp.circle_filled(Pos2::new(nx, grect.center().y), 3.8, note_col);
                        }
                    });
            });

            // Chord Progression Studio Card
            egui::Frame::NONE
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("CHORD PROGRESSION STUDIO")
                                .size(11.0)
                                .strong()
                                .color(ACCENT_AMBER),
                        );
                        ui.horizontal(|ui| {
                            ui.label("Key:");
                            egui::ComboBox::from_id_salt("lab_root")
                                .width(56.0)
                                .selected_text(project.root_note.name())
                                .show_ui(ui, |ui| {
                                    for n in NoteName::ALL {
                                        ui.selectable_value(&mut project.root_note, n, n.name());
                                    }
                                });
                            egui::ComboBox::from_id_salt("lab_scale")
                                .width(120.0)
                                .selected_text(project.scale.name())
                                .show_ui(ui, |ui| {
                                    for s in ScaleKind::ALL {
                                        ui.selectable_value(&mut project.scale, s, s.name());
                                    }
                                });
                        });
                        egui::ComboBox::from_id_salt("lab_prog_preset")
                            .width(230.0)
                            .selected_text(state.prog_preset.name())
                            .show_ui(ui, |ui| {
                                for p in ProgressionPreset::ALL {
                                    ui.selectable_value(&mut state.prog_preset, p, p.name());
                                }
                            });
                        ui.horizontal(|ui| {
                            let mut oct = state.prog_octave as i32;
                            if ui
                                .add(egui::DragValue::new(&mut oct).range(1..=6).prefix("Oct:"))
                                .changed()
                            {
                                state.prog_octave = oct as i8;
                            }
                            ui.add(
                                egui::DragValue::new(&mut state.prog_bars)
                                    .range(1..=16)
                                    .prefix("Bars:"),
                            );
                            egui::ComboBox::from_id_salt("lab_arp_mode")
                                .width(80.0)
                                .selected_text(state.arp_mode.name())
                                .show_ui(ui, |ui| {
                                    for m in ArpMode::ALL {
                                        ui.selectable_value(&mut state.arp_mode, m, m.name());
                                    }
                                });
                        });

                        ui.add_space(4.0);
                        let can_insert = project
                            .tracks
                            .get(selected_track)
                            .map(|t| matches!(t.kind, TrackKind::Instrument(_)))
                            .unwrap_or(false);
                        ui.add_enabled_ui(can_insert, |ui| {
                            ui.horizontal(|ui| {
                                if ui.button("✨ Insert Chord Clip").clicked() {
                                    act.push_undo = Some(project.clone());
                                    let notes = generate_progression_notes(
                                        project.root_note,
                                        project.scale,
                                        state.prog_preset,
                                        state.prog_octave,
                                        state.prog_bars,
                                        &mut project.next_id,
                                    );
                                    let cid = project.alloc_id();
                                    project.tracks[selected_track].clips.push(Clip {
                                        id: cid,
                                        name: state.prog_preset.name().to_string(),
                                        start_beat: 0.0,
                                        length_beats: state.prog_bars as f64 * 4.0,
                                        offset_beats: 0.0,
                                        loop_clip: true,
                                        color: None,
                                        content: ClipContent::Midi(MidiClip { notes }),
                                    });
                                    act.sync_project = true;
                                }
                                if ui.button("⚡ Insert Arp Clip").clicked() {
                                    act.push_undo = Some(project.clone());
                                    let chords = generate_progression_notes(
                                        project.root_note,
                                        project.scale,
                                        state.prog_preset,
                                        state.prog_octave,
                                        state.prog_bars,
                                        &mut project.next_id,
                                    );
                                    let notes = arpeggiate_notes(
                                        &chords,
                                        0.25,
                                        state.arp_mode,
                                        &mut project.next_id,
                                    );
                                    let cid = project.alloc_id();
                                    project.tracks[selected_track].clips.push(Clip {
                                        id: cid,
                                        name: format!("{} Arp", state.arp_mode.name()),
                                        start_beat: 0.0,
                                        length_beats: state.prog_bars as f64 * 4.0,
                                        offset_beats: 0.0,
                                        loop_clip: true,
                                        color: None,
                                        content: ClipContent::Midi(MidiClip { notes }),
                                    });
                                    act.sync_project = true;
                                }
                            });
                        });
                    });
                });
        });
    });

    let _ = FontId::default();
    act
}
