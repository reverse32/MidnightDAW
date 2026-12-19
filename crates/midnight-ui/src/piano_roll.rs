//! Interactive Piano Roll with Scale Lock, Chord Stamp, Quantize/Humanize/Strum/Arp/Mutate,
//! live note audition, and synchronized velocity lane.

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use midnight_engine::EngineCommand;
use midnight_model::{
    arpeggiate_notes, chord_notes, humanize_notes, is_in_scale, midi_note_name,
    mutate_melody_in_scale, quantize_notes, snap_to_scale, strum_notes, transpose_notes, ArpMode,
    ChordKind, ClipContent, GridSnap, MidiNote, Project,
};

use crate::theme::{
    pill_toggle, ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET, BG_CARD,
    BG_DARKEST, BG_ELEVATED, BG_PANEL, BORDER, TEXT_MUTED, TEXT_PRIMARY,
};

pub struct PianoRollState {
    pub pixels_per_beat: f32,
    pub row_height: f32,
    pub lowest_pitch: u8,
    pub scale_lock: bool,
    pub chord_stamp: Option<ChordKind>,
    pub default_duration: f64,
    pub hovered: bool,
    drag_note: Option<NoteDrag>,
    auditioning_notes: Vec<(usize, u8)>,
    mutate_seed: u32,
}

#[derive(Clone, Copy)]
enum NoteDragMode {
    Move,
    ResizeRight,
}

#[derive(Clone, Copy)]
struct NoteDrag {
    track_idx: usize,
    note_id: u64,
    mode: NoteDragMode,
    orig_start: f64,
    orig_dur: f64,
    orig_pitch: u8,
    accum_dx: f32,
    accum_dy: f32,
    last_audition_pitch: u8,
}

impl PianoRollState {
    /// Scales horizontal zoom (`pixels_per_beat`) within `[16.0, 240.0]`.
    pub fn zoom_by(&mut self, factor: f32) {
        self.pixels_per_beat = (self.pixels_per_beat * factor).clamp(16.0, 240.0);
    }

    /// Scales vertical pitch row height (`row_height`) within `[10.0, 32.0]`.
    pub fn zoom_vertical_by(&mut self, factor: f32) {
        self.row_height = (self.row_height * factor).clamp(10.0, 32.0);
    }

    /// Resets horizontal and vertical zoom to defaults (48 px/beat, 15 px/row).
    pub fn reset_zoom(&mut self) {
        self.pixels_per_beat = 48.0;
        self.row_height = 15.0;
    }
}

impl Default for PianoRollState {
    fn default() -> Self {
        Self {
            pixels_per_beat: 48.0,
            row_height: 15.0,
            lowest_pitch: 36, // C2..B5
            scale_lock: true,
            chord_stamp: None,
            default_duration: 0.5,
            hovered: false,
            drag_note: None,
            auditioning_notes: Vec::new(),
            mutate_seed: 0x1357_9BDF,
        }
    }
}

#[derive(Default)]
pub struct PianoRollActions {
    pub sync_project: bool,
    pub push_undo: Option<Project>,
    pub commands: Vec<EngineCommand>,
}

