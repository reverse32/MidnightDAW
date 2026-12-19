//! Multi-track arrangement timeline with bar/loop ruler, live clip previews (MIDI, drum matrix,
//! i16 peak-mipmap waveforms), track freeze, and interactive automation lanes.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use midnight_dsp::synth::{InstrumentKind, InstrumentParams};
use midnight_engine::EngineCommand;
use midnight_model::{
    AudioAsset, AutomationTarget, Clip, ClipContent, GridSnap, MidiClip, Project, Track, TrackKind,
    MIPMAP_BLOCK_FRAMES,
};

use crate::theme::{
    badge_pill, color_from_rgb, instrument_accent, pill_toggle, ACCENT_AMBER, ACCENT_CYAN,
    ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET, BG_CARD, BG_DARKEST, BG_ELEVATED, BG_PANEL, BORDER,
    TEXT_MUTED, TEXT_PRIMARY,
};

pub struct TimelineState {
    pub pixels_per_beat: f32,
    pub scroll_x_beats: f32,
    pub hovered: bool,
    drag_clip: Option<ClipDrag>,
    drag_auto_pt: Option<(usize, AutomationTarget, usize)>,
    drag_loop_edge: Option<bool>, // Some(true) = start, Some(false) = end
}

#[derive(Clone, Copy)]
enum ClipDragMode {
    Move,
    ResizeRight,
    FadeIn,
    FadeOut,
}

#[derive(Clone, Copy)]
struct ClipDrag {
    track_idx: usize,
    clip_idx: usize,
    mode: ClipDragMode,
    orig_start: f64,
    orig_len: f64,
    orig_fade: f64,
    accum_dx: f32,
}

impl TimelineState {
    /// Scales horizontal zoom (`pixels_per_beat`) within `[10.0, 96.0]`.
    pub fn zoom_by(&mut self, factor: f32) {
        self.pixels_per_beat = (self.pixels_per_beat * factor).clamp(10.0, 96.0);
    }

    /// Scales horizontal zoom while keeping `anchor_beat` anchored at `anchor_px`.
    pub fn zoom_at_beat(&mut self, factor: f32, anchor_beat: f32, anchor_px: f32) {
        self.pixels_per_beat = (self.pixels_per_beat * factor).clamp(10.0, 96.0);
        self.scroll_x_beats = (anchor_beat - anchor_px / self.pixels_per_beat).max(0.0);
    }

    /// Resets horizontal zoom to the default 28 px/beat.
    pub fn reset_zoom(&mut self) {
        self.pixels_per_beat = 28.0;
    }
}

fn handle_timeline_wheel(
    ui: &Ui,
    state: &mut TimelineState,
    rect: Rect,
    ppb: f32,
    allow_vertical_scroll_pan: bool,
) -> bool {
    let (zoom_delta, ctrl_held, shift_held, scroll_delta, pointer_x) = ui.input(|i| {
        (
            i.zoom_delta(),
            i.modifiers.ctrl || i.modifiers.command,
            i.modifiers.shift,
            i.smooth_scroll_delta,
            i.pointer.hover_pos().map(|p| p.x),
        )
    });
    if (zoom_delta - 1.0).abs() > 1e-4 {
        let anchor_px = pointer_x
            .map(|px| (px - rect.left()).max(0.0))
            .unwrap_or(0.0);
        let anchor_beat = state.scroll_x_beats + anchor_px / ppb;
        state.zoom_at_beat(zoom_delta, anchor_beat, anchor_px);
        true
    } else if ctrl_held && scroll_delta.y.abs() > 0.5 {
        let factor = (1.0 + scroll_delta.y * 0.003).clamp(0.75, 1.35);
        let anchor_px = pointer_x
            .map(|px| (px - rect.left()).max(0.0))
            .unwrap_or(0.0);
        let anchor_beat = state.scroll_x_beats + anchor_px / ppb;
        state.zoom_at_beat(factor, anchor_beat, anchor_px);
        true
    } else {
        let dx = if allow_vertical_scroll_pan || shift_held {
            scroll_delta.x + scroll_delta.y
        } else {
            scroll_delta.x
        };
        if dx.abs() > 0.5 {
            state.scroll_x_beats = (state.scroll_x_beats - dx / ppb).max(0.0);
        }
        false
    }
}

impl Default for TimelineState {
    fn default() -> Self {
        Self {
            pixels_per_beat: 28.0,
            scroll_x_beats: 0.0,
            hovered: false,
            drag_clip: None,
            drag_auto_pt: None,
            drag_loop_edge: None,
        }
    }
}

#[derive(Default)]
pub struct TimelineActions {
    pub sync_project: bool,
    pub push_undo: Option<Project>,
    pub commands: Vec<EngineCommand>,
    pub freeze_track: Option<usize>,
    pub unfreeze_track: Option<usize>,
    pub import_audio_for_track: Option<usize>,
    pub open_clip_editor: bool,
    pub copy_clip: Option<(usize, u64)>,
    pub duplicate_clip: bool,
    pub paste_clip: bool,
    pub paste_clip_at: Option<(usize, f64)>,
    pub paste_clip_new_track: bool,
    pub open_playground: bool,
    pub deleted_track: Option<usize>,
}

