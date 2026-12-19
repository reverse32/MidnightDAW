//! MidnightDAW visual theme and custom vector studio widgets (knobs, faders, meters, pills).

use core::f32::consts::{PI, TAU};
use std::ops::RangeInclusive;

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use midnight_dsp::synth::InstrumentKind;

pub const BG_DARKEST: Color32 = Color32::from_rgb(8, 11, 18);
pub const BG_PANEL: Color32 = Color32::from_rgb(14, 19, 31);
pub const BG_SURFACE: Color32 = Color32::from_rgb(18, 24, 39);
pub const BG_CARD: Color32 = Color32::from_rgb(21, 28, 46);
pub const BG_ELEVATED: Color32 = Color32::from_rgb(29, 38, 62);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(31, 41, 66);
pub const BORDER: Color32 = Color32::from_rgb(42, 55, 88);
pub const BORDER_BRIGHT: Color32 = Color32::from_rgb(66, 86, 132);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 189, 248);
pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(251, 191, 36);
pub const ACCENT_GOLD: Color32 = Color32::from_rgb(250, 204, 21);
pub const ACCENT_ORANGE: Color32 = Color32::from_rgb(251, 146, 60);
pub const ACCENT_TEAL: Color32 = Color32::from_rgb(45, 212, 191);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(251, 113, 133);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(234, 240, 252);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(138, 155, 186);

pub const fn instrument_accent(kind: InstrumentKind) -> Color32 {
    let rgb = kind.accent_rgb();
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

pub fn apply_midnight_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.window_fill = BG_PANEL;
    style.visuals.panel_fill = BG_DARKEST;
    style.visuals.faint_bg_color = BG_CARD;
    style.visuals.extreme_bg_color = Color32::from_rgb(5, 7, 12);
    style.visuals.code_bg_color = BG_CARD;
    style.visuals.override_text_color = Some(TEXT_PRIMARY);
    style.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 72);
    style.visuals.selection.stroke = Stroke::new(1.2_f32, ACCENT_CYAN);
    style.visuals.window_stroke = Stroke::new(1.0_f32, BORDER_BRIGHT);
    style.visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    style.visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(170),
    };

    let r = CornerRadius::same(5);
    style.visuals.widgets.noninteractive.bg_fill = BG_CARD;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    style.visuals.widgets.noninteractive.corner_radius = r;

    style.visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    style.visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.inactive.corner_radius = r;

    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(39, 52, 84);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.1_f32, ACCENT_CYAN);
    style.visuals.widgets.hovered.corner_radius = r;

    style.visuals.widgets.active.bg_fill = Color32::from_rgb(47, 63, 102);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.3_f32, ACCENT_VIOLET);
    style.visuals.widgets.active.corner_radius = r;

    style.spacing.item_spacing = Vec2::new(6.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.slider_width = 110.0;
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 6.0,
        handle_min_length: 22.0,
        bar_inner_margin: 2.0,
        bar_outer_margin: 1.0,
        floating: true,
        ..egui::style::ScrollStyle::floating()
    };

    ctx.set_style(style);
}

pub fn color_from_rgb(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Sleek studio pill toggle button (`M`, `S`, `❄`, `Loop`, `Eco`, etc.).
pub fn pill_toggle(ui: &mut Ui, text: &str, active: bool, active_color: Color32) -> Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(active_color.r(), active_color.g(), active_color.b(), 54)
    } else {
        BG_CARD
    };
    let stroke = if active {
        Stroke::new(1.2_f32, active_color)
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let text_color = if active { active_color } else { TEXT_MUTED };
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(11.5)
            .strong()
            .color(text_color),
    )
    .fill(fill)
    .stroke(stroke)
    .corner_radius(CornerRadius::same(10));
    ui.add(btn)
}

