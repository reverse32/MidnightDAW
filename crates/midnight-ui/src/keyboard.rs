//! Collapsible 2-Octave On-Screen + QWERTY Musical Keyboard for instant live jamming.

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Key, Margin, Stroke, Ui};
use midnight_engine::EngineCommand;
use midnight_model::midi_note_name;

use crate::synth_widgets::{
    synth_keybed, KeybedConfig, CHASSIS_WELL, OLED_BG, SILKSCREEN, SILKSCREEN_DIM,
};
use crate::theme::ACCENT_CYAN;

pub struct KeyboardState {
    pub base_octave: i8,
    pressed_notes: HashMap<Key, (usize, u8)>,
    mouse_note: Option<(usize, u8)>,
    last_note_label: String,
}

impl Default for KeyboardState {
    fn default() -> Self {
        Self {
            base_octave: 3, // C3..B4
            pressed_notes: HashMap::new(),
            mouse_note: None,
            last_note_label: "READY".to_string(),
        }
    }
}

impl KeyboardState {
    /// Release all currently held QWERTY and mouse notes on the exact tracks that started them.
    pub fn release_all(&mut self) -> Vec<EngineCommand> {
        let mut cmds = Vec::new();
        for (_, (t_idx, note)) in self.pressed_notes.drain() {
            cmds.push(EngineCommand::AuditionNoteOff {
                track_idx: t_idx,
                note,
            });
        }
        if let Some((t_idx, note)) = self.mouse_note.take() {
            cmds.push(EngineCommand::AuditionNoteOff {
                track_idx: t_idx,
                note,
            });
        }
        cmds
    }
}

const KEY_MAP: [(Key, u8, &str); 24] = [
    (Key::Z, 0, "Z"),
    (Key::S, 1, "S"),
    (Key::X, 2, "X"),
    (Key::D, 3, "D"),
    (Key::C, 4, "C"),
    (Key::V, 5, "V"),
    (Key::G, 6, "G"),
    (Key::B, 7, "B"),
    (Key::H, 8, "H"),
    (Key::N, 9, "N"),
    (Key::J, 10, "J"),
    (Key::M, 11, "M"),
    (Key::Q, 12, "Q"),
    (Key::Num2, 13, "2"),
    (Key::W, 14, "W"),
    (Key::Num3, 15, "3"),
    (Key::E, 16, "E"),
    (Key::R, 17, "R"),
    (Key::Num5, 18, "5"),
    (Key::T, 19, "T"),
    (Key::Num6, 20, "6"),
    (Key::Y, 21, "Y"),
    (Key::Num7, 22, "7"),
    (Key::U, 23, "U"),
];

const ALL_KEY_LABELS: [(u8, &str); 24] = [
    (0, "Z"),
    (1, "S"),
    (2, "X"),
    (3, "D"),
    (4, "C"),
    (5, "V"),
    (6, "G"),
    (7, "B"),
    (8, "H"),
    (9, "N"),
    (10, "J"),
    (11, "M"),
    (12, "Q"),
    (13, "2"),
    (14, "W"),
    (15, "3"),
    (16, "E"),
    (17, "R"),
    (18, "5"),
    (19, "T"),
    (20, "6"),
    (21, "Y"),
    (22, "7"),
    (23, "U"),
];

