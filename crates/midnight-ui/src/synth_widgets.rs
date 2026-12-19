//! Realistic physical hardware synthesizer widgets rendered purely with `egui::Painter`.
//! Provides brushed anodized chassis with wood/silver/bumper end-cheeks, corner screws,
//! silkscreened signal-flow bays, knurled metallic rotary knobs, LED push-switches,
//! vector waveform/filter selectors, recessed OLED/CRT screens, authentic Hammond drawbars,
//! beveled drum pads, 3D ribbed performance wheels, and a 3D ivory/ebony keybed.

use core::f32::consts::{PI, TAU};
use std::ops::RangeInclusive;

use egui::{
    Color32, CornerRadius, FontId, Margin, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2,
};
use midnight_dsp::envelope::AdsrParams;
use midnight_dsp::filter::FilterMode;
use midnight_dsp::osc::Waveform;
use midnight_dsp::synth::{FmAlgorithm, InstrumentKind};
use midnight_model::midi_note_name;

// Hardware charcoal / anodized steel palette
pub const CHASSIS_METAL: Color32 = Color32::from_rgb(20, 24, 33);
pub const CHASSIS_WELL: Color32 = Color32::from_rgb(14, 17, 24);
pub const CHASSIS_PANEL_DARK: Color32 = Color32::from_rgb(16, 20, 28);
pub const OLED_BG: Color32 = Color32::from_rgb(5, 9, 13);
pub const SILKSCREEN: Color32 = Color32::from_rgb(168, 179, 200);
pub const SILKSCREEN_DIM: Color32 = Color32::from_rgb(104, 117, 142);
pub const FELT_CRIMSON: Color32 = Color32::from_rgb(122, 22, 34);

const TEXT_BRIGHT: Color32 = Color32::from_rgb(236, 241, 252);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardwareFinish {
    WalnutWood,
    BrushedSilver,
    MatteBumper,
}

pub const fn finish_for_instrument(kind: InstrumentKind) -> HardwareFinish {
    match kind {
        InstrumentKind::PolySynth
        | InstrumentKind::PlaygroundSynth
        | InstrumentKind::DrawbarOrgan
        | InstrumentKind::AcousticKeys => HardwareFinish::WalnutWood,
        InstrumentKind::FmPluck | InstrumentKind::AcidBass => HardwareFinish::BrushedSilver,
        InstrumentKind::DrumKit => HardwareFinish::MatteBumper,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnobSize {
    Small,
    Medium,
    Large,
}

impl KnobSize {
    const fn col_width(self) -> f32 {
        match self {
            Self::Small => 54.0,
            Self::Medium => 62.0,
            Self::Large => 78.0,
        }
    }

    const fn alloc_size(self) -> Vec2 {
        match self {
            Self::Small => Vec2::new(38.0, 36.0),
            Self::Medium => Vec2::new(46.0, 44.0),
            Self::Large => Vec2::new(62.0, 60.0),
        }
    }

    const fn radius(self) -> f32 {
        match self {
            Self::Small => 12.5,
            Self::Medium => 15.5,
            Self::Large => 22.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawbarCapStyle {
    Brown,
    Ivory,
    Black,
}

/// Configuration for the recessed OLED patch screen.
pub struct OledPatchInfo<'a> {
    pub patch_num: usize,
    pub patch_name: &'a str,
    pub subtitle: &'a str,
    pub active_voices: usize,
    pub max_voices: usize,
    pub accent: Color32,
    pub width: f32,
}

/// Configuration for a beveled hardware drum pad.
pub struct DrumPadVisual<'a> {
    pub name: &'a str,
    pub key_lbl: &'a str,
    pub midi_note: u8,
    pub flash: f32,
    pub selected: bool,
    pub accent: Color32,
    pub size: Vec2,
}

/// Input state for the 3D synthesizer keybed widget.
pub struct KeybedConfig<'a> {
    pub base_midi: u8,
    pub accent: Color32,
    pub velocity: f32,
    pub key_labels: &'a [(u8, &'static str)],
    pub height: f32,
    /// Optional scale guide `(root_pitch_class, 12_bit_mask)` highlighting scale tones & root.
    pub scale_mask: Option<(u8, u16)>,
}

/// Live data shown on the recessed OLED Signal-Flow & Loudness/Phase telemetry screen.
pub struct SignalFlowInfo<'a> {
    pub stage_labels: [&'a str; 4],
    pub level_norm: f32,
    pub active_voices: usize,
    pub max_voices: usize,
    pub lufs: f32,
    pub rms_db: f32,
    pub correlation: f32,
    pub accent: Color32,
}

fn rgba(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn brighten(c: Color32, delta: i16) -> Color32 {
    let ch = |v: u8| (v as i16 + delta).clamp(0, 255) as u8;
    Color32::from_rgb(ch(c.r()), ch(c.g()), ch(c.b()))
}

fn draw_arc_into(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
    steps: usize,
) {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_angle + (end_angle - start_angle) * t;
        pts.push(Pos2::new(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(Shape::line(pts, stroke));
}

fn draw_screw(painter: &egui::Painter, center: Pos2, angle: f32) {
    // Recessed dark socket
    painter.circle_filled(center, 4.6, Color32::from_rgb(8, 10, 15));
    painter.circle_stroke(
        center,
        4.6,
        Stroke::new(0.6_f32, Color32::from_white_alpha(18)),
    );
    // Brushed steel screw head
    painter.circle_filled(center, 3.6, Color32::from_rgb(68, 76, 92));
    // Top-left rim sheen
    draw_arc_into(
        painter,
        center,
        3.1,
        PI * 0.9,
        PI * 1.65,
        Stroke::new(0.9_f32, Color32::from_white_alpha(55)),
        8,
    );
    // Angled dark slot
    let dir = Vec2::new(angle.cos(), angle.sin()) * 2.7;
    painter.line_segment(
        [center - dir, center + dir],
        Stroke::new(1.2_f32, Color32::from_rgb(20, 24, 33)),
    );
}

fn draw_end_cheek(painter: &egui::Painter, rect: Rect, finish: HardwareFinish, is_left: bool) {
    let cr = if is_left {
        CornerRadius {
            nw: 6,
            sw: 6,
            ne: 0,
            se: 0,
        }
    } else {
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 6,
            se: 6,
        }
    };
    match finish {
        HardwareFinish::WalnutWood => {
            painter.rect_filled(rect, cr, Color32::from_rgb(66, 38, 22));
            // Subtle vertical wood grain streaks
            let offsets = [3.0_f32, 6.2, 9.8, 13.0, 15.5];
            for (i, ox) in offsets.iter().enumerate() {
                let x = rect.left() + *ox;
                if x < rect.right() - 1.0 {
                    let col = if i % 2 == 0 {
                        Color32::from_rgb(48, 26, 14)
                    } else {
                        Color32::from_rgb(86, 51, 30)
                    };
                    let w = if i == 2 { 1.4_f32 } else { 0.9_f32 };
                    painter.line_segment(
                        [
                            Pos2::new(x, rect.top() + 3.0),
                            Pos2::new(x, rect.bottom() - 3.0),
                        ],
                        Stroke::new(w, col),
                    );
                }
            }
            // Outer bevel highlight
            let outer_x = if is_left {
                rect.left() + 1.0
            } else {
                rect.right() - 1.0
            };
            painter.line_segment(
                [
                    Pos2::new(outer_x, rect.top() + 4.0),
                    Pos2::new(outer_x, rect.bottom() - 4.0),
                ],
                Stroke::new(1.2_f32, Color32::from_rgb(108, 68, 42)),
            );
            // Dark inner seam shadow where wood meets anodized metal
            let seam = if is_left {
                Rect::from_min_max(Pos2::new(rect.right() - 3.0, rect.top()), rect.max)
            } else {
                Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom()))
            };
            painter.rect_filled(seam, CornerRadius::ZERO, Color32::from_black_alpha(145));
        }
        HardwareFinish::BrushedSilver => {
            painter.rect_filled(rect, cr, Color32::from_rgb(58, 66, 80));
            let outer_x = if is_left {
                rect.left() + 1.2
            } else {
                rect.right() - 1.2
            };
            painter.line_segment(
                [
                    Pos2::new(outer_x, rect.top() + 4.0),
                    Pos2::new(outer_x, rect.bottom() - 4.0),
                ],
                Stroke::new(1.4_f32, Color32::from_rgb(112, 122, 140)),
            );
            let mut y = rect.top() + 6.0;
            while y < rect.bottom() - 4.0 {
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + 2.0, y),
                        Pos2::new(rect.right() - 2.0, y),
                    ],
                    Stroke::new(0.7_f32, Color32::from_white_alpha(10)),
                );
                y += 5.0;
            }
            let seam = if is_left {
                Rect::from_min_max(Pos2::new(rect.right() - 3.0, rect.top()), rect.max)
            } else {
                Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom()))
            };
            painter.rect_filled(seam, CornerRadius::ZERO, Color32::from_black_alpha(140));
        }
        HardwareFinish::MatteBumper => {
            painter.rect_filled(rect, cr, Color32::from_rgb(28, 32, 40));
            let mut y = rect.top() + 8.0;
            while y < rect.bottom() - 6.0 {
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + 3.0, y),
                        Pos2::new(rect.right() - 3.0, y),
                    ],
                    Stroke::new(2.0_f32, Color32::from_rgb(42, 48, 59)),
                );
                painter.line_segment(
                    [
                        Pos2::new(rect.left() + 3.0, y + 2.0),
                        Pos2::new(rect.right() - 3.0, y + 2.0),
                    ],
                    Stroke::new(1.0_f32, Color32::from_rgb(16, 19, 25)),
                );
                y += 9.0;
            }
            let seam = if is_left {
                Rect::from_min_max(Pos2::new(rect.right() - 2.5, rect.top()), rect.max)
            } else {
                Rect::from_min_max(rect.min, Pos2::new(rect.left() + 2.5, rect.bottom()))
            };
            painter.rect_filled(seam, CornerRadius::ZERO, Color32::from_black_alpha(150));
        }
    }
}

/// Full physical hardware synthesizer chassis with brushed steel faceplate,
/// walnut/silver/bumper end-cheeks, and 4 corner mounting screws.
pub fn synth_chassis(
    ui: &mut Ui,
    finish: HardwareFinish,
    accent: Color32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let bg_idx = ui.painter().add(Shape::Noop);
    let frame_resp = egui::Frame::NONE
        .inner_margin(Margin {
            left: 28,
            right: 28,
            top: 14,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.vertical(add_contents);
        });

    let r = frame_resp.response.rect;
    let cr = CornerRadius::same(6);

    // Populate background behind child widgets
    let mut bg_shapes = Vec::with_capacity(64);
    bg_shapes.push(Shape::rect_filled(
        r.translate(Vec2::new(0.0, 3.0)),
        cr,
        Color32::from_black_alpha(115),
    ));
    bg_shapes.push(Shape::rect_filled(r, cr, CHASSIS_METAL));

    // Subtle horizontal brushed-metal sheen lines every 6px
    let inner_l = r.left() + 18.0;
    let inner_r = r.right() - 18.0;
    let mut y = r.top() + 5.0;
    while y < r.bottom() - 4.0 {
        bg_shapes.push(Shape::line_segment(
            [Pos2::new(inner_l, y), Pos2::new(inner_r, y)],
            Stroke::new(0.8_f32, Color32::from_white_alpha(5)),
        ));
        y += 6.0;
    }

    // Top specular bevel & subtle accent pinstripe
    bg_shapes.push(Shape::line_segment(
        [
            Pos2::new(inner_l, r.top() + 1.0),
            Pos2::new(inner_r, r.top() + 1.0),
        ],
        Stroke::new(1.2_f32, Color32::from_white_alpha(26)),
    ));
    bg_shapes.push(Shape::line_segment(
        [
            Pos2::new(inner_l, r.top() + 2.5),
            Pos2::new(inner_r, r.top() + 2.5),
        ],
        Stroke::new(1.2_f32, rgba(accent, 95)),
    ));
    // Bottom shadow lip
    bg_shapes.push(Shape::line_segment(
        [
            Pos2::new(inner_l, r.bottom() - 1.2),
            Pos2::new(inner_r, r.bottom() - 1.2),
        ],
        Stroke::new(2.0_f32, Color32::from_black_alpha(150)),
    ));
    bg_shapes.push(Shape::rect_stroke(
        r,
        cr,
        Stroke::new(1.0_f32, Color32::from_rgb(44, 52, 68)),
        StrokeKind::Inside,
    ));
    ui.painter().set(bg_idx, Shape::Vec(bg_shapes));

    // Foreground cheeks & corner screws strictly inside the margin gutters
    let fg = ui.painter();
    let left_cheek = Rect::from_min_max(r.min, Pos2::new(r.left() + 18.0, r.bottom()));
    let right_cheek = Rect::from_min_max(Pos2::new(r.right() - 18.0, r.top()), r.max);
    draw_end_cheek(fg, left_cheek, finish, true);
    draw_end_cheek(fg, right_cheek, finish, false);

    // 4 Corner mounting screws on the metal faceplate lip
    let sx_l = r.left() + 23.0;
    let sx_r = r.right() - 23.0;
    let sy_t = r.top() + 9.0;
    let sy_b = r.bottom() - 9.0;
    draw_screw(fg, Pos2::new(sx_l, sy_t), 0.78);
    draw_screw(fg, Pos2::new(sx_r, sy_t), -0.52);
    draw_screw(fg, Pos2::new(sx_l, sy_b), -0.62);
    draw_screw(fg, Pos2::new(sx_r, sy_b), 0.44);
}