#[allow(clippy::too_many_arguments)]
pub fn show_piano_roll(
    ui: &mut Ui,
    state: &mut PianoRollState,
    project: &mut Project,
    track_idx: usize,
    clip_id: Option<u64>,
    playhead_beat: f64,
    grid: &mut GridSnap,
) -> PianoRollActions {
    let mut act = PianoRollActions::default();
    state.hovered = ui.rect_contains_pointer(ui.max_rect());
    if state.hovered {
        let (zoom_delta, ctrl_held, alt_held, scroll_y) = ui.input(|i| {
            (
                i.zoom_delta(),
                i.modifiers.ctrl || i.modifiers.command,
                i.modifiers.alt,
                i.smooth_scroll_delta.y,
            )
        });
        if (zoom_delta - 1.0).abs() > 1e-4 {
            state.zoom_by(zoom_delta);
        } else if scroll_y.abs() > 0.5 {
            let factor = (1.0 + scroll_y * 0.003).clamp(0.75, 1.35);
            if ctrl_held {
                state.zoom_by(factor);
                ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
            } else if alt_held {
                state.zoom_vertical_by(factor);
                ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
            }
        }
    }

    let Some(track) = project.tracks.get(track_idx) else {
        ui.label("Select an instrument track to edit MIDI.");
        return act;
    };

    // Find target MIDI clip on selected track
    let clip_idx = clip_id
        .and_then(|id| {
            track
                .clips
                .iter()
                .position(|c| c.id == id && matches!(c.content, ClipContent::Midi(_)))
        })
        .or_else(|| {
            track
                .clips
                .iter()
                .position(|c| matches!(c.content, ClipContent::Midi(_)))
        });

    let Some(c_idx) = clip_idx else {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("No MIDI clip on this track yet.").color(TEXT_MUTED));
            if ui.button("+ Create 4-Bar MIDI Clip").clicked() {
                act.push_undo = Some(project.clone());
                let cid = project.alloc_id();
                project.tracks[track_idx].clips.push(midnight_model::Clip {
                    id: cid,
                    name: "MIDI Clip".to_string(),
                    start_beat: 0.0,
                    length_beats: 16.0,
                    offset_beats: 0.0,
                    loop_clip: true,
                    color: None,
                    content: ClipContent::Midi(midnight_model::MidiClip::default()),
                });
                act.sync_project = true;
            }
        });
        return act;
    };

    // Toolbar
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!(
                "PIANO ROLL — {}",
                project.tracks[track_idx].clips[c_idx].name
            ))
            .size(11.0)
            .strong()
            .color(ACCENT_CYAN),
        );
        ui.separator();

        egui::ComboBox::from_id_salt("pr_grid_snap")
            .width(68.0)
            .selected_text(grid.name())
            .show_ui(ui, |ui| {
                for g in GridSnap::ALL {
                    ui.selectable_value(grid, g, g.name());
                }
            });

        if pill_toggle(ui, "Scale Lock", state.scale_lock, ACCENT_VIOLET).clicked() {
            state.scale_lock = !state.scale_lock;
        }

        let stamp_label = state
            .chord_stamp
            .map(|c| format!("Stamp: {}", c.name()))
            .unwrap_or_else(|| "Stamp: Single".to_string());
        egui::ComboBox::from_id_salt("pr_chord_stamp")
            .width(105.0)
            .selected_text(stamp_label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.chord_stamp, None, "Single Note");
                for ck in ChordKind::ALL {
                    ui.selectable_value(&mut state.chord_stamp, Some(ck), ck.name());
                }
            });

        ui.separator();
        let mut transform_snap: Option<Project> = None;
        let quant_clicked = ui.small_button("Quantize").clicked();
        let hum_clicked = ui.small_button("Humanize").clicked();
        let strum_clicked = ui.small_button("Strum").clicked();
        let arp_up_clicked = ui.small_button("Arp Up").clicked();
        let arp_ud_clicked = ui.small_button("Arp U/D").clicked();
        let mutate_clicked = ui.small_button("Mutate").clicked();
        let oct_dn = ui.small_button("-12").clicked();
        let oct_up = ui.small_button("+12").clicked();

        ui.separator();
        if ui
            .small_button("−")
            .on_hover_text("Zoom Out (Ctrl+-)")
            .clicked()
        {
            state.zoom_by(1.0 / 1.25);
        }
        let zoom_pct = (state.pixels_per_beat / 48.0 * 100.0).round() as i32;
        if ui
            .small_button(format!("{zoom_pct}%"))
            .on_hover_text("Reset Zoom (Ctrl+0)")
            .clicked()
        {
            state.reset_zoom();
        }
        if ui
            .small_button("+")
            .on_hover_text("Zoom In (Ctrl++)")
            .clicked()
        {
            state.zoom_by(1.25);
        }

        if quant_clicked
            || hum_clicked
            || strum_clicked
            || arp_up_clicked
            || arp_ud_clicked
            || mutate_clicked
            || oct_dn
            || oct_up
        {
            transform_snap = Some(project.clone());
        }

        let root = project.root_note;
        let scale = project.scale;
        let mut next_id = project.next_id;
        if let ClipContent::Midi(mc) = &mut project.tracks[track_idx].clips[c_idx].content {
            if quant_clicked {
                quantize_notes(&mut mc.notes, *grid, 1.0);
                act.sync_project = true;
            }
            if hum_clicked {
                state.mutate_seed = state.mutate_seed.wrapping_add(17);
                humanize_notes(&mut mc.notes, 0.025, 0.14, state.mutate_seed);
                act.sync_project = true;
            }
            if strum_clicked {
                strum_notes(&mut mc.notes, 0.04);
                act.sync_project = true;
            }
            if arp_up_clicked {
                let step = grid.step_beats().unwrap_or(0.25);
                mc.notes = arpeggiate_notes(&mc.notes, step, ArpMode::Up, &mut next_id);
                act.sync_project = true;
            }
            if arp_ud_clicked {
                let step = grid.step_beats().unwrap_or(0.25);
                mc.notes = arpeggiate_notes(&mc.notes, step, ArpMode::UpDown, &mut next_id);
                act.sync_project = true;
            }
            if mutate_clicked {
                state.mutate_seed = state.mutate_seed.wrapping_add(31);
                mutate_melody_in_scale(&mut mc.notes, root, scale, 0.35, state.mutate_seed);
                act.sync_project = true;
            }
            if oct_dn {
                transpose_notes(&mut mc.notes, -12);
                act.sync_project = true;
            }
            if oct_up {
                transpose_notes(&mut mc.notes, 12);
                act.sync_project = true;
            }
        }
        project.next_id = next_id;
        if act.sync_project && transform_snap.is_some() {
            act.push_undo = transform_snap;
        }
    });

    // Release all audition notes if pointer was released
    if !state.auditioning_notes.is_empty() && !ui.input(|i| i.pointer.primary_down()) {
        for (aud_track, p) in state.auditioning_notes.drain(..) {
            act.commands.push(EngineCommand::AuditionNoteOff {
                track_idx: aud_track,
                note: p,
            });
        }
    }

    let clip_start = project.tracks[track_idx].clips[c_idx].start_beat;
    let clip_len = project.tracks[track_idx].clips[c_idx].length_beats.max(4.0);
    let ppb = state.pixels_per_beat.clamp(16.0, 240.0);
    let row_h = state.row_height;
    let num_rows = 48_usize; // 4 octaves visible
    let max_pitch = (state.lowest_pitch + num_rows as u8 - 1).min(127);

    let key_w = 54.0_f32;
    let vel_h = 52.0_f32;
    let grid_w = (clip_len as f32 * ppb).max(ui.available_width() - key_w - 20.0);
    let grid_h = num_rows as f32 * row_h;

    let root = project.root_note;
    let scale = project.scale;

    // Scrollable Pitch + Grid + Velocity Lane
    egui::ScrollArea::both()
        .id_salt("piano_roll_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // --- Left Piano Keys ---
                let (keys_rect, keys_resp) =
                    ui.allocate_exact_size(Vec2::new(key_w, grid_h), Sense::click_and_drag());
                let kp = ui.painter_at(keys_rect);
                for r in 0..num_rows {
                    let pitch = max_pitch.saturating_sub(r as u8);
                    let y = keys_rect.top() + r as f32 * row_h;
                    let kr = Rect::from_min_size(
                        Pos2::new(keys_rect.left(), y),
                        Vec2::new(key_w, row_h),
                    );
                    let is_black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
                    let in_sc = is_in_scale(pitch, root, scale);
                    let fill = if state.auditioning_notes.iter().any(|&(_, p)| p == pitch) {
                        ACCENT_CYAN
                    } else if is_black {
                        Color32::from_rgb(18, 22, 34)
                    } else {
                        Color32::from_rgb(44, 52, 74)
                    };
                    kp.rect_filled(kr, CornerRadius::ZERO, fill);
                    kp.rect_stroke(
                        kr,
                        CornerRadius::ZERO,
                        Stroke::new(0.5_f32, BG_DARKEST),
                        egui::StrokeKind::Inside,
                    );
                    if pitch.is_multiple_of(12) || in_sc {
                        let label_col = if pitch.is_multiple_of(12) {
                            TEXT_PRIMARY
                        } else {
                            TEXT_MUTED
                        };
                        kp.text(
                            kr.right_center() - Vec2::new(4.0, 0.0),
                            egui::Align2::RIGHT_CENTER,
                            midi_note_name(pitch),
                            FontId::monospace(9.5),
                            label_col,
                        );
                    }
                }
                if keys_resp.clicked() || keys_resp.drag_started() || keys_resp.dragged() {
                    if let Some(pos) = keys_resp.interact_pointer_pos() {
                        let row = ((pos.y - keys_rect.top()) / row_h).floor() as i32;
                        let pitch = (max_pitch as i32 - row).clamp(0, 127) as u8;
                        if state.auditioning_notes.as_slice() != [(track_idx, pitch)] {
                            for (prev_track, prev_p) in state.auditioning_notes.drain(..) {
                                act.commands.push(EngineCommand::AuditionNoteOff {
                                    track_idx: prev_track,
                                    note: prev_p,
                                });
                            }
                            act.commands.push(EngineCommand::AuditionNoteOn {
                                track_idx,
                                note: pitch,
                                velocity: 0.85,
                            });
                            state.auditioning_notes.push((track_idx, pitch));
                        }
                    }
                }

                // --- Main Note Grid ---
                let (grid_rect, grid_resp) =
                    ui.allocate_exact_size(Vec2::new(grid_w, grid_h), Sense::click_and_drag());
                let gp = ui.painter_at(grid_rect);
                gp.rect_filled(grid_rect, CornerRadius::ZERO, BG_DARKEST);

                // Row backgrounds (scale highlighting!)
                for r in 0..num_rows {
                    let pitch = max_pitch.saturating_sub(r as u8);
                    let y = grid_rect.top() + r as f32 * row_h;
                    let rr = Rect::from_min_size(
                        Pos2::new(grid_rect.left(), y),
                        Vec2::new(grid_w, row_h),
                    );
                    let in_sc = is_in_scale(pitch, root, scale);
                    let is_root = pitch % 12 == root.semitone();
                    let row_col = if is_root {
                        Color32::from_rgb(26, 33, 56)
                    } else if in_sc {
                        Color32::from_rgb(16, 21, 35)
                    } else {
                        Color32::from_rgb(10, 12, 19)
                    };
                    gp.rect_filled(rr, CornerRadius::ZERO, row_col);
                    gp.line_segment(
                        [
                            Pos2::new(grid_rect.left(), y + row_h),
                            Pos2::new(grid_rect.right(), y + row_h),
                        ],
                        Stroke::new(0.5_f32, Color32::from_rgb(22, 27, 42)),
                    );
                }

                // Vertical beat/step lines
                let total_steps = (clip_len / grid.step_beats().unwrap_or(0.25)).ceil() as i32;
                let step_b = grid.step_beats().unwrap_or(0.25);
                for s in 0..=total_steps {
                    let b = s as f64 * step_b;
                    let x = grid_rect.left() + b as f32 * ppb;
                    let is_bar = (b % 4.0).abs() < 1e-4;
                    let is_beat = (b % 1.0).abs() < 1e-4;
                    let col = if is_bar {
                        BORDER
                    } else if is_beat {
                        Color32::from_rgb(28, 36, 56)
                    } else {
                        Color32::from_rgb(18, 23, 36)
                    };
                    gp.line_segment(
                        [
                            Pos2::new(x, grid_rect.top()),
                            Pos2::new(x, grid_rect.bottom()),
                        ],
                        Stroke::new(if is_bar { 1.1 } else { 0.6_f32 }, col),
                    );
                }

                // Draw & interact with notes
                let mut note_to_delete: Option<u64> = None;
                let mut add_notes_request: Option<(u8, f64)> = None;

                if let ClipContent::Midi(mc) = &project.tracks[track_idx].clips[c_idx].content {
                    for note in &mc.notes {
                        if note.pitch < state.lowest_pitch || note.pitch > max_pitch {
                            continue;
                        }
                        let row = (max_pitch - note.pitch) as f32;
                        let nx = grid_rect.left() + note.start_beat as f32 * ppb;
                        let nw = (note.duration_beats as f32 * ppb).max(6.0);
                        let ny = grid_rect.top() + row * row_h + 1.0;
                        let nrect =
                            Rect::from_min_size(Pos2::new(nx, ny), Vec2::new(nw, row_h - 2.0));

                        let vel_alpha = 110 + (note.velocity * 145.0) as u8;
                        let ncol = Color32::from_rgba_unmultiplied(
                            ACCENT_CYAN.r(),
                            ACCENT_CYAN.g(),
                            ACCENT_CYAN.b(),
                            vel_alpha,
                        );
                        gp.rect_filled(nrect, CornerRadius::same(2), ncol);
                        gp.rect_stroke(
                            nrect,
                            CornerRadius::same(2),
                            Stroke::new(0.9_f32, TEXT_PRIMARY),
                            egui::StrokeKind::Inside,
                        );

                        let n_resp = ui.interact(
                            nrect,
                            ui.id().with(("pr_note", note.id)),
                            Sense::click_and_drag(),
                        );
                        if n_resp.secondary_clicked() {
                            note_to_delete = Some(note.id);
                        } else if n_resp.drag_started() {
                            act.push_undo = Some(project.clone());
                            let px = n_resp
                                .interact_pointer_pos()
                                .map(|p| p.x)
                                .unwrap_or(nrect.center().x);
                            let mode = if nrect.right() - px < 7.0 {
                                NoteDragMode::ResizeRight
                            } else {
                                NoteDragMode::Move
                            };
                            act.commands.push(EngineCommand::AuditionNoteOn {
                                track_idx,
                                note: note.pitch,
                                velocity: note.velocity,
                            });
                            state.drag_note = Some(NoteDrag {
                                track_idx,
                                note_id: note.id,
                                mode,
                                orig_start: note.start_beat,
                                orig_dur: note.duration_beats,
                                orig_pitch: note.pitch,
                                accum_dx: 0.0,
                                accum_dy: 0.0,
                                last_audition_pitch: note.pitch,
                            });
                        }
                    }
                }

                // Apply note drag
                if let Some(mut drag) = state.drag_note {
                    if ui.input(|i| i.pointer.primary_down()) {
                        let d = ui.input(|i| i.pointer.delta());
                        drag.accum_dx += d.x;
                        drag.accum_dy += d.y;
                        let db = (drag.accum_dx / ppb) as f64;
                        let dp = -(drag.accum_dy / row_h).round() as i32;

                        if let ClipContent::Midi(mc) =
                            &mut project.tracks[track_idx].clips[c_idx].content
                        {
                            if let Some(note) = mc.notes.iter_mut().find(|n| n.id == drag.note_id) {
                                match drag.mode {
                                    NoteDragMode::Move => {
                                        note.start_beat =
                                            grid.snap_beat((drag.orig_start + db).max(0.0));
                                        let raw_p =
                                            (drag.orig_pitch as i32 + dp).clamp(0, 127) as u8;
                                        note.pitch = if state.scale_lock {
                                            snap_to_scale(raw_p, root, scale)
                                        } else {
                                            raw_p
                                        };
                                        if note.pitch != drag.last_audition_pitch {
                                            act.commands.push(EngineCommand::AuditionNoteOff {
                                                track_idx,
                                                note: drag.last_audition_pitch,
                                            });
                                            act.commands.push(EngineCommand::AuditionNoteOn {
                                                track_idx,
                                                note: note.pitch,
                                                velocity: note.velocity,
                                            });
                                            drag.last_audition_pitch = note.pitch;
                                        }
                                    }
                                    NoteDragMode::ResizeRight => {
                                        let min_len = grid.step_beats().unwrap_or(0.125);
                                        note.duration_beats = grid
                                            .snap_beat((drag.orig_dur + db).max(min_len))
                                            .max(min_len);
                                        state.default_duration = note.duration_beats;
                                    }
                                }
                            }
                        }
                        state.drag_note = Some(drag);
                        act.sync_project = true;
                    } else {
                        act.commands.push(EngineCommand::AuditionNoteOff {
                            track_idx: drag.track_idx,
                            note: drag.last_audition_pitch,
                        });
                        state.drag_note = None;
                    }
                }

                // Click empty grid to draw note (or chord stamp)
                if grid_resp.clicked() {
                    if let Some(pos) = grid_resp.interact_pointer_pos() {
                        let b = ((pos.x - grid_rect.left()) / ppb).max(0.0) as f64;
                        let snapped_b = grid.floor_beat(b);
                        let row = ((pos.y - grid_rect.top()) / row_h).floor() as i32;
                        let raw_p = (max_pitch as i32 - row).clamp(0, 127) as u8;
                        let pitch = if state.scale_lock {
                            snap_to_scale(raw_p, root, scale)
                        } else {
                            raw_p
                        };
                        add_notes_request = Some((pitch, snapped_b));
                    }
                }

                if let Some(del_id) = note_to_delete {
                    act.push_undo = Some(project.clone());
                    if let ClipContent::Midi(mc) =
                        &mut project.tracks[track_idx].clips[c_idx].content
                    {
                        mc.notes.retain(|n| n.id != del_id);
                        act.sync_project = true;
                    }
                } else if let Some((pitch, start_b)) = add_notes_request {
                    act.push_undo = Some(project.clone());
                    let pitches = match state.chord_stamp {
                        Some(ck) => chord_notes(pitch, ck),
                        None => vec![pitch],
                    };
                    let mut next_id = project.next_id;
                    if let ClipContent::Midi(mc) =
                        &mut project.tracks[track_idx].clips[c_idx].content
                    {
                        for p in pitches {
                            let id = next_id;
                            next_id += 1;
                            mc.notes.push(MidiNote {
                                id,
                                pitch: p,
                                start_beat: start_b,
                                duration_beats: state.default_duration.max(0.125),
                                velocity: 0.85,
                            });
                            act.commands.push(EngineCommand::AuditionNoteOn {
                                track_idx,
                                note: p,
                                velocity: 0.85,
                            });
                            state.auditioning_notes.push((track_idx, p));
                        }
                        act.sync_project = true;
                    }
                    project.next_id = next_id;
                }

                // Playhead line over piano roll
                let local_ph = playhead_beat - clip_start;
                if local_ph >= 0.0 && local_ph <= clip_len {
                    let ph_x = grid_rect.left() + local_ph as f32 * ppb;
                    gp.line_segment(
                        [
                            Pos2::new(ph_x, grid_rect.top()),
                            Pos2::new(ph_x, grid_rect.bottom()),
                        ],
                        Stroke::new(1.5_f32, ACCENT_ROSE),
                    );
                }
            });

            // --- Synchronized Velocity Lane ---
            ui.horizontal(|ui| {
                let (vhdr, _) = ui.allocate_exact_size(Vec2::new(key_w, vel_h), Sense::hover());
                ui.painter().rect_filled(vhdr, CornerRadius::ZERO, BG_PANEL);
                ui.painter().text(
                    vhdr.center(),
                    egui::Align2::CENTER_CENTER,
                    "VEL",
                    FontId::monospace(10.0),
                    TEXT_MUTED,
                );

                let (vrect, vresp) =
                    ui.allocate_exact_size(Vec2::new(grid_w, vel_h), Sense::click_and_drag());
                let vp = ui.painter_at(vrect);
                vp.rect_filled(vrect, CornerRadius::ZERO, BG_CARD);
                vp.rect_stroke(
                    vrect,
                    CornerRadius::ZERO,
                    Stroke::new(0.8_f32, BORDER),
                    egui::StrokeKind::Inside,
                );

                if vresp.drag_started() || vresp.clicked() {
                    act.push_undo = Some(project.clone());
                }
                if let ClipContent::Midi(mc) = &mut project.tracks[track_idx].clips[c_idx].content {
                    if vresp.clicked() || vresp.dragged() {
                        if let Some(pos) = vresp.interact_pointer_pos() {
                            let target_b = ((pos.x - vrect.left()) / ppb).max(0.0) as f64;
                            let new_vel =
                                ((vrect.bottom() - pos.y) / vrect.height()).clamp(0.1, 1.0);
                            for note in &mut mc.notes {
                                if (note.start_beat - target_b).abs() < 0.35 {
                                    note.velocity = new_vel;
                                }
                            }
                            act.sync_project = true;
                        }
                    }

                    for note in &mc.notes {
                        let nx = vrect.left() + note.start_beat as f32 * ppb;
                        let h = note.velocity.clamp(0.05, 1.0) * (vrect.height() - 6.0);
                        let top = vrect.bottom() - h;
                        let col = if note.velocity > 0.85 {
                            ACCENT_AMBER
                        } else {
                            ACCENT_EMERALD
                        };
                        vp.line_segment(
                            [
                                Pos2::new(nx + 2.0, vrect.bottom()),
                                Pos2::new(nx + 2.0, top),
                            ],
                            Stroke::new(3.0_f32, col),
                        );
                        vp.circle_filled(Pos2::new(nx + 2.0, top), 3.0, TEXT_PRIMARY);
                    }
                }
            });
        });

    let _ = (BG_ELEVATED, ACCENT_VIOLET);
    act
}

#[cfg(test)]
mod tests {
    use super::PianoRollState;

    #[test]
    fn piano_roll_zoom_clamps_and_resets() {
        let mut st = PianoRollState::default();
        assert!((st.pixels_per_beat - 48.0).abs() < 1e-5);
        assert!((st.row_height - 15.0).abs() < 1e-5);
        st.zoom_by(10.0);
        assert!((st.pixels_per_beat - 240.0).abs() < 1e-5);
        st.zoom_by(0.01);
        assert!((st.pixels_per_beat - 16.0).abs() < 1e-5);
        st.zoom_vertical_by(10.0);
        assert!((st.row_height - 32.0).abs() < 1e-5);
        st.zoom_vertical_by(0.01);
        assert!((st.row_height - 10.0).abs() < 1e-5);
        st.reset_zoom();
        assert!((st.pixels_per_beat - 48.0).abs() < 1e-5);
        assert!((st.row_height - 15.0).abs() < 1e-5);
    }
}