pub fn show_keyboard_bar(
    ui: &mut Ui,
    ctx: &egui::Context,
    state: &mut KeyboardState,
    track_idx: usize,
) -> Vec<EngineCommand> {
    let mut cmds = Vec::new();
    let base_midi = ((state.base_octave as i32 + 1) * 12).clamp(12, 96) as u8;

    // Handle QWERTY keyboard input when no text input is focused
    if !ctx.wants_keyboard_input() {
        ctx.input(|i| {
            if i.key_pressed(Key::OpenBracket) {
                state.base_octave = (state.base_octave - 1).max(0);
            }
            if i.key_pressed(Key::CloseBracket) {
                state.base_octave = (state.base_octave + 1).min(6);
            }
            for &(key, offset, _) in &KEY_MAP {
                let note = (base_midi + offset).min(127);
                if i.key_down(key) && !state.pressed_notes.contains_key(&key) {
                    state.pressed_notes.insert(key, (track_idx, note));
                    state.last_note_label = midi_note_name(note);
                    cmds.push(EngineCommand::AuditionNoteOn {
                        track_idx,
                        note,
                        velocity: 0.85,
                    });
                } else if !i.key_down(key) {
                    if let Some((old_track, old_note)) = state.pressed_notes.remove(&key) {
                        cmds.push(EngineCommand::AuditionNoteOff {
                            track_idx: old_track,
                            note: old_note,
                        });
                    }
                }
            }
        });
    }

    ui.horizontal_top(|ui| {
        // Left recessed hardware octave & note display module
        egui::Frame::NONE
            .fill(CHASSIS_WELL)
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(10, 12, 18)))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(8, 8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(98.0);
                    ui.set_min_height(88.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("KEYS")
                                .size(10.0)
                                .monospace()
                                .strong()
                                .color(SILKSCREEN),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::Frame::NONE
                                .fill(OLED_BG)
                                .stroke(Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 56)))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(midi_note_name(base_midi))
                                            .size(10.0)
                                            .monospace()
                                            .strong()
                                            .color(ACCENT_CYAN),
                                    );
                                });
                        });
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .small_button("Oct −")
                            .on_hover_text("Octave down ([)")
                            .clicked()
                        {
                            state.base_octave = (state.base_octave - 1).max(0);
                        }
                        if ui
                            .small_button("Oct +")
                            .on_hover_text("Octave up (])")
                            .clicked()
                        {
                            state.base_octave = (state.base_octave + 1).min(6);
                        }
                    });

                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(OLED_BG)
                        .stroke(Stroke::new(0.8_f32, Color32::from_rgb(32, 40, 56)))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::symmetric(6, 3))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(format!("LAST: {}", state.last_note_label))
                                    .size(9.2)
                                    .monospace()
                                    .color(SILKSCREEN_DIM),
                            );
                        });
                });
            });

        ui.add_space(4.0);

        // Tall 3D Sculpted 2-Octave Keybed
        ui.vertical(|ui| {
            let max_w = ui.available_width().clamp(320.0, 1180.0);
            ui.set_max_width(max_w);
            let pressed: Vec<u8> = state.pressed_notes.values().map(|&(_, n)| n).collect();
            let mut mouse_n = state.mouse_note.map(|(_, n)| n);
            let (ons, offs) = synth_keybed(
                ui,
                KeybedConfig {
                    base_midi,
                    accent: ACCENT_CYAN,
                    velocity: 0.85,
                    key_labels: &ALL_KEY_LABELS,
                    height: 104.0,
                    scale_mask: None,
                },
                &pressed,
                &mut mouse_n,
                &mut state.last_note_label,
            );
            for note in offs {
                if let Some((prev_track, prev_note)) = state.mouse_note {
                    if prev_note == note {
                        cmds.push(EngineCommand::AuditionNoteOff {
                            track_idx: prev_track,
                            note: prev_note,
                        });
                        state.mouse_note = None;
                    }
                }
            }
            for (note, velocity) in ons {
                if let Some((prev_track, prev_note)) = state.mouse_note.take() {
                    cmds.push(EngineCommand::AuditionNoteOff {
                        track_idx: prev_track,
                        note: prev_note,
                    });
                }
                state.mouse_note = Some((track_idx, note));
                cmds.push(EngineCommand::AuditionNoteOn {
                    track_idx,
                    note,
                    velocity,
                });
            }
        });
    });

    cmds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_all_targets_original_tracks() {
        let mut kb = KeyboardState::default();
        kb.pressed_notes.insert(Key::Z, (0, 48));
        kb.pressed_notes.insert(Key::Q, (2, 60));
        kb.mouse_note = Some((1, 55));

        let cmds = kb.release_all();
        assert_eq!(cmds.len(), 3);
        assert!(kb.pressed_notes.is_empty());
        assert!(kb.mouse_note.is_none());

        let has = |ti: usize, n: u8| {
            cmds.iter().any(|c| {
                matches!(
                    c,
                    EngineCommand::AuditionNoteOff { track_idx, note }
                        if *track_idx == ti && *note == n
                )
            })
        };
        assert!(has(0, 48));
        assert!(has(2, 60));
        assert!(has(1, 55));
    }

    #[test]
    fn keyboard_bar_renders_tall_3d_keybed_cleanly() {
        let ctx = egui::Context::default();
        let mut kb = KeyboardState::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut bar_h = 0.0_f32;
        let out = ctx.run(raw_input, |ctx| {
            let panel = egui::TopBottomPanel::bottom("test_kb_panel").show(ctx, |ui| {
                let _ = show_keyboard_bar(ui, ctx, &mut kb, 0);
            });
            bar_h = panel.response.rect.height();
        });
        assert!(!out.shapes.is_empty(), "expected painted keyboard shapes");
        assert!(
            bar_h >= 104.0,
            "expected keyboard bar height >= 104.0, got {bar_h}"
        );
    }
}