/// Recessed silkscreened numbered hardware module bay stretched to an explicit column width.
pub fn synth_module_col(
    ui: &mut Ui,
    width: f32,
    step_num: &str,
    title: &str,
    accent: Color32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let frame_resp = egui::Frame::NONE
        .fill(CHASSIS_PANEL_DARK)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(9, 12, 18)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin {
            left: 10,
            right: 10,
            top: 7,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.vertical(|ui| {
                let inner_w = (width - 20.0).max(120.0);
                ui.set_width(inner_w);
                ui.horizontal(|ui| {
                    let (led_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    let lp = ui.painter();
                    lp.circle_filled(led_r.center(), 3.8, rgba(accent, 65));
                    lp.circle_filled(led_r.center(), 2.0, accent);

                    ui.label(
                        egui::RichText::new(step_num)
                            .size(9.5)
                            .monospace()
                            .strong()
                            .color(SILKSCREEN_DIM),
                    );
                    let title_resp = ui.label(
                        egui::RichText::new(title)
                            .size(10.0)
                            .strong()
                            .color(SILKSCREEN),
                    );
                    let avail = ui.available_width();
                    if avail > 12.0 {
                        let (line_r, _) =
                            ui.allocate_exact_size(Vec2::new(avail, 10.0), Sense::hover());
                        let y = title_resp.rect.center().y;
                        ui.painter().line_segment(
                            [
                                Pos2::new(line_r.left() + 4.0, y),
                                Pos2::new(line_r.right(), y),
                            ],
                            Stroke::new(1.0_f32, Color32::from_rgb(36, 44, 60)),
                        );
                    }
                });
                ui.add_space(3.0);
                add_contents(ui);
            });
        });

    let r = frame_resp.response.rect;
    let p = ui.painter();
    p.line_segment(
        [
            Pos2::new(r.left() + 3.0, r.bottom() - 0.5),
            Pos2::new(r.right() - 2.0, r.bottom() - 0.5),
        ],
        Stroke::new(0.8_f32, Color32::from_white_alpha(16)),
    );
    p.line_segment(
        [
            Pos2::new(r.right() - 0.5, r.top() + 3.0),
            Pos2::new(r.right() - 0.5, r.bottom() - 1.0),
        ],
        Stroke::new(0.8_f32, Color32::from_white_alpha(12)),
    );
}

/// Matching 19-inch studio outboard rack unit for the right bay.
pub fn rack_unit(ui: &mut Ui, title: &str, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let bg_idx = ui.painter().add(Shape::Noop);
    let frame_resp = egui::Frame::NONE
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 9,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let (led_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    let p = ui.painter();
                    p.circle_filled(led_r.center(), 3.8, rgba(accent, 75));
                    p.circle_filled(led_r.center(), 2.0, accent);
                    ui.label(
                        egui::RichText::new(title)
                            .size(10.0)
                            .strong()
                            .color(SILKSCREEN),
                    );
                });
                ui.add_space(4.0);
                add_contents(ui);
            });
        });

    let r = frame_resp.response.rect;
    let cr = CornerRadius::same(4);
    let mut bg = vec![
        Shape::rect_filled(
            r.translate(Vec2::new(0.0, 2.0)),
            cr,
            Color32::from_black_alpha(105),
        ),
        Shape::rect_filled(r, cr, CHASSIS_METAL),
        Shape::line_segment(
            [
                Pos2::new(r.left() + 12.0, r.top() + 1.0),
                Pos2::new(r.right() - 12.0, r.top() + 1.0),
            ],
            Stroke::new(1.0_f32, Color32::from_white_alpha(22)),
        ),
        Shape::line_segment(
            [
                Pos2::new(r.left() + 12.0, r.top() + 2.5),
                Pos2::new(r.right() - 12.0, r.top() + 2.5),
            ],
            Stroke::new(1.0_f32, rgba(accent, 90)),
        ),
        Shape::rect_stroke(
            r,
            cr,
            Stroke::new(1.0_f32, Color32::from_rgb(42, 50, 66)),
            StrokeKind::Inside,
        ),
    ];
    // Side rack-ear strips
    let ear_l = Rect::from_min_max(r.min, Pos2::new(r.left() + 11.0, r.bottom()));
    let ear_r = Rect::from_min_max(Pos2::new(r.right() - 11.0, r.top()), r.max);
    bg.push(Shape::rect_filled(
        ear_l,
        CornerRadius {
            nw: 4,
            sw: 4,
            ne: 0,
            se: 0,
        },
        Color32::from_rgb(15, 18, 25),
    ));
    bg.push(Shape::rect_filled(
        ear_r,
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: 4,
            se: 4,
        },
        Color32::from_rgb(15, 18, 25),
    ));
    ui.painter().set(bg_idx, Shape::Vec(bg));

    let fg = ui.painter();
    for x in [r.left() + 5.5, r.right() - 5.5] {
        for y in [r.top() + 10.0, r.bottom() - 10.0] {
            let slot = Rect::from_center_size(Pos2::new(x, y), Vec2::new(6.0, 3.6));
            fg.rect_filled(slot, CornerRadius::same(2), Color32::from_rgb(6, 8, 12));
            draw_screw(
                fg,
                Pos2::new(x, y),
                if x < r.center().x { 0.4 } else { -0.5 },
            );
        }
    }
}

/// Realistic multi-size knurled metallic hardware rotary knob with radial ticks,
/// LED collar arc, bipolar center-zero support, drop shadow, and recessed readout pill.
#[allow(clippy::too_many_arguments)]
pub fn synth_knob(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    accent: Color32,
    unit: &str,
    size: KnobSize,
) -> bool {
    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);
    let mut changed = false;

    ui.vertical(|ui| {
        ui.set_width(size.col_width());
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            let (rect, resp) = ui.allocate_exact_size(size.alloc_size(), Sense::click_and_drag());
            let resp = resp.on_hover_text(format!(
                "{label}: drag vertically · Shift = fine · Double-click = reset"
            ));

            if resp.double_clicked() {
                *value = default_val.clamp(min_v, max_v);
                changed = true;
            } else if resp.dragged() {
                let fine = ui.input(|i| i.modifiers.shift);
                let sens = if fine { 0.0014 } else { 0.0052 };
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
            let radius = size.radius();
            let start_angle = 0.75 * PI;
            let sweep = 1.5 * PI;
            let is_bipolar = min_v < 0.0 && max_v > 0.0;

            // 13 radial silkscreen tick marks around 270°
            let tick_r_in = radius + 4.8;
            for i in 0..=12 {
                let t = i as f32 / 12.0;
                let a = start_angle + sweep * t;
                let major = i == 0 || i == 6 || i == 12;
                let tick_len = if major {
                    if size == KnobSize::Large {
                        4.2
                    } else {
                        3.0
                    }
                } else if size == KnobSize::Large {
                    2.4
                } else {
                    1.6
                };
                let p0 = Pos2::new(
                    center.x + a.cos() * tick_r_in,
                    center.y + a.sin() * tick_r_in,
                );
                let p1 = Pos2::new(
                    center.x + a.cos() * (tick_r_in + tick_len),
                    center.y + a.sin() * (tick_r_in + tick_len),
                );
                let col = if major {
                    SILKSCREEN
                } else {
                    Color32::from_rgb(72, 84, 108)
                };
                painter.line_segment(
                    [p0, p1],
                    Stroke::new(if major { 1.3_f32 } else { 0.9_f32 }, col),
                );
            }

            // Recessed LED collar arc
            let arc_r = radius + 3.0;
            let arc_w = if size == KnobSize::Large {
                3.0_f32
            } else {
                2.3_f32
            };
            draw_arc_into(
                painter,
                center,
                arc_r,
                start_angle,
                start_angle + sweep,
                Stroke::new(arc_w, Color32::from_rgb(9, 12, 18)),
                24,
            );
            if is_bipolar {
                let zero_norm = ((0.0 - min_v) / span).clamp(0.0, 1.0);
                let a0 = start_angle + sweep * zero_norm;
                let a1 = start_angle + sweep * norm;
                if (a1 - a0).abs() > 0.01 {
                    let (lo, hi) = if a0 < a1 { (a0, a1) } else { (a1, a0) };
                    draw_arc_into(
                        painter,
                        center,
                        arc_r,
                        lo,
                        hi,
                        Stroke::new(arc_w + 0.2, accent),
                        16,
                    );
                }
            } else if norm > 0.005 {
                draw_arc_into(
                    painter,
                    center,
                    arc_r,
                    start_angle,
                    start_angle + sweep * norm,
                    Stroke::new(arc_w + 0.2, accent),
                    24,
                );
            }

            // Drop shadow
            painter.circle_filled(
                center + Vec2::new(0.0, if size == KnobSize::Large { 3.0 } else { 2.0 }),
                radius + 1.2,
                Color32::from_black_alpha(135),
            );

            // Knurled outer skirt
            painter.circle_filled(center, radius, Color32::from_rgb(15, 19, 28));
            let notches = if size == KnobSize::Large { 20 } else { 14 };
            for i in 0..notches {
                let a = (i as f32 / notches as f32) * TAU;
                let n0 = Pos2::new(
                    center.x + a.cos() * (radius - 3.0),
                    center.y + a.sin() * (radius - 3.0),
                );
                let n1 = Pos2::new(
                    center.x + a.cos() * (radius - 0.3),
                    center.y + a.sin() * (radius - 0.3),
                );
                painter.line_segment(
                    [n0, n1],
                    Stroke::new(1.0_f32, Color32::from_rgb(46, 55, 74)),
                );
            }
            painter.circle_stroke(
                center,
                radius,
                Stroke::new(
                    if resp.hovered() || resp.dragged() {
                        1.3_f32
                    } else {
                        1.0_f32
                    },
                    if resp.hovered() || resp.dragged() {
                        accent
                    } else {
                        Color32::from_rgb(56, 66, 88)
                    },
                ),
            );

            // Stepped inner brushed metal top cap
            let cap_r = (radius - if size == KnobSize::Large { 4.2 } else { 3.0 }).max(4.0);
            painter.circle_filled(center, cap_r, Color32::from_rgb(31, 38, 53));
            painter.circle_stroke(
                center,
                cap_r,
                Stroke::new(0.9_f32, Color32::from_rgb(52, 62, 82)),
            );
            if size == KnobSize::Large {
                painter.circle_filled(center, cap_r - 4.5, Color32::from_rgb(24, 30, 42));
            }
            // Top-left specular highlight
            draw_arc_into(
                painter,
                center,
                cap_r - 1.1,
                PI * 0.98,
                PI * 1.62,
                Stroke::new(
                    if size == KnobSize::Large {
                        1.6_f32
                    } else {
                        1.1_f32
                    },
                    Color32::from_white_alpha(34),
                ),
                10,
            );

            // Pointer line + glowing tip
            let angle = start_angle + sweep * norm;
            let p_in = Pos2::new(
                center.x + angle.cos() * (radius * 0.22),
                center.y + angle.sin() * (radius * 0.22),
            );
            let tip = Pos2::new(
                center.x + angle.cos() * (radius - 2.2),
                center.y + angle.sin() * (radius - 2.2),
            );
            painter.line_segment(
                [p_in, tip],
                Stroke::new(
                    if size == KnobSize::Large {
                        2.6_f32
                    } else {
                        2.0_f32
                    },
                    TEXT_BRIGHT,
                ),
            );
            if resp.hovered() || resp.dragged() {
                painter.circle_filled(tip, 3.8, rgba(accent, 90));
            }
            painter.circle_filled(tip, if size == KnobSize::Large { 2.3 } else { 1.7 }, accent);

            // Silkscreen label
            ui.label(
                egui::RichText::new(label)
                    .size(if size == KnobSize::Large { 10.0 } else { 9.2 })
                    .strong()
                    .color(SILKSCREEN),
            );

            // Recessed readout pill
            let val_text = if span >= 100.0 {
                format!("{:.0}{unit}", *value)
            } else if span >= 10.0 {
                format!("{:.1}{unit}", *value)
            } else {
                format!("{:.2}{unit}", *value)
            };
            egui::Frame::NONE
                .fill(OLED_BG)
                .stroke(Stroke::new(0.8_f32, Color32::from_rgb(30, 38, 52)))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(4, 1))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(val_text).size(9.2).monospace().color(
                        if resp.hovered() || resp.dragged() {
                            accent
                        } else {
                            TEXT_BRIGHT
                        },
                    ));
                });
        });
    });
    changed
}