/// Studio tab button with subtle tinted active surface and crisp bottom accent bar.
pub fn studio_tab_button(ui: &mut Ui, text: &str, active: bool, accent: Color32) -> Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36)
    } else {
        BG_SURFACE
    };
    let stroke = if active {
        Stroke::new(1.1_f32, accent.linear_multiply(0.9))
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    };
    let text_col = if active { TEXT_PRIMARY } else { TEXT_MUTED };
    let resp = ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(11.5)
                .strong()
                .color(text_col),
        )
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(6)),
    );
    if active {
        let r = resp.rect;
        ui.painter().line_segment(
            [
                Pos2::new(r.left() + 6.0, r.bottom() - 1.5),
                Pos2::new(r.right() - 6.0, r.bottom() - 1.5),
            ],
            Stroke::new(2.2_f32, accent),
        );
    }
    resp
}

/// Compact studio status / count pill badge.
pub fn badge_pill(ui: &mut Ui, text: &str, color: Color32) {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, color.linear_multiply(0.65)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.0).strong().color(color));
        });
}

/// Dark studio hardware module card with a crisp colored top accent strip.
pub fn section_card(ui: &mut Ui, title: &str, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let frame_resp = egui::Frame::NONE
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 9,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 2.8, accent);
                    ui.label(egui::RichText::new(title).size(10.5).strong().color(accent));
                });
                ui.add_space(2.0);
                add_contents(ui);
            });
        });
    let r = frame_resp.response.rect;
    ui.painter().line_segment(
        [
            Pos2::new(r.left() + 6.0, r.top() + 1.0),
            Pos2::new(r.right() - 6.0, r.top() + 1.0),
        ],
        Stroke::new(2.0_f32, accent.linear_multiply(0.75)),
    );
}