#[allow(clippy::too_many_arguments)]
pub fn show_timeline(
    ui: &mut Ui,
    state: &mut TimelineState,
    project: &mut Project,
    assets: &HashMap<u64, Arc<AudioAsset>>,
    selected_track: &mut usize,
    selected_clip: &mut Option<(usize, u64)>,
    playhead_beat: f64,
    track_peaks: &[f32],
    grid: GridSnap,
    clipboard_clip_name: Option<&str>,
) -> TimelineActions {
    let mut act = TimelineActions::default();
    state.hovered = ui.rect_contains_pointer(ui.max_rect());
    let mut wheel_zoomed = false;
    let header_w = 248.0_f32;
    let ruler_h = 26.0_f32;
    let ppb = state.pixels_per_beat.clamp(10.0, 96.0);

    // Top timeline toolbar
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("ARRANGEMENT")
                .size(11.0)
                .strong()
                .color(TEXT_MUTED),
        );
        ui.separator();

        ui.menu_button("+ Add Track ▾", |ui| {
            ui.label(
                egui::RichText::new("Software Instruments (7)")
                    .size(10.0)
                    .color(TEXT_MUTED),
            );
            for kind in InstrumentKind::ALL {
                let k_col = instrument_accent(kind);
                if ui
                    .button(egui::RichText::new(format!("● {}", kind.name())).color(k_col))
                    .clicked()
                {
                    act.push_undo = Some(project.clone());
                    let id = project.alloc_id();
                    let idx = project.tracks.len();
                    project.tracks.push(Track::new_instrument(
                        id,
                        format!("{} {}", kind.short_name(), idx + 1),
                        kind.accent_rgb(),
                        kind.default_params(),
                    ));
                    *selected_track = idx;
                    act.sync_project = true;
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui
                .button(egui::RichText::new("∿ Audio Track").color(ACCENT_EMERALD))
                .clicked()
            {
                act.push_undo = Some(project.clone());
                let id = project.alloc_id();
                let idx = project.tracks.len();
                project.tracks.push(Track::new_audio(
                    id,
                    format!("Audio {}", idx + 1),
                    [52, 211, 153],
                ));
                *selected_track = idx;
                act.sync_project = true;
                ui.close_menu();
            }
        });

        if ui.small_button("+ Audio").clicked() {
            act.push_undo = Some(project.clone());
            let id = project.alloc_id();
            let idx = project.tracks.len();
            project.tracks.push(Track::new_audio(
                id,
                format!("Audio {}", idx + 1),
                [52, 211, 153],
            ));
            *selected_track = idx;
            act.sync_project = true;
        }

        ui.separator();
        let has_sel_clip = selected_clip.is_some();
        if ui
            .add_enabled(has_sel_clip, egui::Button::new("📋 Copy").small())
            .on_hover_text("Copy selected clip / recording (Ctrl+C)")
            .clicked()
        {
            if let Some(sc) = *selected_clip {
                act.copy_clip = Some(sc);
            }
        }
        let has_cb = clipboard_clip_name.is_some();
        let paste_btn = egui::Button::new(
            egui::RichText::new(if let Some(cb) = clipboard_clip_name {
                format!("📌 Paste ({cb})")
            } else {
                "📌 Paste".to_string()
            })
            .size(11.0)
            .color(if has_cb { BG_DARKEST } else { TEXT_MUTED }),
        )
        .fill(if has_cb { ACCENT_EMERALD } else { BG_CARD })
        .small();
        if ui
            .add_enabled(has_cb, paste_btn)
            .on_hover_text(
                "Paste copied recording or clip at next non-overlapping position (Ctrl+V)",
            )
            .clicked()
        {
            act.paste_clip = true;
        }
        if ui
            .add_enabled(has_sel_clip, egui::Button::new("⧉ Dup").small())
            .on_hover_text("Duplicate selected clip / recording (Ctrl+D)")
            .clicked()
        {
            act.duplicate_clip = true;
        }
        let total_clips: usize = project.tracks.iter().map(|t| t.clips.len()).sum();
        badge_pill(ui, &format!("Clips: {total_clips}"), ACCENT_CYAN);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("+")
                .on_hover_text("Zoom In (Ctrl++)")
                .clicked()
            {
                state.zoom_by(1.25);
            }
            ui.add(egui::Slider::new(&mut state.pixels_per_beat, 10.0..=96.0).show_value(false));
            if ui
                .small_button("−")
                .on_hover_text("Zoom Out (Ctrl+-)")
                .clicked()
            {
                state.zoom_by(1.0 / 1.25);
            }
            if ui
                .small_button("Zoom")
                .on_hover_text("Reset Zoom (Ctrl+0)")
                .clicked()
            {
                state.reset_zoom();
            }
            ui.label(
                egui::RichText::new(format!(
                    "Loop: {:.0}–{:.0} b",
                    project.loop_start_beat, project.loop_end_beat
                ))
                .size(11.0)
                .color(TEXT_MUTED),
            );
        });
    });

    ui.separator();

    // Ruler Row
    let avail_w = ui.available_width().max(header_w + 200.0);
    let canvas_w = (avail_w - header_w - 6.0).max(160.0);

    ui.horizontal(|ui| {
        let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(header_w, ruler_h), Sense::hover());
        ui.painter()
            .rect_filled(hdr_rect, CornerRadius::same(3), BG_PANEL);
        ui.painter().text(
            hdr_rect.left_center() + Vec2::new(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            "TRACKS",
            FontId::proportional(11.0),
            TEXT_MUTED,
        );

        let (ruler_rect, ruler_resp) =
            ui.allocate_exact_size(Vec2::new(canvas_w, ruler_h), Sense::click_and_drag());
        let painter = ui.painter_at(ruler_rect);
        painter.rect_filled(ruler_rect, CornerRadius::same(3), BG_DARKEST);

        // Handle wheel zoom (Ctrl+Wheel) or horizontal scroll over ruler
        if ruler_resp.hovered() {
            wheel_zoomed |= handle_timeline_wheel(ui, state, ruler_rect, ppb, true);
        }

        // Click/drag ruler to scrub playhead
        if ruler_resp.clicked() || ruler_resp.dragged() {
            if let Some(pos) = ruler_resp.interact_pointer_pos() {
                let beat =
                    ((pos.x - ruler_rect.left()) / ppb + state.scroll_x_beats).max(0.0) as f64;
                let snapped = if ui.input(|i| i.modifiers.shift) {
                    beat
                } else {
                    grid.snap_beat(beat)
                };
                act.commands.push(EngineCommand::SeekBeat(snapped));
            }
        }

        // Loop bar highlight + draggable loop start/end handles
        if project.loop_enabled {
            let lx0 =
                ruler_rect.left() + (project.loop_start_beat as f32 - state.scroll_x_beats) * ppb;
            let lx1 =
                ruler_rect.left() + (project.loop_end_beat as f32 - state.scroll_x_beats) * ppb;
            let lrect = Rect::from_min_max(
                Pos2::new(lx0.max(ruler_rect.left()), ruler_rect.top() + 2.0),
                Pos2::new(lx1.min(ruler_rect.right()), ruler_rect.top() + 9.0),
            );
            if lrect.width() > 2.0 {
                painter.rect_filled(lrect, CornerRadius::same(2), ACCENT_CYAN);
            }

            let h_start = Rect::from_center_size(
                Pos2::new(lx0, ruler_rect.top() + 6.0),
                Vec2::new(12.0, 14.0),
            );
            let h_end = Rect::from_center_size(
                Pos2::new(lx1, ruler_rect.top() + 6.0),
                Vec2::new(12.0, 14.0),
            );
            let hs_resp = ui.interact(h_start, ui.id().with("loop_start_handle"), Sense::drag());
            let he_resp = ui.interact(h_end, ui.id().with("loop_end_handle"), Sense::drag());
            if hs_resp.drag_started() {
                state.drag_loop_edge = Some(true);
            } else if he_resp.drag_started() {
                state.drag_loop_edge = Some(false);
            }
            if let Some(is_start) = state.drag_loop_edge {
                if ui.input(|i| i.pointer.primary_down()) {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        let b = ((pos.x - ruler_rect.left()) / ppb + state.scroll_x_beats).max(0.0)
                            as f64;
                        let sb = grid.snap_beat(b);
                        if is_start {
                            project.loop_start_beat = sb.min(project.loop_end_beat - 1.0).max(0.0);
                        } else {
                            project.loop_end_beat = sb.max(project.loop_start_beat + 1.0);
                        }
                        act.commands.push(EngineCommand::SetLoop {
                            enabled: project.loop_enabled,
                            start_beat: project.loop_start_beat,
                            end_beat: project.loop_end_beat,
                        });
                    }
                } else {
                    state.drag_loop_edge = None;
                }
            }
        }

        // Bar markers
        let first_bar = (state.scroll_x_beats / 4.0).floor().max(0.0) as i32;
        let vis_bars = (canvas_w / (ppb * 4.0)).ceil() as i32 + 2;
        for b in first_bar..=first_bar + vis_bars {
            let beat = (b * 4) as f32;
            let x = ruler_rect.left() + (beat - state.scroll_x_beats) * ppb;
            if x >= ruler_rect.left() && x <= ruler_rect.right() {
                painter.line_segment(
                    [
                        Pos2::new(x, ruler_rect.top() + 10.0),
                        Pos2::new(x, ruler_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, BORDER),
                );
                painter.text(
                    Pos2::new(x + 4.0, ruler_rect.center().y + 3.0),
                    egui::Align2::LEFT_CENTER,
                    format!("{}", b + 1),
                    FontId::monospace(10.5),
                    TEXT_MUTED,
                );
            }
        }

        // Playhead triangle
        let ph_x = ruler_rect.left() + (playhead_beat as f32 - state.scroll_x_beats) * ppb;
        if ph_x >= ruler_rect.left() && ph_x <= ruler_rect.right() {
            painter.circle_filled(Pos2::new(ph_x, ruler_rect.bottom() - 5.0), 4.5, ACCENT_ROSE);
        }
    });

    // Scrollable Tracks Area
    let mut track_to_delete: Option<usize> = None;
    let mut track_to_dup: Option<usize> = None;

    egui::ScrollArea::vertical()
        .id_salt("timeline_tracks_scroll")
        .show(ui, |ui| {
            let track_count = project.tracks.len();
            if track_count == 0 {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    egui::Frame::NONE
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(24, 18))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("✦ Ready for a New Project")
                                    .size(16.0)
                                    .strong()
                                    .color(ACCENT_CYAN),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(
                                    "Zero sound · Clean timeline. Pick any of the 7 instruments, open the tabbed Playground, or paste a copied recording.",
                                )
                                .size(12.0)
                                .color(TEXT_MUTED),
                            );
                            if let Some(cb_name) = clipboard_clip_name {
                                ui.add_space(10.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(format!(
                                                "📌 Paste Recording '{cb_name}' to Project (Ctrl+V)"
                                            ))
                                            .size(12.5)
                                            .strong()
                                            .color(BG_DARKEST),
                                        )
                                        .fill(ACCENT_EMERALD)
                                        .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    act.paste_clip = true;
                                }
                            }
                            ui.add_space(12.0);
                            ui.horizontal_wrapped(|ui| {
                                for kind in InstrumentKind::ALL {
                                    let k_col = instrument_accent(kind);
                                    if ui
                                        .button(
                                            egui::RichText::new(format!("+ {}", kind.short_name()))
                                                .color(k_col),
                                        )
                                        .clicked()
                                    {
                                        act.push_undo = Some(project.clone());
                                        let id = project.alloc_id();
                                        project.tracks.push(Track::new_instrument(
                                            id,
                                            format!("{} 1", kind.short_name()),
                                            kind.accent_rgb(),
                                            kind.default_params(),
                                        ));
                                        *selected_track = 0;
                                        act.sync_project = true;
                                    }
                                }
                                if ui
                                    .button(
                                        egui::RichText::new("+ Audio").color(ACCENT_EMERALD),
                                    )
                                    .clicked()
                                {
                                    act.push_undo = Some(project.clone());
                                    let id = project.alloc_id();
                                    project.tracks.push(Track::new_audio(
                                        id,
                                        "Audio 1",
                                        [52, 211, 153],
                                    ));
                                    *selected_track = 0;
                                    act.sync_project = true;
                                }
                                if pill_toggle(ui, "🎹 Open Playground", false, ACCENT_CYAN).clicked()
                                {
                                    act.open_playground = true;
                                }
                            });
                        });
                });
            }
            for t_idx in 0..track_count {
                let any_auto_vis = project.tracks[t_idx].automation.iter().any(|l| l.visible);
                let lane_h = if any_auto_vis { 112.0 } else { 70.0 };
                let is_selected = *selected_track == t_idx;

                ui.horizontal(|ui| {
                    // --- Left Track Header ---
                    let (hdr_rect, hdr_resp) =
                        ui.allocate_exact_size(Vec2::new(header_w, lane_h), Sense::click());
                    if hdr_resp.clicked() {
                        *selected_track = t_idx;
                    }
                    let mut picked_color: Option<[u8; 3]> = None;
                    hdr_resp.context_menu(|ui| {
                        ui.label(egui::RichText::new("Track Color").size(10.5).strong());
                        ui.horizontal(|ui| {
                            for rgb in Track::COLOR_PALETTE {
                                let col = color_from_rgb(rgb);
                                let (sw_r, sw_resp) =
                                    ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                                ui.painter().rect_filled(sw_r, CornerRadius::same(3), col);
                                if project.tracks[t_idx].color == rgb {
                                    ui.painter().rect_stroke(
                                        sw_r,
                                        CornerRadius::same(3),
                                        Stroke::new(1.5_f32, TEXT_PRIMARY),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if sw_resp.clicked() {
                                    picked_color = Some(rgb);
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                        if ui.button("Duplicate Track").clicked() {
                            track_to_dup = Some(t_idx);
                            ui.close_menu();
                        }
                        if track_count > 1 && ui.button("Delete Track").clicked() {
                            track_to_delete = Some(t_idx);
                            ui.close_menu();
                        }
                    });
                    if let Some(rgb) = picked_color {
                        act.push_undo = Some(project.clone());
                        project.tracks[t_idx].color = rgb;
                        act.sync_project = true;
                    }

                    let accent = color_from_rgb(project.tracks[t_idx].color);
                    let hdr_bg = if is_selected { BG_ELEVATED } else { BG_CARD };
                    ui.painter()
                        .rect_filled(hdr_rect, CornerRadius::same(4), hdr_bg);
                    ui.painter().rect_stroke(
                        hdr_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, if is_selected { accent } else { BORDER }),
                        egui::StrokeKind::Inside,
                    );
                    // Left color bar
                    ui.painter().rect_filled(
                        Rect::from_min_size(hdr_rect.min, Vec2::new(5.0, lane_h)),
                        CornerRadius::same(2),
                        accent,
                    );

                    // Track header widgets inside allocated rect (isolated child UI with vertical layout
                    // so parent horizontal cursor never shifts and lane_rect aligns with ruler_rect)
                    let pad_y = if any_auto_vis { 6.0 } else { 9.0 };
                    let inner_rect = Rect::from_min_max(
                        Pos2::new(hdr_rect.min.x + 12.0, hdr_rect.min.y + pad_y),
                        Pos2::new(hdr_rect.max.x - 8.0, hdr_rect.max.y - pad_y),
                    );
                    {
                        let mut hdr_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt(("track_hdr", project.tracks[t_idx].id))
                                .max_rect(inner_rect)
                                .layout(egui::Layout::top_down(egui::Align::LEFT)),
                        );
                        hdr_ui.set_clip_rect(inner_rect.intersect(ui.clip_rect()));
                        let t = &mut project.tracks[t_idx];
                        let inner_w = inner_rect.width();

                        // Row 1: Track name (left) + instrument/audio badge (flush right)
                        hdr_ui.horizontal(|ui| {
                            ui.set_width(inner_w);
                            let badge = match &t.kind {
                                TrackKind::Instrument(p) => p.kind_name(),
                                TrackKind::Audio => "Audio",
                            };
                            let mut name_edit = t.name.clone();
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut name_edit)
                                    .desired_width(132.0)
                                    .clip_text(true)
                                    .frame(false),
                            );
                            if resp.changed() {
                                t.name = name_edit;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(badge).size(9.5).color(accent),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        });

                        // Row 2: Track controls (left) + peak mini LED bar (flush right)
                        hdr_ui.horizontal(|ui| {
                            ui.set_width(inner_w);
                            if pill_toggle(ui, "M", t.mute, ACCENT_AMBER).clicked() {
                                t.mute = !t.mute;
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
                            if pill_toggle(ui, "S", t.solo, ACCENT_CYAN).clicked() {
                                t.solo = !t.solo;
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
                            let frozen = t.frozen_asset_id.is_some();
                            if pill_toggle(
                                ui,
                                if frozen { "❄" } else { "Frz" },
                                frozen,
                                ACCENT_EMERALD,
                            )
                            .on_hover_text("Freeze/Unfreeze track to compact i16 audio (saves CPU)")
                            .clicked()
                            {
                                if frozen {
                                    act.unfreeze_track = Some(t_idx);
                                } else {
                                    act.freeze_track = Some(t_idx);
                                }
                            }
                            let auto_on = t.automation.iter().any(|l| l.visible);
                            if pill_toggle(ui, "A", auto_on, ACCENT_VIOLET)
                                .on_hover_text("Toggle Automation Lane")
                                .clicked()
                            {
                                let next = !auto_on;
                                if let Some(l) = t.automation.first_mut() {
                                    l.visible = next;
                                }
                            }
                            if matches!(t.kind, TrackKind::Audio)
                                && ui
                                    .small_button("WAV")
                                    .on_hover_text("Import WAV onto track")
                                    .clicked()
                            {
                                act.import_audio_for_track = Some(t_idx);
                            }

                            // Peak mini LED bar aligned flush right
                            let pk = track_peaks
                                .get(t_idx)
                                .copied()
                                .unwrap_or(0.0)
                                .clamp(0.0, 1.0);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let (led_r, _) =
                                        ui.allocate_exact_size(Vec2::new(28.0, 8.0), Sense::hover());
                                    ui.painter()
                                        .rect_filled(led_r, CornerRadius::same(2), BG_DARKEST);
                                    if pk > 0.01 {
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(
                                                led_r.min,
                                                Vec2::new(led_r.width() * pk, led_r.height()),
                                            ),
                                            CornerRadius::same(2),
                                            if pk > 0.92 {
                                                ACCENT_ROSE
                                            } else {
                                                ACCENT_EMERALD
                                            },
                                        );
                                    }
                                },
                            );
                        });

                        if any_auto_vis {
                            hdr_ui.horizontal(|ui| {
                                ui.set_width(inner_w);
                                let mut target_idx =
                                    t.automation.iter().position(|l| l.visible).unwrap_or(0);
                                let cur_target = t.automation[target_idx].target;
                                egui::ComboBox::from_id_salt(format!("auto_t_{}", t.id))
                                    .width(124.0)
                                    .selected_text(cur_target.name())
                                    .show_ui(ui, |ui| {
                                        for cand in AutomationTarget::ALL {
                                            if ui
                                                .selectable_label(cur_target == cand, cand.name())
                                                .clicked()
                                            {
                                                for l in &mut t.automation {
                                                    l.visible = false;
                                                }
                                                if let Some(pos) = t
                                                    .automation
                                                    .iter()
                                                    .position(|l| l.target == cand)
                                                {
                                                    t.automation[pos].visible = true;
                                                    target_idx = pos;
                                                } else {
                                                    let mut nl =
                                                        midnight_model::AutomationLane::new(cand);
                                                    nl.visible = true;
                                                    t.automation.push(nl);
                                                    target_idx = t.automation.len() - 1;
                                                }
                                            }
                                        }
                                    });
                                let _ = target_idx;
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if track_count > 1 && ui.small_button("✕").clicked() {
                                            track_to_delete = Some(t_idx);
                                        }
                                        if ui.small_button("Dup").clicked() {
                                            track_to_dup = Some(t_idx);
                                        }
                                    },
                                );
                            });
                        }
                    }

                    // --- Right Track Lanes Canvas ---
                    let clip_area_h = if any_auto_vis { 68.0 } else { lane_h };
                    let (lane_rect, lane_resp) = ui
                        .allocate_exact_size(Vec2::new(canvas_w, lane_h), Sense::click_and_drag());

                    let clip_bg_rect =
                        Rect::from_min_size(lane_rect.min, Vec2::new(canvas_w, clip_area_h));
                    let painter = ui.painter_at(lane_rect);
                    painter.rect_filled(lane_rect, CornerRadius::same(4), BG_DARKEST);
                    painter.rect_stroke(
                        lane_rect,
                        CornerRadius::same(4),
                        Stroke::new(
                            1.0_f32,
                            if is_selected {
                                accent.linear_multiply(0.45)
                            } else {
                                BORDER
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );

                    // Wheel horizontal zoom (Ctrl+Wheel) or scroll
                    if lane_resp.hovered() {
                        wheel_zoomed |= handle_timeline_wheel(ui, state, lane_rect, ppb, false);
                    }

                    // Beat grid lines
                    let first_beat = state.scroll_x_beats.floor().max(0.0) as i32;
                    let vis_beats = (canvas_w / ppb).ceil() as i32 + 2;
                    for bt in first_beat..=first_beat + vis_beats {
                        let x = lane_rect.left() + (bt as f32 - state.scroll_x_beats) * ppb;
                        if x >= lane_rect.left() && x <= lane_rect.right() {
                            let is_bar = bt % 4 == 0;
                            painter.line_segment(
                                [
                                    Pos2::new(x, lane_rect.top()),
                                    Pos2::new(x, lane_rect.bottom()),
                                ],
                                Stroke::new(
                                    if is_bar { 1.0 } else { 0.5_f32 },
                                    if is_bar {
                                        BORDER
                                    } else {
                                        Color32::from_rgb(20, 26, 40)
                                    },
                                ),
                            );
                        }
                    }

                    // Render Clips
                    let mut clip_action: Option<(usize, ClipCtxAction)> = None;
                    let num_clips = project.tracks[t_idx].clips.len();
                    for c_idx in 0..num_clips {
                        let clip = &project.tracks[t_idx].clips[c_idx];
                        let x0 = clip_bg_rect.left()
                            + (clip.start_beat as f32 - state.scroll_x_beats) * ppb;
                        let w = (clip.length_beats as f32 * ppb).max(8.0);
                        let crect = Rect::from_min_size(
                            Pos2::new(x0, clip_bg_rect.top() + 3.0),
                            Vec2::new(w, clip_area_h - 6.0),
                        );

                        if crect.right() >= clip_bg_rect.left()
                            && crect.left() <= clip_bg_rect.right()
                        {
                            let clip_sel = *selected_clip == Some((t_idx, clip.id));
                            let base_col = clip.color.map(color_from_rgb).unwrap_or(accent);
                            let fill = Color32::from_rgba_unmultiplied(
                                base_col.r(),
                                base_col.g(),
                                base_col.b(),
                                if clip_sel { 72 } else { 40 },
                            );
                            painter.rect_filled(crect, CornerRadius::same(4), fill);
                            // Header bar
                            let hdr =
                                Rect::from_min_size(crect.min, Vec2::new(crect.width(), 15.0));
                            painter.rect_filled(
                                hdr,
                                CornerRadius::same(3),
                                Color32::from_rgba_unmultiplied(
                                    base_col.r(),
                                    base_col.g(),
                                    base_col.b(),
                                    160,
                                ),
                            );
                            let clip_icon = match &clip.content {
                                ClipContent::Midi(_) => "♪ ",
                                ClipContent::Pattern(_) => "◉ ",
                                ClipContent::Audio(_) => "∿ ",
                            };
                            painter.text(
                                hdr.left_center() + Vec2::new(5.0, 0.0),
                                egui::Align2::LEFT_CENTER,
                                format!("{clip_icon}{}", clip.name),
                                FontId::proportional(10.5),
                                BG_DARKEST,
                            );

                            let preview_rect = Rect::from_min_max(
                                Pos2::new(crect.left() + 2.0, hdr.bottom() + 2.0),
                                Pos2::new(crect.right() - 2.0, crect.bottom() - 2.0),
                            );
                            if preview_rect.width() > 6.0 && preview_rect.height() > 6.0 {
                                draw_clip_preview(&painter, preview_rect, clip, assets, base_col);
                            }

                            if let ClipContent::Audio(ac) = &clip.content {
                                let fi_px = (ac.fade_in_beats as f32 * ppb)
                                    .clamp(0.0, crect.width() * 0.5);
                                let fo_px = (ac.fade_out_beats as f32 * ppb)
                                    .clamp(0.0, crect.width() * 0.5);
                                let fade_shade = Color32::from_rgba_unmultiplied(8, 12, 22, 145);
                                if fi_px > 1.5 {
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            Pos2::new(crect.left(), crect.top()),
                                            Pos2::new(crect.left() + fi_px, crect.top()),
                                            Pos2::new(crect.left(), crect.bottom()),
                                        ],
                                        fade_shade,
                                        Stroke::NONE,
                                    ));
                                    painter.line_segment(
                                        [
                                            Pos2::new(crect.left(), crect.bottom()),
                                            Pos2::new(crect.left() + fi_px, crect.top()),
                                        ],
                                        Stroke::new(1.1_f32, TEXT_PRIMARY),
                                    );
                                }
                                if fo_px > 1.5 {
                                    painter.add(egui::Shape::convex_polygon(
                                        vec![
                                            Pos2::new(crect.right() - fo_px, crect.top()),
                                            Pos2::new(crect.right(), crect.top()),
                                            Pos2::new(crect.right(), crect.bottom()),
                                        ],
                                        fade_shade,
                                        Stroke::NONE,
                                    ));
                                    painter.line_segment(
                                        [
                                            Pos2::new(crect.right() - fo_px, crect.top()),
                                            Pos2::new(crect.right(), crect.bottom()),
                                        ],
                                        Stroke::new(1.1_f32, TEXT_PRIMARY),
                                    );
                                }
                                // Top-corner fade handle markers
                                let h_in = Rect::from_center_size(
                                    Pos2::new(crect.left() + fi_px.max(3.0), crect.top() + 4.0),
                                    Vec2::splat(6.0),
                                );
                                let h_out = Rect::from_center_size(
                                    Pos2::new(crect.right() - fo_px.max(3.0), crect.top() + 4.0),
                                    Vec2::splat(6.0),
                                );
                                painter.rect_filled(h_in, CornerRadius::same(1), TEXT_PRIMARY);
                                painter.rect_filled(h_out, CornerRadius::same(1), TEXT_PRIMARY);
                            }

                            painter.rect_stroke(
                                crect,
                                CornerRadius::same(4),
                                Stroke::new(
                                    if clip_sel { 1.6 } else { 1.0_f32 },
                                    if clip_sel { TEXT_PRIMARY } else { base_col },
                                ),
                                egui::StrokeKind::Inside,
                            );
                        }

                        // Clip interaction
                        let hit_rect = crect.intersect(clip_bg_rect);
                        if hit_rect.width() > 4.0 && hit_rect.height() > 4.0 {
                            let c_resp = ui.interact(
                                hit_rect,
                                ui.id().with(("clip", t_idx, clip.id)),
                                Sense::click_and_drag(),
                            );
                            if c_resp.clicked() {
                                *selected_track = t_idx;
                                *selected_clip = Some((t_idx, clip.id));
                            }
                            if c_resp.double_clicked() {
                                *selected_track = t_idx;
                                *selected_clip = Some((t_idx, clip.id));
                                act.open_clip_editor = true;
                            }
                            if c_resp.drag_started() {
                                act.push_undo = Some(project.clone());
                                let pointer_pos = c_resp
                                    .interact_pointer_pos()
                                    .unwrap_or(crect.center());
                                let pointer_x = pointer_pos.x;
                                let pointer_y = pointer_pos.y;
                                let (mode, orig_fade) =
                                    if let ClipContent::Audio(ac) = &clip.content {
                                        let fi_x = crect.left() + (ac.fade_in_beats as f32 * ppb);
                                        let fo_x = crect.right() - (ac.fade_out_beats as f32 * ppb);
                                        if pointer_y - crect.top() <= 14.0
                                            && (pointer_x - fi_x).abs() <= 10.0
                                        {
                                            (ClipDragMode::FadeIn, ac.fade_in_beats)
                                        } else if pointer_y - crect.top() <= 14.0
                                            && (pointer_x - fo_x).abs() <= 10.0
                                        {
                                            (ClipDragMode::FadeOut, ac.fade_out_beats)
                                        } else if crect.right() - pointer_x < 10.0 {
                                            (ClipDragMode::ResizeRight, 0.0)
                                        } else {
                                            (ClipDragMode::Move, 0.0)
                                        }
                                    } else if crect.right() - pointer_x < 10.0 {
                                        (ClipDragMode::ResizeRight, 0.0)
                                    } else {
                                        (ClipDragMode::Move, 0.0)
                                    };
                                state.drag_clip = Some(ClipDrag {
                                    track_idx: t_idx,
                                    clip_idx: c_idx,
                                    mode,
                                    orig_start: clip.start_beat,
                                    orig_len: clip.length_beats,
                                    orig_fade,
                                    accum_dx: 0.0,
                                });
                            }
                            c_resp.context_menu(|ui| {
                                if ui.button("Open in Editor").clicked() {
                                    *selected_track = t_idx;
                                    *selected_clip = Some((t_idx, clip.id));
                                    act.open_clip_editor = true;
                                    ui.close_menu();
                                }
                                if ui.button("📋 Copy Clip / Recording (Ctrl+C)").clicked() {
                                    act.copy_clip = Some((t_idx, clip.id));
                                    ui.close_menu();
                                }
                                if let Some(cb) = clipboard_clip_name {
                                    if ui.button(format!("📌 Paste '{cb}' After (Ctrl+V)")).clicked() {
                                        *selected_track = t_idx;
                                        act.paste_clip_at =
                                            Some((t_idx, clip.start_beat + clip.length_beats));
                                        ui.close_menu();
                                    }
                                    if ui.button(format!("➕ Paste '{cb}' to New Track")).clicked() {
                                        act.paste_clip_new_track = true;
                                        ui.close_menu();
                                    }
                                }
                                if ui.button("⧉ Duplicate Clip (Ctrl+D)").clicked() {
                                    clip_action = Some((c_idx, ClipCtxAction::Duplicate));
                                    ui.close_menu();
                                }
                                if ui.button("Split at Playhead").clicked() {
                                    clip_action = Some((c_idx, ClipCtxAction::Split));
                                    ui.close_menu();
                                }
                                if ui.button("Delete Clip").clicked() {
                                    clip_action = Some((c_idx, ClipCtxAction::Delete));
                                    ui.close_menu();
                                }
                            });
                        }
                    }

                    // Apply clip drag if active on this track
                    if let Some(mut drag) = state.drag_clip {
                        if drag.track_idx == t_idx
                            && drag.clip_idx < project.tracks[t_idx].clips.len()
                        {
                            if ui.input(|i| i.pointer.primary_down()) {
                                let dx = ui.input(|i| i.pointer.delta().x);
                                drag.accum_dx += dx;
                                let d_beats = (drag.accum_dx / ppb) as f64;
                                let clip = &mut project.tracks[t_idx].clips[drag.clip_idx];
                                match drag.mode {
                                    ClipDragMode::Move => {
                                        clip.start_beat =
                                            grid.snap_beat((drag.orig_start + d_beats).max(0.0));
                                    }
                                    ClipDragMode::ResizeRight => {
                                        clip.length_beats = grid
                                            .snap_beat((drag.orig_len + d_beats).max(0.5))
                                            .max(0.5);
                                    }
                                    ClipDragMode::FadeIn => {
                                        if let ClipContent::Audio(ac) = &mut clip.content {
                                            let max_f =
                                                (clip.length_beats - ac.fade_out_beats).max(0.0);
                                            ac.fade_in_beats =
                                                (drag.orig_fade + d_beats).clamp(0.0, max_f);
                                        }
                                    }
                                    ClipDragMode::FadeOut => {
                                        if let ClipContent::Audio(ac) = &mut clip.content {
                                            let max_f =
                                                (clip.length_beats - ac.fade_in_beats).max(0.0);
                                            ac.fade_out_beats =
                                                (drag.orig_fade - d_beats).clamp(0.0, max_f);
                                        }
                                    }
                                }
                                state.drag_clip = Some(drag);
                                act.sync_project = true;
                            } else {
                                state.drag_clip = None;
                            }
                        }
                    }

                    // Handle clip context menu action
                    if let Some((c_idx, action)) = clip_action {
                        act.push_undo = Some(project.clone());
                        match action {
                            ClipCtxAction::Delete => {
                                project.tracks[t_idx].clips.remove(c_idx);
                                *selected_clip = None;
                            }
                            ClipCtxAction::Duplicate => {
                                let mut copy = project.tracks[t_idx].clips[c_idx].clone();
                                copy.id = project.alloc_id();
                                copy.start_beat += copy.length_beats;
                                project.tracks[t_idx].clips.push(copy);
                            }
                            ClipCtxAction::Split => {
                                let orig = &project.tracks[t_idx].clips[c_idx];
                                let split_b = playhead_beat;
                                if split_b > orig.start_beat + 0.25
                                    && split_b < orig.start_beat + orig.length_beats - 0.25
                                {
                                    let left_len = split_b - orig.start_beat;
                                    let right_len = orig.length_beats - left_len;
                                    let mut right_clip = orig.clone();
                                    right_clip.id = project.alloc_id();
                                    right_clip.start_beat = split_b;
                                    right_clip.length_beats = right_len;
                                    right_clip.offset_beats += left_len;
                                    project.tracks[t_idx].clips[c_idx].length_beats = left_len;
                                    project.tracks[t_idx].clips.push(right_clip);
                                }
                            }
                        }
                        act.sync_project = true;
                    }

                    // Empty lane right-click context menu for fast Paste & Clip creation
                    if let Some(cb) = clipboard_clip_name {
                        lane_resp.context_menu(|ui| {
                            if ui.button(format!("📌 Paste '{cb}' Here (Ctrl+V)")).clicked() {
                                let click_b = ui
                                    .input(|i| i.pointer.interact_pos())
                                    .map(|p| {
                                        ((p.x - clip_bg_rect.left()) / ppb + state.scroll_x_beats)
                                            .max(0.0) as f64
                                    })
                                    .unwrap_or(playhead_beat);
                                *selected_track = t_idx;
                                act.paste_clip_at = Some((t_idx, grid.snap_beat(click_b)));
                                ui.close_menu();
                            }
                            if ui.button(format!("➕ Paste '{cb}' to New Track")).clicked() {
                                act.paste_clip_new_track = true;
                                ui.close_menu();
                            }
                            if matches!(project.tracks[t_idx].kind, TrackKind::Audio)
                                && ui.button("Import WAV Audio...").clicked()
                            {
                                act.import_audio_for_track = Some(t_idx);
                                ui.close_menu();
                            }
                        });
                    }

                    // Double-click empty lane space to create a new 4-bar clip
                    if lane_resp.double_clicked() {
                        if let Some(pos) = lane_resp.interact_pointer_pos() {
                            if pos.y < clip_bg_rect.bottom() {
                                act.push_undo = Some(project.clone());
                                let click_b = ((pos.x - clip_bg_rect.left()) / ppb
                                    + state.scroll_x_beats)
                                    .max(0.0) as f64;
                                let snapped_bar = (click_b / 4.0).floor() * 4.0;
                                let cid = project.alloc_id();
                                let new_content = match &project.tracks[t_idx].kind {
                                    TrackKind::Instrument(p)
                                        if matches!(p.as_ref(), InstrumentParams::DrumKit(_)) =>
                                    {
                                        ClipContent::Pattern(Box::default())
                                    }
                                    _ => ClipContent::Midi(MidiClip::default()),
                                };
                                project.tracks[t_idx].clips.push(Clip {
                                    id: cid,
                                    name: "New Clip".to_string(),
                                    start_beat: snapped_bar,
                                    length_beats: 16.0,
                                    offset_beats: 0.0,
                                    loop_clip: true,
                                    color: None,
                                    content: new_content,
                                });
                                *selected_track = t_idx;
                                *selected_clip = Some((t_idx, cid));
                                act.sync_project = true;
                                act.open_clip_editor = true;
                            }
                        }
                    }

                    // Draw & edit visible Automation Lane at bottom of lane
                    if any_auto_vis {
                        let auto_rect = Rect::from_min_max(
                            Pos2::new(lane_rect.left(), clip_bg_rect.bottom() + 2.0),
                            lane_rect.right_bottom(),
                        );
                        painter.rect_filled(
                            auto_rect,
                            CornerRadius::same(2),
                            Color32::from_rgb(13, 17, 29),
                        );
                        if let Some(lane_pos) = project.tracks[t_idx]
                            .automation
                            .iter()
                            .position(|l| l.visible)
                        {
                            let target = project.tracks[t_idx].automation[lane_pos].target;
                            let lane = &mut project.tracks[t_idx].automation[lane_pos];
                            if lane.points.len() >= 2 {
                                let pts: Vec<Pos2> = lane
                                    .points
                                    .iter()
                                    .map(|pt| {
                                        let px = auto_rect.left()
                                            + (pt.beat as f32 - state.scroll_x_beats) * ppb;
                                        let py = auto_rect.bottom()
                                            - pt.value.clamp(0.0, 1.0) * (auto_rect.height() - 6.0)
                                            - 3.0;
                                        Pos2::new(px, py)
                                    })
                                    .collect();
                                painter.add(egui::Shape::line(
                                    pts.clone(),
                                    Stroke::new(1.5_f32, ACCENT_VIOLET),
                                ));
                                for p in pts {
                                    if auto_rect.contains(p) {
                                        painter.circle_filled(p, 3.5, TEXT_PRIMARY);
                                    }
                                }
                            } else {
                                for pt in &lane.points {
                                    let px = auto_rect.left()
                                        + (pt.beat as f32 - state.scroll_x_beats) * ppb;
                                    let py = auto_rect.bottom()
                                        - pt.value.clamp(0.0, 1.0) * (auto_rect.height() - 6.0)
                                        - 3.0;
                                    painter.circle_filled(Pos2::new(px, py), 3.5, ACCENT_VIOLET);
                                }
                            }

                            let a_resp = ui.interact(
                                auto_rect,
                                ui.id().with(("auto_canvas", t_idx)),
                                Sense::click_and_drag(),
                            );
                            if a_resp.clicked() {
                                if let Some(pos) = a_resp.interact_pointer_pos() {
                                    let b = ((pos.x - auto_rect.left()) / ppb
                                        + state.scroll_x_beats)
                                        .max(0.0)
                                        as f64;
                                    let val = ((auto_rect.bottom() - pos.y) / auto_rect.height())
                                        .clamp(0.0, 1.0);
                                    lane.points.push(midnight_model::AutomationPoint {
                                        beat: grid.snap_beat(b),
                                        value: val,
                                    });
                                    lane.sort_points();
                                    act.sync_project = true;
                                }
                            } else if a_resp.secondary_clicked() {
                                if let Some(pos) = a_resp.interact_pointer_pos() {
                                    let b = ((pos.x - auto_rect.left()) / ppb
                                        + state.scroll_x_beats)
                                        .max(0.0)
                                        as f64;
                                    if let Some((near_idx, _)) =
                                        lane.points.iter().enumerate().min_by(|(_, a), (_, c)| {
                                            (a.beat - b)
                                                .abs()
                                                .partial_cmp(&(c.beat - b).abs())
                                                .unwrap_or(std::cmp::Ordering::Equal)
                                        })
                                    {
                                        if (lane.points[near_idx].beat - b).abs() < 1.0 {
                                            lane.points.remove(near_idx);
                                            act.sync_project = true;
                                        }
                                    }
                                }
                            }
                            let _ = (target, state.drag_auto_pt);
                        }
                    }

                    // Playhead line over lane
                    let ph_x =
                        lane_rect.left() + (playhead_beat as f32 - state.scroll_x_beats) * ppb;
                    if ph_x >= lane_rect.left() && ph_x <= lane_rect.right() {
                        painter.line_segment(
                            [
                                Pos2::new(ph_x, lane_rect.top()),
                                Pos2::new(ph_x, lane_rect.bottom()),
                            ],
                            Stroke::new(1.5_f32, ACCENT_ROSE),
                        );
                    }
                });
            }
        });

    // Horizontal Timeline Overview Minimap & Scrollbar
    ui.add_space(4.0);
    let mini_h = 22.0_f32;
    let vis_beats = (canvas_w / ppb).max(1.0);
    let total_beats = (project.arrangement_end_beats() as f32 + 16.0)
        .max(state.scroll_x_beats + vis_beats)
        .max(64.0);
    ui.horizontal(|ui| {
        let (ov_hdr, _) = ui.allocate_exact_size(Vec2::new(header_w, mini_h), Sense::hover());
        ui.painter()
            .rect_filled(ov_hdr, CornerRadius::same(3), BG_PANEL);
        let start_bar = (state.scroll_x_beats / 4.0).floor() as i32 + 1;
        let end_bar = ((state.scroll_x_beats + vis_beats) / 4.0).ceil() as i32;
        ui.painter().text(
            ov_hdr.left_center() + Vec2::new(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            format!("OVERVIEW  Bars {start_bar}–{end_bar}"),
            FontId::monospace(10.0),
            TEXT_MUTED,
        );

        let (mini_rect, mini_resp) =
            ui.allocate_exact_size(Vec2::new(canvas_w, mini_h), Sense::click_and_drag());
        let mp = ui.painter_at(mini_rect);
        mp.rect_filled(mini_rect, CornerRadius::same(3), BG_DARKEST);
        mp.rect_stroke(
            mini_rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );

        // Mini track clips across arrangement
        let n_tracks = project.tracks.len().max(1);
        let row_h = ((mini_rect.height() - 4.0) / n_tracks as f32).clamp(2.0, 6.0);
        for (ti, tr) in project.tracks.iter().enumerate() {
            let col = color_from_rgb(tr.color);
            let y = mini_rect.top() + 2.0 + ti as f32 * row_h;
            for clip in &tr.clips {
                let cx0 = mini_rect.left() + (clip.start_beat as f32 / total_beats) * canvas_w;
                let cx1 = mini_rect.left()
                    + ((clip.start_beat + clip.length_beats) as f32 / total_beats) * canvas_w;
                let cr = Rect::from_min_max(
                    Pos2::new(cx0.max(mini_rect.left()), y),
                    Pos2::new(
                        cx1.min(mini_rect.right()).max(cx0 + 2.0),
                        y + (row_h - 0.5).max(1.5),
                    ),
                );
                mp.rect_filled(
                    cr,
                    CornerRadius::same(1),
                    clip.color.map(color_from_rgb).unwrap_or(col),
                );
            }
        }

        // Loop range indicator on minimap
        if project.loop_enabled {
            let lx0 = mini_rect.left() + (project.loop_start_beat as f32 / total_beats) * canvas_w;
            let lx1 = mini_rect.left() + (project.loop_end_beat as f32 / total_beats) * canvas_w;
            mp.rect_filled(
                Rect::from_min_max(
                    Pos2::new(lx0.max(mini_rect.left()), mini_rect.top()),
                    Pos2::new(lx1.min(mini_rect.right()), mini_rect.top() + 2.5),
                ),
                CornerRadius::ZERO,
                ACCENT_CYAN,
            );
        }

        // Playhead marker on minimap
        let ph_mx = mini_rect.left() + (playhead_beat as f32 / total_beats) * canvas_w;
        if ph_mx >= mini_rect.left() && ph_mx <= mini_rect.right() {
            mp.line_segment(
                [
                    Pos2::new(ph_mx, mini_rect.top()),
                    Pos2::new(ph_mx, mini_rect.bottom()),
                ],
                Stroke::new(1.2_f32, ACCENT_ROSE),
            );
        }

        // Viewport thumb
        let vx0 = mini_rect.left() + (state.scroll_x_beats / total_beats) * canvas_w;
        let vw = ((vis_beats / total_beats) * canvas_w).clamp(14.0, canvas_w);
        let vx1 = (vx0 + vw).min(mini_rect.right());
        let thumb_rect = Rect::from_min_max(
            Pos2::new(vx0.max(mini_rect.left()), mini_rect.top() + 1.0),
            Pos2::new(vx1, mini_rect.bottom() - 1.0),
        );
        mp.rect_filled(
            thumb_rect,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(148, 163, 184, 38),
        );
        mp.rect_stroke(
            thumb_rect,
            CornerRadius::same(2),
            Stroke::new(1.0_f32, ACCENT_CYAN.linear_multiply(0.75)),
            egui::StrokeKind::Inside,
        );

        if mini_resp.clicked() || mini_resp.dragged() {
            if let Some(pos) = mini_resp.interact_pointer_pos() {
                let norm = ((pos.x - mini_rect.left()) / canvas_w).clamp(0.0, 1.0);
                let center_beat = norm * total_beats;
                let max_scroll = (total_beats - vis_beats).max(0.0);
                state.scroll_x_beats = (center_beat - vis_beats * 0.5).clamp(0.0, max_scroll);
            }
        }
    });

    if let Some(idx) = track_to_dup {
        act.push_undo = Some(project.clone());
        let mut copy = project.tracks[idx].clone();
        copy.id = project.alloc_id();
        copy.name = format!("{} Copy", copy.name);
        for c in &mut copy.clips {
            c.id = project.alloc_id();
        }
        project.tracks.insert(idx + 1, copy);
        *selected_track = idx + 1;
        act.sync_project = true;
    }
    if let Some(idx) = track_to_delete {
        if project.tracks.len() > 1 {
            act.push_undo = Some(project.clone());
            project.tracks.remove(idx);
            // Keep compressor sidechain references valid after track removal.
            for tr in &mut project.tracks {
                for slot in &mut tr.fx_chain {
                    if let midnight_dsp::fx::EffectParams::Compressor(ref mut cp) = slot.params {
                        cp.sidechain_track = match cp.sidechain_track {
                            Some(sc) if sc == idx => None,
                            Some(sc) if sc > idx => Some(sc - 1),
                            other => other,
                        };
                    }
                }
            }
            *selected_track = (*selected_track).min(project.tracks.len() - 1);
            *selected_clip = None;
            act.deleted_track = Some(idx);
            act.sync_project = true;
        }
    }

    if state.hovered && !wheel_zoomed {
        let zoom_delta = ui.input(|i| i.zoom_delta());
        if (zoom_delta - 1.0).abs() > 1e-4 {
            state.zoom_by(zoom_delta);
        }
    }

    act
}