/// Tactile beveled hardware push-button with an embedded horizontal LED slit at the top.
pub fn synth_led_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> Response {
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(10.0),
        if active { TEXT_BRIGHT } else { SILKSCREEN },
    );
    let desired = Vec2::new((text_galley.size().x + 18.0).max(46.0), 25.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let p = ui.painter();

    let fill = if active {
        Color32::from_rgb(34, 42, 58)
    } else if resp.hovered() {
        Color32::from_rgb(31, 38, 52)
    } else {
        Color32::from_rgb(24, 29, 40)
    };
    let border = if active {
        rgba(accent, 190)
    } else if resp.hovered() {
        Color32::from_rgb(74, 88, 114)
    } else {
        Color32::from_rgb(44, 53, 70)
    };

    p.rect_filled(
        rect.translate(Vec2::new(0.0, 1.2)),
        CornerRadius::same(3),
        Color32::from_black_alpha(120),
    );
    p.rect_filled(rect, CornerRadius::same(3), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    // Top bevel highlight
    p.line_segment(
        [
            Pos2::new(rect.left() + 3.0, rect.top() + 1.0),
            Pos2::new(rect.right() - 3.0, rect.top() + 1.0),
        ],
        Stroke::new(0.8_f32, Color32::from_white_alpha(26)),
    );

    // Embedded LED slit bar
    let led_w = (rect.width() * 0.44).clamp(12.0, 22.0);
    let led_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 4.8),
        Vec2::new(led_w, 2.5),
    );
    if active {
        p.rect_filled(
            led_rect.expand(2.0),
            CornerRadius::same(3),
            rgba(accent, 75),
        );
        p.rect_filled(led_rect, CornerRadius::same(1), accent);
    } else {
        p.rect_filled(
            led_rect,
            CornerRadius::same(1),
            Color32::from_rgb(12, 16, 22),
        );
    }

    p.galley(
        Pos2::new(
            rect.center().x - text_galley.size().x * 0.5,
            rect.top() + 9.0 + (rect.height() - 10.0 - text_galley.size().y) * 0.5,
        ),
        text_galley,
        if active { TEXT_BRIGHT } else { SILKSCREEN },
    );
    resp
}

/// Custom vector micro-icon for each instrument (zero Unicode tofu).
pub fn draw_instrument_icon(
    painter: &egui::Painter,
    rect: Rect,
    kind: InstrumentKind,
    color: Color32,
) {
    let r = rect.shrink(2.0);
    let stroke = Stroke::new(1.4_f32, color);
    match kind {
        InstrumentKind::PolySynth => {
            // Crisp sawtooth wave
            let pts = vec![
                Pos2::new(r.left(), r.bottom() - 1.0),
                Pos2::new(r.center().x, r.top() + 1.0),
                Pos2::new(r.center().x, r.bottom() - 1.0),
                Pos2::new(r.right(), r.top() + 1.0),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        InstrumentKind::FmPluck => {
            // Two connected FM operator nodes
            let c1 = Pos2::new(r.left() + r.width() * 0.25, r.center().y);
            let c2 = Pos2::new(r.right() - r.width() * 0.25, r.center().y);
            painter.circle_stroke(c1, 2.6, stroke);
            painter.circle_filled(c2, 2.6, color);
            painter.line_segment(
                [Pos2::new(c1.x + 2.6, c1.y), Pos2::new(c2.x - 2.6, c2.y)],
                stroke,
            );
        }
        InstrumentKind::DrumKit => {
            // 2x2 mini pad grid
            let gap = 1.6;
            let pw = (r.width() - gap) * 0.5;
            let ph = (r.height() - gap) * 0.5;
            for row in 0..2 {
                for col in 0..2 {
                    let pr = Rect::from_min_size(
                        Pos2::new(
                            r.left() + col as f32 * (pw + gap),
                            r.top() + row as f32 * (ph + gap),
                        ),
                        Vec2::new(pw, ph),
                    );
                    if row == 0 && col == 0 {
                        painter.rect_filled(pr, CornerRadius::same(1), color);
                    } else {
                        painter.rect_stroke(
                            pr,
                            CornerRadius::same(1),
                            Stroke::new(1.0_f32, color),
                            StrokeKind::Inside,
                        );
                    }
                }
            }
        }
        InstrumentKind::PlaygroundSynth => {
            // XY crosshair + glowing dot
            painter.rect_stroke(
                r,
                CornerRadius::same(1),
                Stroke::new(1.0_f32, rgba(color, 150)),
                StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    Pos2::new(r.center().x, r.top()),
                    Pos2::new(r.center().x, r.bottom()),
                ],
                Stroke::new(0.8_f32, rgba(color, 110)),
            );
            painter.line_segment(
                [
                    Pos2::new(r.left(), r.center().y),
                    Pos2::new(r.right(), r.center().y),
                ],
                Stroke::new(0.8_f32, rgba(color, 110)),
            );
            painter.circle_filled(
                Pos2::new(r.left() + r.width() * 0.68, r.top() + r.height() * 0.34),
                2.1,
                color,
            );
        }
        InstrumentKind::DrawbarOrgan => {
            // 3 staggered vertical drawbars
            for (i, h_frac) in [0.85_f32, 0.45, 0.68].iter().enumerate() {
                let x = r.left() + 1.5 + i as f32 * (r.width() - 3.0) * 0.5;
                let y1 = r.top() + h_frac * r.height();
                painter.line_segment(
                    [Pos2::new(x, r.top()), Pos2::new(x, y1)],
                    Stroke::new(1.6_f32, color),
                );
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(x, y1), Vec2::new(3.6, 2.2)),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
        InstrumentKind::AcidBass => {
            // Resonant low-pass peak curve
            let pts = vec![
                Pos2::new(r.left(), r.top() + r.height() * 0.55),
                Pos2::new(r.left() + r.width() * 0.35, r.top() + r.height() * 0.55),
                Pos2::new(r.left() + r.width() * 0.55, r.top() + 0.5),
                Pos2::new(r.right(), r.bottom() - 0.5),
            ];
            painter.add(Shape::line(pts, stroke));
        }
        InstrumentKind::AcousticKeys => {
            // Mini 3-white / 2-black piano icon
            painter.rect_stroke(
                r,
                CornerRadius::same(1),
                Stroke::new(1.1_f32, color),
                StrokeKind::Inside,
            );
            let w3 = r.width() / 3.0;
            painter.line_segment(
                [
                    Pos2::new(r.left() + w3, r.top()),
                    Pos2::new(r.left() + w3, r.bottom()),
                ],
                Stroke::new(0.8_f32, color),
            );
            painter.line_segment(
                [
                    Pos2::new(r.left() + w3 * 2.0, r.top()),
                    Pos2::new(r.left() + w3 * 2.0, r.bottom()),
                ],
                Stroke::new(0.8_f32, color),
            );
            for bx in [r.left() + w3, r.left() + w3 * 2.0] {
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(bx - 1.5, r.top()),
                        Vec2::new(3.0, r.height() * 0.55),
                    ),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
    }
}

/// Hardware rack selector tab button with glowing LED pip and crisp vector micro-icon.
pub fn rack_tab_button(
    ui: &mut Ui,
    kind: InstrumentKind,
    active: bool,
    accent: Color32,
) -> Response {
    let label = kind.name();
    let font = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        font,
        if active { TEXT_BRIGHT } else { SILKSCREEN },
    );
    let desired = Vec2::new(galley.size().x + 42.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let p = ui.painter();

    let fill = if active {
        Color32::from_rgb(30, 38, 52)
    } else if resp.hovered() {
        Color32::from_rgb(24, 30, 42)
    } else {
        Color32::from_rgb(17, 21, 30)
    };
    let stroke_col = if active {
        rgba(accent, 195)
    } else if resp.hovered() {
        Color32::from_rgb(64, 78, 104)
    } else {
        Color32::from_rgb(34, 42, 58)
    };

    p.rect_filled(rect, CornerRadius::same(4), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );

    if active {
        p.line_segment(
            [
                Pos2::new(rect.left() + 6.0, rect.bottom() - 1.5),
                Pos2::new(rect.right() - 6.0, rect.bottom() - 1.5),
            ],
            Stroke::new(2.0_f32, accent),
        );
    }

    // LED status pip
    let led_c = Pos2::new(rect.left() + 10.0, rect.center().y);
    if active {
        p.circle_filled(led_c, 4.0, rgba(accent, 75));
        p.circle_filled(led_c, 2.2, accent);
    } else {
        p.circle_filled(led_c, 2.0, Color32::from_rgb(44, 54, 72));
    }

    // Vector micro-icon
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 24.5, rect.center().y),
        Vec2::splat(14.0),
    );
    draw_instrument_icon(
        p,
        icon_rect,
        kind,
        if active { accent } else { SILKSCREEN_DIM },
    );

    // Label
    p.galley(
        Pos2::new(rect.left() + 35.0, rect.center().y - galley.size().y * 0.5),
        galley,
        if active { TEXT_BRIGHT } else { SILKSCREEN },
    );
    resp
}

/// Row of tactile hardware waveform selector buttons painted directly with vector shapes.
pub fn synth_waveform_buttons(
    ui: &mut Ui,
    current: &mut Waveform,
    choices: &[Waveform],
    accent: Color32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for &wf in choices {
            let active = *current == wf;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 22.0), Sense::click());
            let resp = resp.on_hover_text(wf.name());
            if resp.clicked() && !active {
                *current = wf;
                changed = true;
            }
            let p = ui.painter();
            let fill = if active {
                Color32::from_rgb(30, 40, 56)
            } else if resp.hovered() {
                Color32::from_rgb(27, 34, 47)
            } else {
                OLED_BG
            };
            let stroke_col = if active {
                accent
            } else {
                Color32::from_rgb(40, 49, 66)
            };
            p.rect_filled(rect, CornerRadius::same(3), fill);
            p.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, stroke_col),
                StrokeKind::Inside,
            );

            let wr = rect.shrink2(Vec2::new(5.0, 5.0));
            let col = if active { accent } else { SILKSCREEN_DIM };
            let st = Stroke::new(1.3_f32, col);
            let cy = wr.center().y;
            let hh = wr.height() * 0.45;
            match wf {
                Waveform::Sine => {
                    let pts: Vec<Pos2> = (0..=14)
                        .map(|i| {
                            let t = i as f32 / 14.0;
                            Pos2::new(wr.left() + t * wr.width(), cy - (t * TAU).sin() * hh)
                        })
                        .collect();
                    p.add(Shape::line(pts, st));
                }
                Waveform::Triangle => {
                    p.add(Shape::line(
                        vec![
                            Pos2::new(wr.left(), cy),
                            Pos2::new(wr.left() + wr.width() * 0.25, cy - hh),
                            Pos2::new(wr.left() + wr.width() * 0.75, cy + hh),
                            Pos2::new(wr.right(), cy),
                        ],
                        st,
                    ));
                }
                Waveform::Saw => {
                    p.add(Shape::line(
                        vec![
                            Pos2::new(wr.left(), cy + hh),
                            Pos2::new(wr.center().x, cy - hh),
                            Pos2::new(wr.center().x, cy + hh),
                            Pos2::new(wr.right(), cy - hh),
                        ],
                        st,
                    ));
                }
                Waveform::Square => {
                    p.add(Shape::line(
                        vec![
                            Pos2::new(wr.left(), cy + hh),
                            Pos2::new(wr.left(), cy - hh),
                            Pos2::new(wr.center().x, cy - hh),
                            Pos2::new(wr.center().x, cy + hh),
                            Pos2::new(wr.right(), cy + hh),
                            Pos2::new(wr.right(), cy - hh),
                        ],
                        st,
                    ));
                }
                Waveform::SuperSaw => {
                    let dim_st = Stroke::new(1.0_f32, rgba(col, 130));
                    for dx in [-2.0_f32, 2.0] {
                        p.add(Shape::line(
                            vec![
                                Pos2::new(wr.left() + dx * 0.5, cy + hh),
                                Pos2::new(wr.right() + dx * 0.5, cy - hh),
                            ],
                            dim_st,
                        ));
                    }
                    p.add(Shape::line(
                        vec![
                            Pos2::new(wr.left(), cy + hh),
                            Pos2::new(wr.center().x, cy - hh),
                            Pos2::new(wr.center().x, cy + hh),
                            Pos2::new(wr.right(), cy - hh),
                        ],
                        st,
                    ));
                }
                Waveform::Noise => {
                    let vals = [0.2_f32, -0.9, 0.75, -0.4, 0.95, -0.8, 0.35, -0.5, 0.6];
                    let pts: Vec<Pos2> = vals
                        .iter()
                        .enumerate()
                        .map(|(i, &v)| {
                            let x = wr.left() + (i as f32 / (vals.len() - 1) as f32) * wr.width();
                            Pos2::new(x, cy + v * hh)
                        })
                        .collect();
                    p.add(Shape::line(pts, st));
                }
            }
        }
    });
    changed
}