/// Rotary vector studio knob with vertical drag, Shift fine-control, and double-click reset.
pub fn knob(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    accent: Color32,
    unit: &str,
) -> bool {
    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);

    let mut changed = false;
    ui.vertical(|ui| {
        ui.set_width(58.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(40.0, 38.0), Sense::click_and_drag());
            let resp = resp.on_hover_text(format!(
                "{label}: drag vertically · Shift = fine · Double-click = reset"
            ));

            if resp.double_clicked() {
                *value = default_val.clamp(min_v, max_v);
                changed = true;
            } else if resp.dragged() {
                let fine = ui.input(|i| i.modifiers.shift);
                let sens = if fine { 0.0015 } else { 0.0055 };
                let delta = -resp.drag_delta().y * sens * span;
                let next = (*value + delta).clamp(min_v, max_v);
                if (next - *value).abs() > 1e-6 {
                    *value = next;
                    changed = true;
                }
            }

            let norm = ((*value - min_v) / span).clamp(0.0, 1.0);
            let painter = ui.painter();
            let center = rect.center();
            let radius = 13.5;

            let start_angle = 0.75 * PI; // 135 deg (bottom-left)
            let sweep = 1.5 * PI; // 270 deg clockwise
            let is_bipolar = min_v < 0.0 && max_v > 0.0;

            // 11 radial silkscreen tick marks around the 270° sweep
            let tick_r_in = radius + 4.4;
            for i in 0..=10 {
                let t = i as f32 / 10.0;
                let a = start_angle + sweep * t;
                let major = i == 0 || i == 5 || i == 10;
                let tick_len = if major { 2.8 } else { 1.6 };
                let p0 = Pos2::new(
                    center.x + a.cos() * tick_r_in,
                    center.y + a.sin() * tick_r_in,
                );
                let p1 = Pos2::new(
                    center.x + a.cos() * (tick_r_in + tick_len),
                    center.y + a.sin() * (tick_r_in + tick_len),
                );
                let col = if major {
                    Color32::from_rgb(132, 146, 174)
                } else {
                    Color32::from_rgb(72, 84, 108)
                };
                painter.line_segment(
                    [p0, p1],
                    Stroke::new(if major { 1.2_f32 } else { 0.9_f32 }, col),
                );
            }

            // Recessed LED collar track
            let arc_r = radius + 2.8;
            draw_arc(
                painter,
                center,
                arc_r,
                start_angle,
                start_angle + sweep,
                Stroke::new(2.2_f32, Color32::from_rgb(10, 13, 20)),
            );
            if is_bipolar {
                let zero_norm = ((0.0 - min_v) / span).clamp(0.0, 1.0);
                let a0 = start_angle + sweep * zero_norm;
                let a1 = start_angle + sweep * norm;
                if (a1 - a0).abs() > 0.01 {
                    let (lo, hi) = if a0 < a1 { (a0, a1) } else { (a1, a0) };
                    draw_arc(painter, center, arc_r, lo, hi, Stroke::new(2.4_f32, accent));
                }
            } else if norm > 0.005 {
                draw_arc(
                    painter,
                    center,
                    arc_r,
                    start_angle,
                    start_angle + sweep * norm,
                    Stroke::new(2.4_f32, accent),
                );
            }

            // Offset soft dark drop shadow
            painter.circle_filled(
                center + Vec2::new(0.0, 2.0),
                radius + 1.1,
                Color32::from_black_alpha(125),
            );

            // Outer knurled skirt + 12 subtle grip notches
            painter.circle_filled(center, radius, Color32::from_rgb(15, 19, 28));
            for i in 0..12 {
                let a = (i as f32 / 12.0) * TAU;
                let k0 = Pos2::new(
                    center.x + a.cos() * (radius - 2.6),
                    center.y + a.sin() * (radius - 2.6),
                );
                let k1 = Pos2::new(
                    center.x + a.cos() * (radius - 0.3),
                    center.y + a.sin() * (radius - 0.3),
                );
                painter.line_segment(
                    [k0, k1],
                    Stroke::new(1.0_f32, Color32::from_rgb(42, 50, 68)),
                );
            }
            painter.circle_stroke(
                center,
                radius,
                Stroke::new(
                    1.0_f32,
                    if resp.hovered() || resp.dragged() {
                        accent
                    } else {
                        Color32::from_rgb(56, 66, 88)
                    },
                ),
            );

            // Machined inner aluminum/gunmetal top cap
            let cap_r = radius - 3.0;
            painter.circle_filled(center, cap_r, Color32::from_rgb(30, 37, 52));
            painter.circle_stroke(
                center,
                cap_r,
                Stroke::new(0.8_f32, Color32::from_rgb(48, 58, 78)),
            );

            // Top-left specular bevel crescent
            draw_arc(
                painter,
                center,
                cap_r - 1.0,
                PI * 0.98,
                PI * 1.62,
                Stroke::new(1.2_f32, Color32::from_white_alpha(30)),
            );

            // Crisp pointer bar + glowing tip dot on hover/drag
            let angle = start_angle + sweep * norm;
            let p_in = Pos2::new(
                center.x + angle.cos() * (radius * 0.25),
                center.y + angle.sin() * (radius * 0.25),
            );
            let tip = Pos2::new(
                center.x + angle.cos() * (radius - 2.0),
                center.y + angle.sin() * (radius - 2.0),
            );
            painter.line_segment([p_in, tip], Stroke::new(2.0_f32, TEXT_PRIMARY));
            if resp.hovered() || resp.dragged() {
                painter.circle_filled(
                    tip,
                    3.2,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 85),
                );
            }
            painter.circle_filled(tip, 1.7, accent);

            let val_text = if span >= 100.0 {
                format!("{:.0}{unit}", *value)
            } else if span >= 10.0 {
                format!("{:.1}{unit}", *value)
            } else {
                format!("{:.2}{unit}", *value)
            };

            ui.label(egui::RichText::new(label).size(10.5).color(TEXT_MUTED));
            ui.label(
                egui::RichText::new(val_text)
                    .size(10.0)
                    .monospace()
                    .color(TEXT_PRIMARY),
            );
        });
    });
    changed
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
) {
    let steps = 20;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_angle + (end_angle - start_angle) * t;
        pts.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(egui::Shape::line(pts, stroke));
}