#[derive(Clone, Copy)]
enum ClipCtxAction {
    Duplicate,
    Split,
    Delete,
}

fn draw_clip_preview(
    painter: &egui::Painter,
    rect: Rect,
    clip: &Clip,
    assets: &HashMap<u64, Arc<AudioAsset>>,
    color: Color32,
) {
    match &clip.content {
        ClipContent::Midi(mc) => {
            if mc.notes.is_empty() {
                return;
            }
            let min_p = mc.notes.iter().map(|n| n.pitch).min().unwrap_or(48) as f32 - 2.0;
            let max_p = mc.notes.iter().map(|n| n.pitch).max().unwrap_or(72) as f32 + 2.0;
            let span_p = (max_p - min_p).max(12.0);
            let total_len = clip.length_beats.max(0.5);
            let pat_len = mc.loop_length_beats();
            let repeats = if clip.loop_clip && pat_len > 0.0 && total_len > pat_len + 0.01 {
                (total_len / pat_len).ceil().min(32.0) as usize
            } else {
                1
            };
            for rep in 0..repeats {
                let rep_start = rep as f64 * pat_len;
                let note_col = if rep == 0 {
                    color
                } else {
                    color.linear_multiply(0.42)
                };
                if rep > 0 {
                    let sep_x = rect.left() + (rep_start as f32 / total_len as f32) * rect.width();
                    if sep_x > rect.left() && sep_x < rect.right() {
                        painter.line_segment(
                            [
                                Pos2::new(sep_x, rect.top()),
                                Pos2::new(sep_x, rect.bottom()),
                            ],
                            Stroke::new(0.8_f32, color.linear_multiply(0.45)),
                        );
                    }
                }
                for n in &mc.notes {
                    let abs_start = rep_start + n.start_beat;
                    if abs_start >= total_len {
                        continue;
                    }
                    let nx = rect.left() + (abs_start as f32 / total_len as f32) * rect.width();
                    let nw = ((n.duration_beats as f32 / total_len as f32) * rect.width()).max(2.0);
                    let ny = rect.bottom() - ((n.pitch as f32 - min_p) / span_p) * rect.height();
                    if nx <= rect.right() && nx + nw >= rect.left() {
                        let nr = Rect::from_min_size(
                            Pos2::new(
                                nx.max(rect.left()),
                                ny.clamp(rect.top(), rect.bottom() - 2.5),
                            ),
                            Vec2::new(nw.min(rect.right() - nx), 2.5),
                        );
                        painter.rect_filled(nr, CornerRadius::same(1), note_col);
                    }
                }
            }
        }
        ClipContent::Pattern(pat) => {
            let total_len = clip.length_beats.max(1.0);
            let pat_beats = 4.0_f64;
            let repeats = if clip.loop_clip && total_len > pat_beats + 0.01 {
                (total_len / pat_beats).ceil().min(16.0) as usize
            } else {
                1
            };
            let steps = 16;
            let row_h = rect.height() / pat.lanes.len() as f32;
            for rep in 0..repeats {
                let rep_start = rep as f64 * pat_beats;
                let dot_col = if rep == 0 {
                    color
                } else {
                    color.linear_multiply(0.45)
                };
                if rep > 0 {
                    let sep_x = rect.left() + (rep_start as f32 / total_len as f32) * rect.width();
                    if sep_x > rect.left() && sep_x < rect.right() {
                        painter.line_segment(
                            [
                                Pos2::new(sep_x, rect.top()),
                                Pos2::new(sep_x, rect.bottom()),
                            ],
                            Stroke::new(0.8_f32, color.linear_multiply(0.45)),
                        );
                    }
                }
                for (r, lane) in pat.lanes.iter().enumerate() {
                    let l_steps = lane.steps.max(1) as usize;
                    for s in 0..steps {
                        let step_b = rep_start + (s as f64 / steps as f64) * pat_beats;
                        if step_b >= total_len {
                            continue;
                        }
                        let vel = lane.velocities.get(s % l_steps).copied().unwrap_or(0);
                        if vel > 0 {
                            let cx = rect.left()
                                + ((step_b + 0.125) as f32 / total_len as f32) * rect.width();
                            let cy = rect.top() + (r as f32 + 0.5) * row_h;
                            if cx >= rect.left() && cx <= rect.right() {
                                painter.circle_filled(
                                    Pos2::new(cx, cy),
                                    (row_h * 0.35).clamp(1.2, 2.8),
                                    dot_col,
                                );
                            }
                        }
                    }
                }
            }
        }
        ClipContent::Audio(aref) => {
            if let Some(asset) = assets.get(&aref.asset_id) {
                let peaks = &asset.peak_mipmap;
                if peaks.is_empty() {
                    return;
                }
                let cy = rect.center().y;
                let half_h = rect.height() * 0.45;
                let cols = (rect.width() as usize).clamp(8, 240);
                let buckets_per_col = (peaks.len() as f32 / cols as f32).max(1.0);
                let _ = MIPMAP_BLOCK_FRAMES;
                for c in 0..cols {
                    let idx = ((c as f32 * buckets_per_col) as usize).min(peaks.len() - 1);
                    let (mn, mx) = peaks[idx];
                    let x = rect.left() + (c as f32 / cols as f32) * rect.width();
                    let y0 = cy - mx.clamp(0.0, 1.0) * half_h;
                    let y1 = cy - mn.clamp(-1.0, 0.0) * half_h;
                    painter.line_segment(
                        [Pos2::new(x, y0), Pos2::new(x, y1.max(y0 + 1.0))],
                        Stroke::new(1.0_f32, color),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TimelineState;

    #[test]
    fn timeline_zoom_clamps_and_resets() {
        let mut st = TimelineState::default();
        assert!((st.pixels_per_beat - 28.0).abs() < 1e-5);
        st.zoom_by(10.0);
        assert!((st.pixels_per_beat - 96.0).abs() < 1e-5);
        st.zoom_by(0.01);
        assert!((st.pixels_per_beat - 10.0).abs() < 1e-5);
        st.reset_zoom();
        assert!((st.pixels_per_beat - 28.0).abs() < 1e-5);
    }

    #[test]
    fn timeline_zoom_at_beat_preserves_cursor_beat() {
        let mut st = TimelineState {
            scroll_x_beats: 4.0,
            ..Default::default()
        };
        let anchor_px = 140.0;
        let anchor_beat = st.scroll_x_beats + anchor_px / st.pixels_per_beat;
        st.zoom_at_beat(1.5, anchor_beat, anchor_px);
        let new_anchor_beat = st.scroll_x_beats + anchor_px / st.pixels_per_beat;
        assert!((new_anchor_beat - anchor_beat).abs() < 1e-4);
    }
}