/// Compact 4-button LED switch strip (`LP`, `HP`, `BP`, `NT`) with tiny painted slope glyphs.
pub fn synth_filter_mode_buttons(ui: &mut Ui, current: &mut FilterMode, accent: Color32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for mode in FilterMode::ALL {
            let active = *current == mode;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 22.0), Sense::click());
            let resp = resp.on_hover_text(mode.name());
            if resp.clicked() && !active {
                *current = mode;
                changed = true;
            }
            let p = ui.painter();
            p.rect_filled(
                rect,
                CornerRadius::same(3),
                if active {
                    Color32::from_rgb(32, 39, 54)
                } else {
                    OLED_BG
                },
            );
            p.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(
                    1.0_f32,
                    if active {
                        accent
                    } else {
                        Color32::from_rgb(40, 49, 66)
                    },
                ),
                StrokeKind::Inside,
            );
            let col = if active { accent } else { SILKSCREEN_DIM };
            let gr = Rect::from_min_size(
                Pos2::new(rect.left() + 4.0, rect.top() + 5.0),
                Vec2::new(11.0, 12.0),
            );
            let st = Stroke::new(1.2_f32, col);
            let pts = match mode {
                FilterMode::LowPass => vec![
                    Pos2::new(gr.left(), gr.center().y),
                    Pos2::new(gr.center().x, gr.center().y),
                    Pos2::new(gr.right(), gr.bottom() - 1.0),
                ],
                FilterMode::HighPass => vec![
                    Pos2::new(gr.left(), gr.bottom() - 1.0),
                    Pos2::new(gr.center().x, gr.center().y),
                    Pos2::new(gr.right(), gr.center().y),
                ],
                FilterMode::BandPass => vec![
                    Pos2::new(gr.left(), gr.bottom() - 1.0),
                    Pos2::new(gr.center().x, gr.top() + 1.0),
                    Pos2::new(gr.right(), gr.bottom() - 1.0),
                ],
                FilterMode::Notch => vec![
                    Pos2::new(gr.left(), gr.top() + 2.0),
                    Pos2::new(gr.center().x, gr.bottom() - 1.0),
                    Pos2::new(gr.right(), gr.top() + 2.0),
                ],
            };
            p.add(Shape::line(pts, st));
            let tag = match mode {
                FilterMode::LowPass => "LP",
                FilterMode::HighPass => "HP",
                FilterMode::BandPass => "BP",
                FilterMode::Notch => "NT",
            };
            p.text(
                Pos2::new(rect.right() - 3.5, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                tag,
                FontId::monospace(8.5),
                col,
            );
        }
    });
    changed
}

/// Recessed dark-glass OLED patch display with scanlines and polyphony LED pips.
pub fn synth_oled_patch_screen(ui: &mut Ui, info: OledPatchInfo<'_>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(info.width, 38.0), Sense::click());
    let resp = resp.on_hover_text("Click to open Patch Bank");
    let p = ui.painter_at(rect);

    // Bezel & dark glass
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(
            1.1_f32,
            if resp.hovered() {
                info.accent
            } else {
                Color32::from_rgb(42, 52, 68)
            },
        ),
        StrokeKind::Inside,
    );
    // Faint horizontal scanlines
    let mut sy = rect.top() + 3.0;
    while sy < rect.bottom() - 2.0 {
        p.line_segment(
            [
                Pos2::new(rect.left() + 2.0, sy),
                Pos2::new(rect.right() - 2.0, sy),
            ],
            Stroke::new(0.6_f32, Color32::from_white_alpha(6)),
        );
        sy += 3.0;
    }
    // Inner top shadow
    p.line_segment(
        [
            Pos2::new(rect.left() + 2.0, rect.top() + 2.0),
            Pos2::new(rect.right() - 2.0, rect.top() + 2.0),
        ],
        Stroke::new(1.8_f32, Color32::from_black_alpha(150)),
    );

    let label = format!("{:02}  {}", info.patch_num, info.patch_name.to_uppercase());
    p.text(
        Pos2::new(rect.left() + 9.0, rect.top() + 13.0),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::monospace(12.0),
        info.accent,
    );
    p.text(
        Pos2::new(rect.left() + 9.0, rect.bottom() - 9.0),
        egui::Align2::LEFT_CENTER,
        info.subtitle,
        FontId::monospace(8.5),
        SILKSCREEN_DIM,
    );

    // Right-aligned polyphony LED pips (up to 8)
    let total_pips = 8_usize;
    let lit = if info.active_voices == 0 {
        0
    } else {
        ((info.active_voices as f32 / info.max_voices.max(1) as f32) * total_pips as f32)
            .ceil()
            .clamp(1.0, total_pips as f32) as usize
    };
    for i in 0..total_pips {
        let px = rect.right() - 9.0 - (total_pips - 1 - i) as f32 * 6.5;
        let py = rect.bottom() - 9.0;
        let col = if i < lit {
            info.accent
        } else {
            Color32::from_rgb(22, 30, 42)
        };
        p.circle_filled(Pos2::new(px, py), 2.1, col);
    }

    resp
}

/// Recessed OLED filter frequency response plot (`40 Hz .. 18 kHz` log scale).
pub fn draw_oled_filter_curve(
    ui: &mut Ui,
    mode: FilterMode,
    cutoff_hz: f32,
    resonance: f32,
    accent: Color32,
    size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(36, 46, 62)),
        StrokeKind::Inside,
    );

    let f_min = 35.0_f32;
    let f_max = 18_000.0_f32;
    let log_min = f_min.ln();
    let log_span = (f_max.ln() - log_min).max(1e-4);

    // Subtle log grid lines at 100Hz, 1kHz, 10kHz
    for &gf in &[100.0_f32, 1000.0, 10_000.0] {
        let x = rect.left() + ((gf.ln() - log_min) / log_span) * rect.width();
        p.line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(0.7_f32, Color32::from_rgb(20, 28, 40)),
        );
    }
    let mid_y = rect.top() + rect.height() * 0.45;
    p.line_segment(
        [
            Pos2::new(rect.left() + 2.0, mid_y),
            Pos2::new(rect.right() - 2.0, mid_y),
        ],
        Stroke::new(0.7_f32, Color32::from_rgb(20, 28, 40)),
    );

    let fc = cutoff_hz.clamp(f_min, f_max);
    let q = (0.707 + resonance.clamp(0.0, 0.96) * 8.5).max(0.707);
    let inv_q = 1.0 / q;

    let steps = 48_usize;
    let mut curve_pts = Vec::with_capacity(steps + 1);
    let top_y = rect.top() + 6.0;
    let bot_y = rect.bottom() - 4.0;
    let zero_y = rect.top() + rect.height() * 0.45;

    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let f = (log_min + t * log_span).exp();
        let w = f / fc;
        let w2 = w * w;
        let denom = ((1.0 - w2) * (1.0 - w2) + (w * inv_q) * (w * inv_q))
            .sqrt()
            .max(1e-4);
        let mag = match mode {
            FilterMode::LowPass => 1.0 / denom,
            FilterMode::HighPass => w2 / denom,
            FilterMode::BandPass => (w * inv_q) / denom,
            FilterMode::Notch => (1.0 - w2).abs() / denom,
        };
        let db = 20.0 * mag.max(0.001).log10();
        let db_norm = (db / 28.0).clamp(-1.0, 0.92);
        let y = if db_norm >= 0.0 {
            zero_y - db_norm * (zero_y - top_y)
        } else {
            zero_y - db_norm * (bot_y - zero_y)
        };
        curve_pts.push(Pos2::new(rect.left() + t * rect.width(), y));
    }

    // Translucent fill under curve
    let mut fill_pts = Vec::with_capacity(curve_pts.len() + 2);
    fill_pts.push(Pos2::new(rect.left(), bot_y));
    fill_pts.extend(curve_pts.iter().copied());
    fill_pts.push(Pos2::new(rect.right(), bot_y));
    p.add(Shape::convex_polygon(
        fill_pts,
        rgba(accent, 34),
        Stroke::NONE,
    ));

    // Soft glow + crisp main trace
    p.add(Shape::line(
        curve_pts.clone(),
        Stroke::new(3.2_f32, rgba(accent, 55)),
    ));
    p.add(Shape::line(curve_pts, Stroke::new(1.7_f32, accent)));

    // Cutoff crosshair dot
    let cx = rect.left() + ((fc.ln() - log_min) / log_span) * rect.width();
    p.line_segment(
        [
            Pos2::new(cx, rect.top() + 2.0),
            Pos2::new(cx, rect.bottom() - 2.0),
        ],
        Stroke::new(0.8_f32, rgba(accent, 90)),
    );
    p.circle_filled(Pos2::new(cx, zero_y), 3.0, rgba(accent, 90));
    p.circle_filled(Pos2::new(cx, zero_y), 1.8, TEXT_BRIGHT);
}

/// Recessed OLED ADSR envelope curve with translucent area fill and stage node handles.
pub fn draw_oled_adsr(ui: &mut Ui, env: &AdsrParams, accent: Color32, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(36, 46, 62)),
        StrokeKind::Inside,
    );

    // Subtle grid
    for f in [0.25_f32, 0.5, 0.75] {
        let x = rect.left() + f * rect.width();
        p.line_segment(
            [
                Pos2::new(x, rect.top() + 2.0),
                Pos2::new(x, rect.bottom() - 2.0),
            ],
            Stroke::new(0.6_f32, Color32::from_rgb(19, 27, 38)),
        );
    }
    let inner = rect.shrink2(Vec2::new(5.0, 5.0));
    let total = (env.attack_s + env.decay_s + 0.35 + env.release_s).max(0.25);
    let ax = inner.left() + (env.attack_s / total) * inner.width();
    let dx = ax + (env.decay_s / total) * inner.width();
    let sx = dx + (0.35 / total) * inner.width();
    let rx = (sx + (env.release_s / total) * inner.width()).min(inner.right());
    let top = inner.top();
    let bot = inner.bottom();
    let sy = bot - env.sustain.clamp(0.0, 1.0) * (bot - top);

    let p0 = Pos2::new(inner.left(), bot);
    let p1 = Pos2::new(ax, top);
    let p2 = Pos2::new(dx, sy);
    let p3 = Pos2::new(sx, sy);
    let p4 = Pos2::new(rx, bot);

    // Shaded area under segments
    let segs = [(p0, p1), (p1, p2), (p2, p3), (p3, p4)];
    for (a, b) in segs {
        p.add(Shape::convex_polygon(
            vec![Pos2::new(a.x, bot), a, b, Pos2::new(b.x, bot)],
            rgba(accent, 34),
            Stroke::NONE,
        ));
    }

    let pts = vec![p0, p1, p2, p3, p4];
    p.add(Shape::line(
        pts.clone(),
        Stroke::new(3.2_f32, rgba(accent, 55)),
    ));
    p.add(Shape::line(pts, Stroke::new(1.8_f32, accent)));

    // Stage handles
    for pt in [p1, p2, p3, p4] {
        p.circle_filled(pt, 3.0, OLED_BG);
        p.circle_filled(pt, 2.0, accent);
    }
}