/// Studio vertical channel fader (`-60..=+6 dB`, double-click resets to `0 dB`).
pub fn vertical_fader(ui: &mut Ui, value_db: &mut f32, height: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, height), Sense::click_and_drag());
    let mut changed = false;

    if resp.double_clicked() {
        *value_db = 0.0;
        changed = true;
    } else if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let sens = if fine { 0.08 } else { 0.35 };
        let next = (*value_db - resp.drag_delta().y * sens).clamp(-60.0, 6.0);
        if (next - *value_db).abs() > 1e-4 {
            *value_db = next;
            changed = true;
        }
    }

    let painter = ui.painter();
    let track_x = rect.center().x;
    let pad = 10.0;
    let top_y = rect.top() + pad;
    let bot_y = rect.bottom() - pad;
    let track_h = (bot_y - top_y).max(10.0);

    // Groove
    painter.rect_filled(
        Rect::from_center_size(rect.center(), Vec2::new(4.0, track_h)),
        CornerRadius::same(2),
        BG_DARKEST,
    );

    // 0 dB unity tick
    let zero_norm = (0.0 - (-60.0)) / 66.0;
    let zero_y = bot_y - zero_norm * track_h;
    painter.line_segment(
        [
            Pos2::new(track_x - 8.0, zero_y),
            Pos2::new(track_x + 8.0, zero_y),
        ],
        Stroke::new(1.0_f32, BORDER),
    );

    let norm = ((*value_db - (-60.0)) / 66.0).clamp(0.0, 1.0);
    let knob_y = bot_y - norm * track_h;

    // Active fill
    painter.line_segment(
        [Pos2::new(track_x, bot_y), Pos2::new(track_x, knob_y)],
        Stroke::new(3.0_f32, ACCENT_CYAN),
    );

    // Fader cap
    let cap = Rect::from_center_size(Pos2::new(track_x, knob_y), Vec2::new(20.0, 11.0));
    painter.rect_filled(cap, CornerRadius::same(3), BG_ELEVATED);
    painter.rect_stroke(
        cap,
        CornerRadius::same(3),
        Stroke::new(
            1.0_f32,
            if resp.hovered() || resp.dragged() {
                ACCENT_CYAN
            } else {
                TEXT_MUTED
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [
            Pos2::new(cap.left() + 3.0, knob_y),
            Pos2::new(cap.right() - 3.0, knob_y),
        ],
        Stroke::new(1.2_f32, TEXT_PRIMARY),
    );

    changed
}

/// Stereo LED peak meter (`-60..0 dBFS`) with green/amber/rose gradient and clip indicator.
pub fn stereo_meter_bar(
    ui: &mut Ui,
    peak_l_db: f32,
    peak_r_db: f32,
    clipped: bool,
    width: f32,
    height: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), BG_DARKEST);

    let clip_h = 5.0;
    let bar_top = rect.top() + clip_h + 2.0;
    let bar_h = (rect.bottom() - bar_top - 1.0).max(4.0);
    let ch_w = ((rect.width() - 3.0) * 0.5).max(3.0);

    // Clip LED
    let clip_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), clip_h));
    painter.rect_filled(
        clip_rect,
        CornerRadius::same(2),
        if clipped { ACCENT_ROSE } else { BG_CARD },
    );

    for (ch_idx, db) in [peak_l_db, peak_r_db].into_iter().enumerate() {
        let x0 = rect.left() + ch_idx as f32 * (ch_w + 3.0);
        let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        let segments = 12_usize;
        let seg_h = ((bar_h - (segments - 1) as f32) / segments as f32).max(1.0);
        let lit = (norm * segments as f32).ceil() as usize;
        for s in 0..segments {
            let y1 = rect.bottom() - 1.0 - s as f32 * (seg_h + 1.0);
            let y0 = (y1 - seg_h).max(bar_top);
            let seg_rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x0 + ch_w, y1));
            let col = if s < lit {
                if s >= 10 {
                    ACCENT_ROSE
                } else if s >= 8 {
                    ACCENT_AMBER
                } else {
                    ACCENT_EMERALD
                }
            } else {
                Color32::from_rgb(20, 26, 40)
            };
            painter.rect_filled(seg_rect, CornerRadius::same(1), col);
        }
    }
}

#[allow(dead_code)]
pub fn unused_tau_guard() -> f32 {
    TAU
}