/// Interactive recessed OLED FM algorithm block diagram (clicking an operator selects it).
pub fn draw_oled_fm_algorithm(
    ui: &mut Ui,
    algo: FmAlgorithm,
    selected_op: usize,
    accent: Color32,
    size: Vec2,
) -> Option<usize> {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(36, 46, 62)),
        StrokeKind::Inside,
    );

    let cx = rect.center().x;
    let cy = rect.center().y;
    let bw = 24.0;
    let bh = 18.0;
    // Positions for operators [1, 2, 3, 4] (indices 0..3)
    let (pos, edges, carriers): ([Pos2; 4], &[(usize, usize)], &[usize]) = match algo {
        FmAlgorithm::Serial => (
            [
                Pos2::new(cx + 51.0, cy),
                Pos2::new(cx + 17.0, cy),
                Pos2::new(cx - 17.0, cy),
                Pos2::new(cx - 51.0, cy),
            ],
            &[(3, 2), (2, 1), (1, 0)],
            &[0],
        ),
        FmAlgorithm::ParallelPairs => (
            [
                Pos2::new(cx + 22.0, cy + 12.0),
                Pos2::new(cx + 22.0, cy - 12.0),
                Pos2::new(cx - 22.0, cy + 12.0),
                Pos2::new(cx - 22.0, cy - 12.0),
            ],
            &[(3, 2), (1, 0)],
            &[0, 2],
        ),
        FmAlgorithm::Fan => (
            [
                Pos2::new(cx, cy + 13.0),
                Pos2::new(cx + 38.0, cy - 12.0),
                Pos2::new(cx, cy - 12.0),
                Pos2::new(cx - 38.0, cy - 12.0),
            ],
            &[(3, 0), (2, 0), (1, 0)],
            &[0],
        ),
        FmAlgorithm::Organ => (
            [
                Pos2::new(cx - 48.0, cy),
                Pos2::new(cx - 16.0, cy),
                Pos2::new(cx + 16.0, cy),
                Pos2::new(cx + 48.0, cy),
            ],
            &[],
            &[0, 1, 2, 3],
        ),
    };

    // Draw modulation connections
    for &(src, dst) in edges {
        p.line_segment(
            [pos[src], pos[dst]],
            Stroke::new(1.4_f32, rgba(accent, 175)),
        );
    }

    let mut clicked_op = None;
    let pointer = resp.interact_pointer_pos();
    for (i, &c) in pos.iter().enumerate() {
        let br = Rect::from_center_size(c, Vec2::new(bw, bh));
        if resp.clicked() {
            if let Some(pt) = pointer {
                if br.expand(4.0).contains(pt) {
                    clicked_op = Some(i);
                }
            }
        }
        let is_sel = i == selected_op;
        let is_car = carriers.contains(&i);
        p.rect_filled(
            br,
            CornerRadius::same(3),
            if is_sel {
                rgba(accent, 75)
            } else {
                Color32::from_rgb(16, 22, 32)
            },
        );
        p.rect_stroke(
            br,
            CornerRadius::same(3),
            Stroke::new(
                if is_sel { 1.6_f32 } else { 1.0_f32 },
                if is_sel {
                    accent
                } else if is_car {
                    SILKSCREEN
                } else {
                    SILKSCREEN_DIM
                },
            ),
            StrokeKind::Inside,
        );
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            format!("{}", i + 1),
            FontId::monospace(10.0),
            if is_sel || is_car {
                TEXT_BRIGHT
            } else {
                SILKSCREEN_DIM
            },
        );
        if is_car {
            p.circle_filled(Pos2::new(br.right() - 3.5, br.bottom() - 3.5), 1.5, accent);
        }
    }
    clicked_op
}

/// Recessed OLED Karplus-Strong vibrating string visualizer.
pub fn draw_oled_string_preview(
    ui: &mut Ui,
    pluck_pos: f32,
    brightness: f32,
    accent: Color32,
    size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(36, 46, 62)),
        StrokeKind::Inside,
    );
    let cy = rect.center().y;
    let x0 = rect.left() + 10.0;
    let x1 = rect.right() - 10.0;
    let w = (x1 - x0).max(10.0);
    // Nut and bridge posts
    p.line_segment(
        [
            Pos2::new(x0, rect.top() + 8.0),
            Pos2::new(x0, rect.bottom() - 8.0),
        ],
        Stroke::new(2.0_f32, SILKSCREEN_DIM),
    );
    p.line_segment(
        [
            Pos2::new(x1, rect.top() + 8.0),
            Pos2::new(x1, rect.bottom() - 8.0),
        ],
        Stroke::new(2.0_f32, SILKSCREEN_DIM),
    );
    p.line_segment(
        [Pos2::new(x0, cy), Pos2::new(x1, cy)],
        Stroke::new(0.7_f32, Color32::from_rgb(26, 36, 52)),
    );

    // Harmonic overtone ghost wave scaled by brightness
    let amp = rect.height() * 0.34;
    let ghost: Vec<Pos2> = (0..=40)
        .map(|i| {
            let t = i as f32 / 40.0;
            let y = cy + (t * PI * 3.0).sin() * amp * 0.45 * brightness.clamp(0.0, 1.0);
            Pos2::new(x0 + t * w, y)
        })
        .collect();
    p.add(Shape::line(ghost, Stroke::new(1.1_f32, rgba(accent, 75))));

    // Plucked string deflection triangle
    let px = x0 + pluck_pos.clamp(0.05, 0.95) * w;
    let pts = vec![
        Pos2::new(x0, cy),
        Pos2::new(px, cy - amp),
        Pos2::new(x1, cy),
    ];
    p.add(Shape::line(
        pts.clone(),
        Stroke::new(3.2_f32, rgba(accent, 55)),
    ));
    p.add(Shape::line(pts, Stroke::new(1.7_f32, accent)));
    p.circle_filled(Pos2::new(px, cy - amp), 3.0, TEXT_BRIGHT);
}

/// Recessed phosphor CRT oscilloscope with reticle and soft multi-pass glow.
pub fn draw_crt_oscilloscope(ui: &mut Ui, scope: &[f32], accent: Color32, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(6), OLED_BG);

    // Subtle CRT graticule
    let grid_col = Color32::from_rgb(22, 32, 46);
    for i in 1..6 {
        let x = rect.left() + (i as f32 / 6.0) * rect.width();
        p.line_segment(
            [
                Pos2::new(x, rect.top() + 3.0),
                Pos2::new(x, rect.bottom() - 3.0),
            ],
            Stroke::new(0.6_f32, grid_col),
        );
    }
    let cy = rect.center().y;
    for f in [0.25_f32, 0.5, 0.75] {
        let y = rect.top() + f * rect.height();
        p.line_segment(
            [
                Pos2::new(rect.left() + 3.0, y),
                Pos2::new(rect.right() - 3.0, y),
            ],
            Stroke::new(0.6_f32, grid_col),
        );
    }
    // Center reticle ticks
    for i in 1..24 {
        let x = rect.left() + (i as f32 / 24.0) * rect.width();
        p.line_segment(
            [Pos2::new(x, cy - 2.0), Pos2::new(x, cy + 2.0)],
            Stroke::new(0.7_f32, rgba(accent, 45)),
        );
    }

    if scope.len() >= 2 {
        let pts: Vec<Pos2> = scope
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let x = rect.left() + (i as f32 / (scope.len() - 1).max(1) as f32) * rect.width();
                let y = cy - s.clamp(-1.0, 1.0) * (rect.height() * 0.42);
                Pos2::new(x, y)
            })
            .collect();
        // Multi-pass phosphor bloom
        p.add(Shape::line(
            pts.clone(),
            Stroke::new(4.2_f32, rgba(accent, 48)),
        ));
        p.add(Shape::line(pts.clone(), Stroke::new(2.0_f32, accent)));
        p.add(Shape::line(pts, Stroke::new(0.9_f32, brighten(accent, 75))));
    }

    // Inner glass bezel vignette
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(2.0_f32, Color32::from_black_alpha(150)),
        StrokeKind::Inside,
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, Color32::from_rgb(48, 58, 76)),
        StrokeKind::Inside,
    );
}

/// Authentic physical Hammond B3 pull-out drawbar (`0` pushed in at top, `8` pulled down).
pub fn synth_drawbar(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    cap_style: DrawbarCapStyle,
) -> bool {
    let mut changed = false;
    let (cap_fill, cap_text) = match cap_style {
        DrawbarCapStyle::Brown => (Color32::from_rgb(96, 54, 34), TEXT_BRIGHT),
        DrawbarCapStyle::Ivory => (
            Color32::from_rgb(228, 224, 212),
            Color32::from_rgb(22, 24, 30),
        ),
        DrawbarCapStyle::Black => (Color32::from_rgb(30, 34, 42), TEXT_BRIGHT),
    };

    ui.vertical(|ui| {
        ui.set_width(38.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(label)
                    .size(9.5)
                    .monospace()
                    .strong()
                    .color(SILKSCREEN),
            );
            let track_h = 104.0;
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(28.0, track_h), Sense::click_and_drag());
            let resp =
                resp.on_hover_text(format!("{label}: drag down to pull out · Double-click = 0"));

            if resp.double_clicked() {
                *value = 0.0;
                changed = true;
            } else if resp.dragged() {
                let fine = ui.input(|i| i.modifiers.shift);
                let sens = if fine { 0.004 } else { 0.012 };
                let next = (*value + resp.drag_delta().y * sens).clamp(0.0, 1.0);
                if (next - *value).abs() > 1e-5 {
                    *value = next;
                    changed = true;
                }
            }

            let p = ui.painter();
            let cx = rect.center().x;
            // Recessed drawbar slot well
            let well = Rect::from_center_size(rect.center(), Vec2::new(14.0, track_h - 4.0));
            p.rect_filled(well, CornerRadius::same(2), OLED_BG);
            p.rect_stroke(
                well,
                CornerRadius::same(2),
                Stroke::new(0.8_f32, Color32::from_rgb(38, 46, 62)),
                StrokeKind::Inside,
            );

            // Travel geometry (0 = top chrome slot, 8 = bottom)
            let top_y = rect.top() + 8.0;
            let bot_y = rect.bottom() - 16.0;
            let cap_y = top_y + value.clamp(0.0, 1.0) * (bot_y - top_y);

            // Brushed steel pulled shaft with stamped 1..8 tick markings
            if cap_y > top_y + 2.0 {
                let shaft = Rect::from_min_max(
                    Pos2::new(cx - 5.0, rect.top() + 3.0),
                    Pos2::new(cx + 5.0, cap_y),
                );
                p.rect_filled(shaft, CornerRadius::ZERO, Color32::from_rgb(138, 146, 160));
                p.line_segment(
                    [
                        Pos2::new(cx - 3.5, rect.top() + 3.0),
                        Pos2::new(cx - 3.5, cap_y),
                    ],
                    Stroke::new(1.2_f32, Color32::from_white_alpha(80)),
                );
                for step in 1..=8 {
                    let y = cap_y - (step as f32 / 8.0) * (bot_y - top_y);
                    if y > rect.top() + 5.0 && y < cap_y - 4.0 {
                        p.line_segment(
                            [Pos2::new(cx - 4.0, y), Pos2::new(cx + 4.0, y)],
                            Stroke::new(0.8_f32, Color32::from_rgb(44, 50, 62)),
                        );
                    }
                }
            }

            // Chrome entry bezel at top
            p.rect_filled(
                Rect::from_center_size(Pos2::new(cx, rect.top() + 2.5), Vec2::new(20.0, 4.0)),
                CornerRadius::same(1),
                Color32::from_rgb(92, 102, 120),
            );

            // 3D contoured Bakelite pull-cap
            let cap_rect =
                Rect::from_center_size(Pos2::new(cx, cap_y + 6.0), Vec2::new(22.0, 16.0));
            p.rect_filled(
                cap_rect.translate(Vec2::new(0.0, 2.0)),
                CornerRadius::same(3),
                Color32::from_black_alpha(135),
            );
            p.rect_filled(cap_rect, CornerRadius::same(3), cap_fill);
            p.line_segment(
                [
                    Pos2::new(cap_rect.left() + 3.0, cap_rect.top() + 2.0),
                    Pos2::new(cap_rect.right() - 3.0, cap_rect.top() + 2.0),
                ],
                Stroke::new(1.4_f32, Color32::from_white_alpha(75)),
            );
            p.line_segment(
                [
                    Pos2::new(cap_rect.left() + 3.0, cap_rect.center().y),
                    Pos2::new(cap_rect.right() - 3.0, cap_rect.center().y),
                ],
                Stroke::new(0.9_f32, rgba(cap_text, 90)),
            );
            p.rect_stroke(
                cap_rect,
                CornerRadius::same(3),
                Stroke::new(
                    1.0_f32,
                    if resp.hovered() || resp.dragged() {
                        Color32::from_rgb(251, 146, 60)
                    } else {
                        Color32::from_black_alpha(110)
                    },
                ),
                StrokeKind::Inside,
            );

            // 0–8 OLED numeric readout
            let step_val = (*value * 8.0).round() as u8;
            egui::Frame::NONE
                .fill(OLED_BG)
                .stroke(Stroke::new(0.8_f32, Color32::from_rgb(30, 38, 52)))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(5, 1))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!("{step_val}"))
                            .size(9.5)
                            .monospace()
                            .color(if step_val > 0 {
                                Color32::from_rgb(251, 191, 36)
                            } else {
                                SILKSCREEN_DIM
                            }),
                    );
                });
        });
    });
    changed
}

/// Beveled rubberized MPC/TR drum pad with top RGB velocity LED light-bar.
pub fn synth_drum_pad(ui: &mut Ui, vis: DrumPadVisual<'_>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vis.size, Sense::click());
    let p = ui.painter();

    // Recessed pad well
    p.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(8, 10, 15));
    let pad = rect.shrink(2.5);
    let flash = vis.flash.clamp(0.0, 1.0);
    let base = if vis.selected {
        Color32::from_rgb(40, 46, 58)
    } else {
        Color32::from_rgb(30, 34, 43)
    };
    let fill = Color32::from_rgb(
        (base.r() as f32 + flash * (vis.accent.r() as f32 * 0.48)).min(255.0) as u8,
        (base.g() as f32 + flash * (vis.accent.g() as f32 * 0.48)).min(255.0) as u8,
        (base.b() as f32 + flash * (vis.accent.b() as f32 * 0.48)).min(255.0) as u8,
    );
    p.rect_filled(pad, CornerRadius::same(5), fill);
    // Top rubber bevel & bottom shadow
    p.line_segment(
        [
            Pos2::new(pad.left() + 5.0, pad.top() + 1.5),
            Pos2::new(pad.right() - 5.0, pad.top() + 1.5),
        ],
        Stroke::new(1.1_f32, Color32::from_white_alpha(28)),
    );
    p.line_segment(
        [
            Pos2::new(pad.left() + 5.0, pad.bottom() - 1.5),
            Pos2::new(pad.right() - 5.0, pad.bottom() - 1.5),
        ],
        Stroke::new(1.4_f32, Color32::from_black_alpha(120)),
    );

    // Border glow when selected or hit
    let rim = if flash > 0.08 {
        vis.accent
    } else if vis.selected {
        rgba(vis.accent, 185)
    } else if resp.hovered() {
        Color32::from_rgb(80, 92, 114)
    } else {
        Color32::from_rgb(48, 56, 72)
    };
    p.rect_stroke(
        pad,
        CornerRadius::same(5),
        Stroke::new(
            if vis.selected || flash > 0.08 {
                1.6_f32
            } else {
                1.0_f32
            },
            rim,
        ),
        StrokeKind::Inside,
    );

    // Top-edge RGB velocity light bar
    let bar = Rect::from_center_size(
        Pos2::new(pad.center().x, pad.top() + 9.0),
        Vec2::new(pad.width() * 0.56, 4.0),
    );
    if flash > 0.05 {
        p.rect_filled(
            bar.expand(3.0),
            CornerRadius::same(4),
            rgba(vis.accent, (flash * 120.0) as u8),
        );
        p.rect_filled(
            bar,
            CornerRadius::same(2),
            brighten(vis.accent, (flash * 50.0) as i16),
        );
    } else if vis.selected {
        p.rect_filled(bar, CornerRadius::same(2), rgba(vis.accent, 150));
    } else {
        p.rect_filled(bar, CornerRadius::same(2), Color32::from_rgb(16, 20, 28));
    }

    p.text(
        pad.center() + Vec2::new(0.0, 2.0),
        egui::Align2::CENTER_CENTER,
        vis.name,
        FontId::proportional(12.5),
        TEXT_BRIGHT,
    );
    p.text(
        pad.center() + Vec2::new(0.0, 19.0),
        egui::Align2::CENTER_CENTER,
        format!("[{}] · {}", vis.key_lbl, vis.midi_note),
        FontId::monospace(9.0),
        SILKSCREEN_DIM,
    );
    resp
}

/// 3D ribbed cylindrical rubber performance wheel (`VEL` / `MOD`).
pub fn synth_wheel(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    accent: Color32,
    height: f32,
) -> bool {
    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);
    let mut changed = false;

    ui.vertical(|ui| {
        ui.set_width(34.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(26.0, height), Sense::click_and_drag());
            let resp =
                resp.on_hover_text(format!("{label}: drag vertically · Double-click = reset"));
            if resp.double_clicked() {
                *value = default_val.clamp(min_v, max_v);
                changed = true;
            } else if resp.dragged() {
                let fine = ui.input(|i| i.modifiers.shift);
                let sens = if fine { 0.002 } else { 0.009 };
                let next = (*value - resp.drag_delta().y * sens * span).clamp(min_v, max_v);
                if (next - *value).abs() > 1e-5 {
                    *value = next;
                    changed = true;
                }
            }

            let norm = ((*value - min_v) / span).clamp(0.0, 1.0);
            let p = ui.painter();
            // Recessed trough
            p.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(7, 9, 13));
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(
                    1.0_f32,
                    if resp.hovered() || resp.dragged() {
                        accent
                    } else {
                        Color32::from_rgb(38, 46, 62)
                    },
                ),
                StrokeKind::Inside,
            );

            // Cylindrical wheel shading (horizontal bands brighter near center apex)
            let w_rect = rect.shrink2(Vec2::new(3.0, 3.0));
            let bands = 14_usize;
            let band_h = w_rect.height() / bands as f32;
            for i in 0..bands {
                let t = (i as f32 + 0.5) / bands as f32;
                let curve = ((t * PI).sin()).powf(1.3);
                let shade = 14 + (curve * 38.0) as u8;
                let br = Rect::from_min_size(
                    Pos2::new(w_rect.left(), w_rect.top() + i as f32 * band_h),
                    Vec2::new(w_rect.width(), band_h + 0.5),
                );
                p.rect_filled(
                    br,
                    CornerRadius::ZERO,
                    Color32::from_rgb(shade, shade + 2, shade + 6),
                );
            }
            // Scrolling grip ribs
            let rib_phase = (norm * 5.0) % 1.0;
            for i in 0..8 {
                let y = w_rect.top() + ((i as f32 + rib_phase) / 8.0) * w_rect.height();
                if y > w_rect.top() + 2.0 && y < w_rect.bottom() - 2.0 {
                    p.line_segment(
                        [
                            Pos2::new(w_rect.left() + 1.0, y),
                            Pos2::new(w_rect.right() - 1.0, y),
                        ],
                        Stroke::new(1.0_f32, Color32::from_black_alpha(120)),
                    );
                }
            }
            // White/glowing index notch bar tracking value
            let ny = w_rect.bottom() - 4.0 - norm * (w_rect.height() - 8.0);
            p.rect_filled(
                Rect::from_center_size(
                    Pos2::new(w_rect.center().x, ny),
                    Vec2::new(w_rect.width() - 3.0, 3.5),
                ),
                CornerRadius::same(1),
                if resp.hovered() || resp.dragged() {
                    accent
                } else {
                    TEXT_BRIGHT
                },
            );

            ui.label(
                egui::RichText::new(label)
                    .size(8.5)
                    .monospace()
                    .strong()
                    .color(SILKSCREEN_DIM),
            );
        });
    });
    changed
}

/// 3D recessed 2-octave physical synthesizer keybed with crimson felt dust strip,
/// sculpted ivory white keys with beveled front lip, glossy ebony black keys with drop shadows,
/// key depression animation, and LED note pips. Returns `(note_on_events, note_off_events)`.
pub fn synth_keybed(
    ui: &mut Ui,
    cfg: KeybedConfig<'_>,
    pressed_notes: &[u8],
    mouse_note: &mut Option<u8>,
    last_note_label: &mut String,
) -> (Vec<(u8, f32)>, Vec<u8>) {
    let mut note_ons = Vec::new();
    let mut note_offs = Vec::new();

    if let Some(m_note) = *mouse_note {
        if !ui.input(|i| i.pointer.primary_down()) {
            note_offs.push(m_note);
            *mouse_note = None;
        }
    }

    let white_offsets = [0_u8, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23];
    let black_offsets = [
        (1_u8, 0.68_f32),
        (3, 1.68),
        (6, 3.68),
        (8, 4.68),
        (10, 5.68),
        (13, 7.68),
        (15, 8.68),
        (18, 10.68),
        (20, 11.68),
        (22, 12.68),
    ];

    let total_w = ui.available_width().max(320.0);
    let key_h = cfg.height;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, key_h), Sense::click_and_drag());

    // Dark recessed keybed cavity + proportional crimson felt dust strip
    let felt_h = (key_h * 0.036).clamp(4.5, 6.5);
    let keys_top = rect.top() + felt_h;
    let keys_h = (key_h - felt_h - 3.0).max(40.0);
    let white_w = (rect.width() - 4.0) / white_offsets.len() as f32;
    let black_w = white_w * 0.58;
    let black_h = keys_h * 0.61;
    let origin_x = rect.left() + 2.0;

    let pointer_down = ui.input(|i| i.pointer.primary_down());
    let pointer_pos = ui.input(|i| i.pointer.interact_pos());

    let mut hit_note: Option<u8> = None;
    if pointer_down {
        if let Some(pos) = pointer_pos {
            if rect.contains(pos) {
                for &(off, x_mul) in &black_offsets {
                    let kr = Rect::from_min_size(
                        Pos2::new(origin_x + x_mul * white_w, keys_top),
                        Vec2::new(black_w, black_h),
                    );
                    if kr.contains(pos) {
                        hit_note = Some((cfg.base_midi + off).min(127));
                        break;
                    }
                }
                if hit_note.is_none() {
                    let wi = (((pos.x - origin_x) / white_w) as usize).min(white_offsets.len() - 1);
                    hit_note = Some((cfg.base_midi + white_offsets[wi]).min(127));
                }
            }
        }
    }

    if let Some(n) = hit_note {
        if *mouse_note != Some(n) {
            if let Some(prev) = mouse_note.take() {
                note_offs.push(prev);
            }
            *mouse_note = Some(n);
            *last_note_label = midi_note_name(n);
            note_ons.push((n, cfg.velocity.clamp(0.2, 1.0)));
        }
    }

    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(8, 10, 14));

    // Crimson felt dust strip along top edge beneath overhang
    let felt_rect = Rect::from_min_size(
        Pos2::new(origin_x, rect.top() + 1.0),
        Vec2::new(rect.width() - 4.0, felt_h),
    );
    p.rect_filled(felt_rect, CornerRadius::ZERO, FELT_CRIMSON);
    p.line_segment(
        [
            Pos2::new(felt_rect.left(), felt_rect.top()),
            Pos2::new(felt_rect.right(), felt_rect.top()),
        ],
        Stroke::new(1.5_f32, Color32::from_black_alpha(150)),
    );

    let is_active =
        |note: u8| -> bool { *mouse_note == Some(note) || pressed_notes.contains(&note) };

    // 14 Sculpted Ivory White Keys
    for (i, &off) in white_offsets.iter().enumerate() {
        let note = (cfg.base_midi + off).min(127);
        let active = is_active(note);
        let depress = if active { 2.5_f32 } else { 0.0_f32 };
        let lip_h = if active {
            (key_h * 0.044).clamp(5.0, 7.5)
        } else {
            (key_h * 0.068).clamp(7.5, 11.5)
        };

        let x0 = origin_x + i as f32 * white_w;
        let kw = white_w - 1.6;
        let kr = Rect::from_min_size(
            Pos2::new(x0, keys_top + depress),
            Vec2::new(kw, keys_h - depress),
        );

        // Base warm ivory body
        let body_col = if active {
            Color32::from_rgb(
                (212.0 + cfg.accent.r() as f32 * 0.16).min(255.0) as u8,
                (216.0 + cfg.accent.g() as f32 * 0.16).min(255.0) as u8,
                (224.0 + cfg.accent.b() as f32 * 0.16).min(255.0) as u8,
            )
        } else {
            Color32::from_rgb(232, 235, 240)
        };
        p.rect_filled(
            kr,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 3,
                se: 3,
            },
            body_col,
        );

        // Thicker beveled 3D front lip
        let lip = Rect::from_min_max(Pos2::new(kr.left(), kr.bottom() - lip_h), kr.max);
        let lip_col = if active {
            rgba(cfg.accent, 145)
        } else {
            Color32::from_rgb(188, 195, 208)
        };
        p.rect_filled(
            lip,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 3,
                se: 3,
            },
            lip_col,
        );
        p.line_segment(
            [
                Pos2::new(lip.left() + 1.0, lip.top()),
                Pos2::new(lip.right() - 1.0, lip.top()),
            ],
            Stroke::new(0.8_f32, Color32::from_white_alpha(110)),
        );

        // Vertical side bevel shading
        p.line_segment(
            [
                Pos2::new(kr.left() + 0.6, kr.top()),
                Pos2::new(kr.left() + 0.6, kr.bottom() - lip_h),
            ],
            Stroke::new(0.8_f32, Color32::from_white_alpha(90)),
        );
        p.line_segment(
            [
                Pos2::new(kr.right() - 0.6, kr.top()),
                Pos2::new(kr.right() - 0.6, kr.bottom() - lip_h),
            ],
            Stroke::new(0.8_f32, Color32::from_black_alpha(38)),
        );

        // Overhang cast shadow at top of white key (deeper when pressed)
        let overhang_h = if active {
            (key_h * 0.065).clamp(7.0, 11.0)
        } else {
            (key_h * 0.042).clamp(4.5, 7.5)
        };
        p.rect_filled(
            Rect::from_min_size(kr.min, Vec2::new(kw, overhang_h)),
            CornerRadius::ZERO,
            Color32::from_black_alpha(if active { 78 } else { 42 }),
        );

        // Key label / octave marker silkscreened near bottom of face
        if off == 0 || off == 12 {
            p.text(
                Pos2::new(kr.center().x, kr.bottom() - lip_h - 17.0),
                egui::Align2::CENTER_CENTER,
                midi_note_name(note),
                FontId::monospace(9.0),
                Color32::from_rgb(90, 98, 114),
            );
        }
        if let Some((_, lbl)) = cfg.key_labels.iter().find(|(o, _)| *o == off) {
            p.text(
                Pos2::new(kr.center().x, kr.bottom() - lip_h - 6.5),
                egui::Align2::CENTER_CENTER,
                *lbl,
                FontId::monospace(9.0),
                if active {
                    Color32::from_rgb(20, 26, 36)
                } else {
                    Color32::from_rgb(122, 130, 146)
                },
            );
        }

        // Scale guide marker on white key
        if let Some((root_pc, mask)) = cfg.scale_mask {
            let rel = (note % 12 + 12 - (root_pc % 12)) % 12;
            if (mask & (1 << rel)) != 0 {
                let my = kr.bottom() - lip_h - if off == 0 || off == 12 { 27.5 } else { 19.0 };
                if my > keys_top + black_h + 4.0 || my > kr.top() + 18.0 {
                    if rel == 0 {
                        p.circle_filled(Pos2::new(kr.center().x, my), 3.3, cfg.accent);
                        p.circle_stroke(
                            Pos2::new(kr.center().x, my),
                            4.5,
                            Stroke::new(1.0_f32, rgba(cfg.accent, 145)),
                        );
                    } else {
                        p.circle_filled(Pos2::new(kr.center().x, my), 2.3, rgba(cfg.accent, 145));
                    }
                }
            }
        }

        // Glowing accent LED pip on the crimson felt strip above active key
        if active {
            p.circle_filled(
                Pos2::new(kr.center().x, rect.top() + 3.0),
                3.2,
                rgba(cfg.accent, 110),
            );
            p.circle_filled(Pos2::new(kr.center().x, rect.top() + 3.0), 1.8, cfg.accent);
        }
    }

    // 10 Sculpted Ebony Black Keys
    for &(off, x_mul) in &black_offsets {
        let note = (cfg.base_midi + off).min(127);
        let active = is_active(note);
        let depress = if active { 2.0 } else { 0.0 };
        let kr = Rect::from_min_size(
            Pos2::new(origin_x + x_mul * white_w, keys_top + depress),
            Vec2::new(black_w, black_h - depress * 0.5),
        );

        // Drop shadow cast onto adjacent white keys
        p.rect_filled(
            kr.translate(Vec2::new(2.0, 3.0)),
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 3,
                se: 3,
            },
            Color32::from_black_alpha(90),
        );

        // Dark ebony shaft
        p.rect_filled(
            kr,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 3,
                se: 3,
            },
            if active {
                Color32::from_rgb(28, 34, 46)
            } else {
                Color32::from_rgb(18, 21, 28)
            },
        );

        // Glossy chamfered top face
        let face_bot_inset = (key_h * 0.055).clamp(6.0, 9.5);
        let face = Rect::from_min_max(
            Pos2::new(kr.left() + 2.5, kr.top() + 1.0),
            Pos2::new(kr.right() - 2.5, kr.bottom() - face_bot_inset),
        );
        p.rect_filled(
            face,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 2,
                se: 2,
            },
            if active {
                brighten(Color32::from_rgb(38, 46, 62), 16)
            } else {
                Color32::from_rgb(34, 39, 50)
            },
        );
        // Subtle silkscreened shortcut hint on black key
        if face.height() >= 28.0 {
            if let Some((_, lbl)) = cfg.key_labels.iter().find(|(o, _)| *o == off) {
                p.text(
                    Pos2::new(face.center().x, face.bottom() - 7.5),
                    egui::Align2::CENTER_CENTER,
                    *lbl,
                    FontId::monospace(8.2),
                    if active {
                        TEXT_BRIGHT
                    } else {
                        Color32::from_rgb(156, 168, 192)
                    },
                );
            }
        }
        // Scale guide marker on black key
        if let Some((root_pc, mask)) = cfg.scale_mask {
            let rel = (note % 12 + 12 - (root_pc % 12)) % 12;
            if (mask & (1 << rel)) != 0 && face.height() >= 24.0 {
                let dot_c = Pos2::new(face.center().x, face.top() + 8.5);
                if rel == 0 {
                    p.circle_filled(dot_c, 3.0, cfg.accent);
                    p.circle_stroke(dot_c, 4.2, Stroke::new(1.0_f32, rgba(cfg.accent, 145)));
                } else {
                    p.circle_filled(dot_c, 2.2, rgba(cfg.accent, 165));
                }
            }
        }
        // Glossy top specular edge
        p.line_segment(
            [
                Pos2::new(face.left() + 1.0, face.top() + 1.0),
                Pos2::new(face.right() - 1.0, face.top() + 1.0),
            ],
            Stroke::new(1.0_f32, Color32::from_white_alpha(38)),
        );
        // Bottom angled tip highlight
        p.line_segment(
            [
                Pos2::new(face.left(), face.bottom()),
                Pos2::new(face.right(), face.bottom()),
            ],
            Stroke::new(
                1.2_f32,
                if active {
                    cfg.accent
                } else {
                    Color32::from_white_alpha(26)
                },
            ),
        );

        p.rect_stroke(
            kr,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 3,
                se: 3,
            },
            Stroke::new(
                1.0_f32,
                if active {
                    cfg.accent
                } else {
                    Color32::from_rgb(8, 10, 14)
                },
            ),
            StrokeKind::Inside,
        );

        if active {
            p.circle_filled(
                Pos2::new(kr.center().x, rect.top() + 3.0),
                3.0,
                rgba(cfg.accent, 110),
            );
            p.circle_filled(Pos2::new(kr.center().x, rect.top() + 3.0), 1.8, cfg.accent);
        }
    }

    (note_ons, note_offs)
}

/// 48-band recessed OLED logarithmic FFT Frequency Spectrum Analyzer (`20 Hz – 20 kHz`)
/// with decaying peak-hold caps and an optional active filter cutoff cursor overlay.
pub fn draw_oled_spectrum(
    ui: &mut Ui,
    bars_db: &[f32],
    peak_hold: &mut [f32; 48],
    cutoff_hz: Option<f32>,
    accent: Color32,
    size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(38, 48, 66)),
        StrokeKind::Inside,
    );

    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 6.0, rect.top() + 16.0),
        Pos2::new(rect.right() - 6.0, rect.bottom() - 13.0),
    );

    // Header label
    p.text(
        Pos2::new(rect.left() + 7.0, rect.top() + 8.5),
        egui::Align2::LEFT_CENTER,
        "SPECTRUM  20Hz – 20kHz",
        FontId::monospace(8.5),
        SILKSCREEN_DIM,
    );

    // dB horizontal grid lines
    for &(db, lbl) in &[(-12.0_f32, "-12"), (-24.0_f32, "-24"), (-48.0_f32, "-48")] {
        let norm = ((db + 72.0) / 72.0).clamp(0.0, 1.0);
        let y = plot.bottom() - norm * plot.height();
        p.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(0.6_f32, Color32::from_rgb(19, 27, 39)),
        );
        p.text(
            Pos2::new(plot.right() - 1.0, y - 4.0),
            egui::Align2::RIGHT_CENTER,
            lbl,
            FontId::monospace(7.2),
            Color32::from_rgb(64, 76, 98),
        );
    }

    // Logarithmic frequency grid & bottom axis ticks
    let f_min = 20.0_f32;
    let f_max = 20_000.0_f32;
    let log_min = f_min.ln();
    let log_span = (f_max.ln() - log_min).max(1e-4);
    for &(hz, lbl) in &[
        (50.0_f32, "50"),
        (100.0, "100"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10_000.0, "10k"),
        (20_000.0, "20k"),
    ] {
        let t = ((hz.ln() - log_min) / log_span).clamp(0.0, 1.0);
        let x = plot.left() + t * plot.width();
        p.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            Stroke::new(0.6_f32, Color32::from_rgb(20, 28, 40)),
        );
        p.text(
            Pos2::new(x, rect.bottom() - 6.0),
            if hz >= 19_000.0 {
                egui::Align2::RIGHT_CENTER
            } else {
                egui::Align2::CENTER_CENTER
            },
            lbl,
            FontId::monospace(7.5),
            Color32::from_rgb(92, 106, 130),
        );
    }

    // 48 logarithmic spectrum bars + peak-hold caps
    let count = peak_hold.len();
    let slot_w = plot.width() / count as f32;
    let bar_w = (slot_w - 1.2).max(1.2);
    for (i, peak_slot) in peak_hold.iter_mut().enumerate() {
        let db = bars_db.get(i).copied().unwrap_or(-96.0);
        let norm = ((db + 72.0) / 72.0).clamp(0.0, 1.0);
        *peak_slot = (*peak_slot - 0.015).max(0.0).max(norm);

        let x = plot.left() + i as f32 * slot_w + 0.6;
        if norm > 0.01 {
            let bh = norm * plot.height();
            let bar_r = Rect::from_min_max(
                Pos2::new(x, plot.bottom() - bh),
                Pos2::new(x + bar_w, plot.bottom()),
            );
            let bar_col = if db > -6.0 {
                Color32::from_rgb(251, 113, 133)
            } else if db > -15.0 {
                Color32::from_rgb(251, 191, 36)
            } else {
                rgba(accent, 195)
            };
            p.rect_filled(bar_r, CornerRadius::same(1), bar_col);
            // Bright phosphor top edge
            p.line_segment(
                [Pos2::new(x, bar_r.top()), Pos2::new(x + bar_w, bar_r.top())],
                Stroke::new(1.2_f32, brighten(bar_col, 48)),
            );
        }
        if *peak_slot > 0.02 {
            let py = plot.bottom() - (*peak_slot) * plot.height();
            p.line_segment(
                [Pos2::new(x, py), Pos2::new(x + bar_w, py)],
                Stroke::new(1.1_f32, rgba(TEXT_BRIGHT, 165)),
            );
        }
    }

    // Optional live filter cutoff cursor
    if let Some(fc) = cutoff_hz {
        let fc_c = fc.clamp(f_min, f_max);
        let cx = plot.left() + ((fc_c.ln() - log_min) / log_span) * plot.width();
        let amb = Color32::from_rgb(251, 191, 36);
        let mut y = plot.top();
        while y < plot.bottom() {
            let y1 = (y + 4.0).min(plot.bottom());
            p.line_segment(
                [Pos2::new(cx, y), Pos2::new(cx, y1)],
                Stroke::new(1.2_f32, rgba(amb, 200)),
            );
            y += 7.0;
        }
        let tag = if fc_c >= 1000.0 {
            format!("FC {:.1}k", fc_c / 1000.0)
        } else {
            format!("FC {:.0}Hz", fc_c)
        };
        let align = if cx > rect.right() - 56.0 {
            egui::Align2::RIGHT_CENTER
        } else {
            egui::Align2::LEFT_CENTER
        };
        let tx = if cx > rect.right() - 56.0 {
            cx - 3.0
        } else {
            cx + 3.0
        };
        p.text(
            Pos2::new(tx, rect.top() + 8.5),
            align,
            tag,
            FontId::monospace(8.2),
            amb,
        );
    }
}

/// Recessed OLED live Pitch / Frequency / Chromatic Tuner & Harmonics monitor.
pub fn draw_oled_frequency_monitor(
    ui: &mut Ui,
    tuner: &midnight_dsp::tuner::TunerReading,
    last_midi: Option<u8>,
    velocity: f32,
    accent: Color32,
    size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(38, 48, 66)),
        StrokeKind::Inside,
    );

    let (is_live, freq_opt, note_label, cents) = if tuner.detected && tuner.freq_hz > 20.0 {
        (
            true,
            Some(tuner.freq_hz),
            midi_note_name(tuner.midi_note),
            tuner.cents,
        )
    } else if let Some(n) = last_midi {
        let f = 440.0_f32 * 2.0_f32.powf((n as f32 - 69.0) / 12.0);
        (false, Some(f), midi_note_name(n), 0.0_f32)
    } else {
        (false, None, "--".to_string(), 0.0_f32)
    };

    // Header strip + LIVE/REF badge
    p.text(
        Pos2::new(rect.left() + 7.0, rect.top() + 8.5),
        egui::Align2::LEFT_CENTER,
        "FREQ / PITCH",
        FontId::monospace(8.5),
        SILKSCREEN_DIM,
    );
    let badge_col = if is_live {
        Color32::from_rgb(52, 211, 153)
    } else if freq_opt.is_some() {
        accent
    } else {
        Color32::from_rgb(76, 90, 114)
    };
    let badge_txt = if is_live {
        "LIVE"
    } else if freq_opt.is_some() {
        "REF"
    } else {
        "IDLE"
    };
    p.text(
        Pos2::new(rect.right() - 7.0, rect.top() + 8.5),
        egui::Align2::RIGHT_CENTER,
        badge_txt,
        FontId::monospace(8.0),
        badge_col,
    );

    // Main Hz + Note readout
    let mid_y = rect.top() + rect.height() * 0.36;
    let hz_txt = match freq_opt {
        Some(f) if f >= 1000.0 => format!("{f:.0} Hz"),
        Some(f) => format!("{f:.1} Hz"),
        None => "---.- Hz".to_string(),
    };
    p.text(
        Pos2::new(rect.left() + 8.0, mid_y),
        egui::Align2::LEFT_CENTER,
        hz_txt,
        FontId::monospace(14.0),
        if freq_opt.is_some() {
            TEXT_BRIGHT
        } else {
            SILKSCREEN_DIM
        },
    );
    p.text(
        Pos2::new(rect.right() - 8.0, mid_y),
        egui::Align2::RIGHT_CENTER,
        note_label,
        FontId::monospace(14.0),
        if is_live {
            Color32::from_rgb(52, 211, 153)
        } else {
            accent
        },
    );

    // Chromatic +/- 50 cent tuning bar
    let bar_y = rect.top() + rect.height() * 0.64;
    let bar_r = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, bar_y - 3.0),
        Pos2::new(rect.right() - 8.0, bar_y + 3.0),
    );
    p.rect_filled(bar_r, CornerRadius::same(2), Color32::from_rgb(16, 22, 32));
    // Center +/- 5 cent green tolerance zone
    let tol_w = bar_r.width() * 0.10;
    p.rect_filled(
        Rect::from_center_size(bar_r.center(), Vec2::new(tol_w, bar_r.height())),
        CornerRadius::same(1),
        Color32::from_rgba_unmultiplied(52, 211, 153, 55),
    );
    let c_norm = (cents.clamp(-50.0, 50.0) + 50.0) / 100.0;
    let marker_x = bar_r.left() + c_norm * bar_r.width();
    let in_tune = cents.abs() <= 5.0;
    let m_col = if !is_live {
        SILKSCREEN_DIM
    } else if in_tune {
        Color32::from_rgb(52, 211, 153)
    } else {
        Color32::from_rgb(251, 191, 36)
    };
    p.circle_filled(Pos2::new(marker_x, bar_r.center().y), 3.6, m_col);

    // Bottom harmonics / period & velocity row
    let bot_txt = if let Some(f) = freq_opt {
        let period_ms = 1000.0 / f.max(1.0);
        let h2 = f * 2.0;
        let h3 = f * 3.0;
        let fmt_h = |v: f32| {
            if v >= 1000.0 {
                format!("{:.1}k", v / 1000.0)
            } else {
                format!("{v:.0}")
            }
        };
        format!("T:{period_ms:.1}ms  2f:{}  3f:{}", fmt_h(h2), fmt_h(h3))
    } else {
        "PLAY KEY FOR FREQ".to_string()
    };
    p.text(
        Pos2::new(rect.left() + 7.0, rect.bottom() - 8.5),
        egui::Align2::LEFT_CENTER,
        bot_txt,
        FontId::monospace(7.6),
        SILKSCREEN_DIM,
    );
    p.text(
        Pos2::new(rect.right() - 7.0, rect.bottom() - 8.5),
        egui::Align2::RIGHT_CENTER,
        format!("V{:02.0}%", velocity.clamp(0.0, 1.0) * 100.0),
        FontId::monospace(7.6),
        rgba(accent, 210),
    );
}

/// Recessed OLED live Signal-Flow block diagram with LUFS, RMS, and Stereo Phase Correlation.
pub fn draw_oled_signal_flow(ui: &mut Ui, info: SignalFlowInfo<'_>, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(4), OLED_BG);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_rgb(38, 48, 66)),
        StrokeKind::Inside,
    );

    p.text(
        Pos2::new(rect.left() + 7.0, rect.top() + 8.5),
        egui::Align2::LEFT_CENTER,
        "SIGNAL PATH",
        FontId::monospace(8.5),
        SILKSCREEN_DIM,
    );
    p.text(
        Pos2::new(rect.right() - 7.0, rect.top() + 8.5),
        egui::Align2::RIGHT_CENTER,
        format!("V {:02}/{:02}", info.active_voices, info.max_voices),
        FontId::monospace(8.0),
        if info.active_voices > 0 {
            info.accent
        } else {
            SILKSCREEN_DIM
        },
    );

    // 4 connected stage boxes
    let row_y = rect.top() + rect.height() * 0.37;
    let gap = 8.0_f32;
    let inner_w = (rect.width() - 14.0).max(80.0);
    let box_w = ((inner_w - gap * 3.0) * 0.25).max(16.0);
    let box_h = 20.0_f32;
    let lv = info.level_norm.clamp(0.0, 1.0);
    for (i, &lbl) in info.stage_labels.iter().enumerate() {
        let bx = rect.left() + 7.0 + i as f32 * (box_w + gap);
        let br = Rect::from_min_size(Pos2::new(bx, row_y - box_h * 0.5), Vec2::new(box_w, box_h));
        p.rect_filled(br, CornerRadius::same(3), Color32::from_rgb(15, 21, 31));
        if lv > 0.02 {
            let glow_w = (br.width() - 2.0) * lv;
            p.rect_filled(
                Rect::from_min_size(
                    Pos2::new(br.left() + 1.0, br.bottom() - 3.5),
                    Vec2::new(glow_w, 2.5),
                ),
                CornerRadius::same(1),
                rgba(info.accent, 200),
            );
        }
        p.rect_stroke(
            br,
            CornerRadius::same(3),
            Stroke::new(
                0.9_f32,
                if lv > 0.03 {
                    rgba(info.accent, 185)
                } else {
                    Color32::from_rgb(40, 50, 68)
                },
            ),
            StrokeKind::Inside,
        );
        p.text(
            br.center() - Vec2::new(0.0, 1.0),
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(7.8),
            if lv > 0.03 { TEXT_BRIGHT } else { SILKSCREEN },
        );
        if i < 3 {
            let ax0 = br.right() + 1.0;
            let ax1 = br.right() + gap - 1.0;
            p.line_segment(
                [Pos2::new(ax0, row_y), Pos2::new(ax1, row_y)],
                Stroke::new(
                    1.1_f32,
                    if lv > 0.03 {
                        info.accent
                    } else {
                        Color32::from_rgb(56, 68, 88)
                    },
                ),
            );
        }
    }

    // LUFS / RMS numeric telemetry row
    let num_y = rect.top() + rect.height() * 0.65;
    let lufs_str = if info.lufs <= -70.0 {
        "LUFS -∞".to_string()
    } else {
        format!("LUFS {:+.1}", info.lufs)
    };
    let rms_str = if info.rms_db <= -70.0 {
        "RMS -∞".to_string()
    } else {
        format!("RMS {:.1}", info.rms_db)
    };
    p.text(
        Pos2::new(rect.left() + 7.0, num_y),
        egui::Align2::LEFT_CENTER,
        lufs_str,
        FontId::monospace(8.4),
        SILKSCREEN,
    );
    p.text(
        Pos2::new(rect.right() - 7.0, num_y),
        egui::Align2::RIGHT_CENTER,
        rms_str,
        FontId::monospace(8.4),
        SILKSCREEN_DIM,
    );

    // Stereo phase correlation bar (-1 .. 0 .. +1)
    let corr_y = rect.bottom() - 9.0;
    let corr_r = Rect::from_min_max(
        Pos2::new(rect.left() + 36.0, corr_y - 2.5),
        Pos2::new(rect.right() - 8.0, corr_y + 2.5),
    );
    p.text(
        Pos2::new(rect.left() + 7.0, corr_y),
        egui::Align2::LEFT_CENTER,
        "PHASE",
        FontId::monospace(7.4),
        SILKSCREEN_DIM,
    );
    p.rect_filled(corr_r, CornerRadius::same(2), Color32::from_rgb(16, 22, 32));
    p.line_segment(
        [
            Pos2::new(corr_r.center().x, corr_r.top() - 1.5),
            Pos2::new(corr_r.center().x, corr_r.bottom() + 1.5),
        ],
        Stroke::new(0.8_f32, Color32::from_rgb(76, 90, 114)),
    );
    let c = info.correlation.clamp(-1.0, 1.0);
    let cx = corr_r.left() + ((c + 1.0) * 0.5) * corr_r.width();
    let c_col = if c >= 0.3 {
        Color32::from_rgb(52, 211, 153)
    } else if c >= 0.0 {
        Color32::from_rgb(251, 191, 36)
    } else {
        Color32::from_rgb(251, 113, 133)
    };
    p.circle_filled(Pos2::new(cx, corr_y), 3.0, c_col);
}

/// Square phosphor CRT stereo Lissajous vectorscope / goniometer.
pub fn draw_crt_vectorscope(
    ui: &mut Ui,
    scope_l: &[f32],
    scope_r: &[f32],
    accent: Color32,
    size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(6), OLED_BG);

    let center = rect.center();
    let rad = (rect.width().min(rect.height()) * 0.42).max(12.0);
    let grid = Color32::from_rgb(24, 34, 48);
    p.circle_stroke(center, rad, Stroke::new(0.8_f32, grid));
    // Diagonal L/R axes and vertical M axis
    let d = rad * 0.707_106_77;
    p.line_segment(
        [center + Vec2::new(-d, -d), center + Vec2::new(d, d)],
        Stroke::new(0.7_f32, grid),
    );
    p.line_segment(
        [center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
        Stroke::new(0.7_f32, grid),
    );
    p.line_segment(
        [
            Pos2::new(center.x, center.y - rad),
            Pos2::new(center.x, center.y + rad),
        ],
        Stroke::new(0.7_f32, grid),
    );
    p.text(
        Pos2::new(rect.left() + 6.0, rect.top() + 8.0),
        egui::Align2::LEFT_CENTER,
        "L",
        FontId::monospace(7.5),
        SILKSCREEN_DIM,
    );
    p.text(
        Pos2::new(rect.right() - 6.0, rect.top() + 8.0),
        egui::Align2::RIGHT_CENTER,
        "R",
        FontId::monospace(7.5),
        SILKSCREEN_DIM,
    );

    let n = scope_l.len().min(scope_r.len());
    if n >= 2 {
        let step = (n / 128).max(1);
        let mut pts = Vec::with_capacity(n / step + 1);
        let mut i = 0;
        while i < n {
            let l = scope_l[i].clamp(-1.0, 1.0);
            let r = scope_r[i].clamp(-1.0, 1.0);
            let x = (l - r) * 0.707_106_77 * rad;
            let y = -(l + r) * 0.707_106_77 * rad;
            pts.push(center + Vec2::new(x, y));
            i += step;
        }
        if pts.len() >= 2 {
            p.add(Shape::line(
                pts.clone(),
                Stroke::new(3.0_f32, rgba(accent, 42)),
            ));
            p.add(Shape::line(pts, Stroke::new(1.2_f32, accent)));
        }
    }

    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(2.0_f32, Color32::from_black_alpha(150)),
        StrokeKind::Inside,
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, Color32::from_rgb(48, 58, 76)),
        StrokeKind::Inside,
    );
}
