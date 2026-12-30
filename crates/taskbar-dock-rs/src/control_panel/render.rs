use std::collections::HashMap;
use std::time::Instant;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use super::icons::{draw_battery_cell, draw_icon, rounded_rect_path, Icon};
use super::state::{AppState, HoverId, PowerMode, TogglePulse, View};
use super::theme::{
    ease_horizon, ease_out_cubic, lerp, lerp_color, rgba, with_alpha, GlassTheme, Palette, Skin,
    BODY_PAD_X, COL_GAP, METER_TICKS, METER_TICKS_SOUND, PANEL_H_CONTROLS, PANEL_RADIUS, PANEL_W,
    SWITCH_H, SWITCH_KNOB, SWITCH_W, TAB_BAR_H,
};

#[derive(Clone, Copy, Debug)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    #[inline]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HitTarget {
    pub rect: RectF,
    pub id: HoverId,
}

pub struct Renderer {
    font_regular: Font,
    font_bold: Font,
    glyph_cache: HashMap<(char, u16, bool), (Metrics, Vec<u8>)>,
    pub hits: Vec<HitTarget>,
    pub panel_rect: RectF,
    pub brightness_slider_rect: RectF,
    pub volume_slider_rect: RectF,
    pub dial_center: (f32, f32, f32), // cx, cy, r
    pub mic_slider_rect: RectF,
    pub app1_slider_rect: RectF,
    pub app2_slider_rect: RectF,
    frame_now: Instant,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        let regular_candidates = [
            // Windows
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\SegUIVar.ttf",
            // Linux
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
            // macOS
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ];
        let bold_candidates = [
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\seguisb.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/freefont/FreeSansBold.ttf",
        ];

        let reg_bytes = load_first_font(&regular_candidates)
            .expect("No system TTF font found. Please install DejaVu Sans or FreeSans.");
        let bold_bytes = load_first_font(&bold_candidates).unwrap_or_else(|| reg_bytes.clone());

        let font_regular = Font::from_bytes(reg_bytes, FontSettings::default())
            .expect("Failed to load regular font");
        let font_bold = Font::from_bytes(bold_bytes, FontSettings::default())
            .expect("Failed to load bold font");

        Self {
            font_regular,
            font_bold,
            glyph_cache: HashMap::with_capacity(512),
            hits: Vec::with_capacity(48),
            panel_rect: RectF {
                x: 0.0,
                y: 0.0,
                w: PANEL_W,
                h: PANEL_H_CONTROLS,
            },
            brightness_slider_rect: RectF {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            volume_slider_rect: RectF {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            dial_center: (0.0, 0.0, 68.0),
            mic_slider_rect: RectF {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            app1_slider_rect: RectF {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            app2_slider_rect: RectF {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            frame_now: Instant::now(),
        }
    }

    pub fn render(&mut self, pixmap: &mut Pixmap, state: &AppState, scale: f32, now: Instant) {
        self.hits.clear();
        self.frame_now = now;
        let w = pixmap.width() as f32 / scale;
        let h = pixmap.height() as f32 / scale;

        let pal = state.theme.palette();

        // Fill window edge-to-edge with zero rectangular outer box margin
        let px = 0.0_f32;
        let py = 0.0_f32;
        let panel_w = w;
        let panel_h = h;
        self.panel_rect = RectF {
            x: px,
            y: py,
            w: panel_w,
            h: panel_h,
        };

        pixmap.fill(Color::TRANSPARENT);

        // Panel unfold animation (`0.26s`, cubic-bezier(0.2, 0.78, 0.22, 1))
        let open_elapsed = now.duration_since(state.open_at).as_secs_f32();
        let open_t = ease_horizon((open_elapsed / 0.26).clamp(0.0, 1.0));
        let alpha_mult = open_t;
        let panel_dy = (1.0 - open_t) * -8.0;

        // Draw frosted glass panel surface matching the dock's dark glass & cyan rim.
        self.draw_glass_panel(
            pixmap,
            px,
            py + panel_dy,
            panel_w,
            panel_h,
            PANEL_RADIUS,
            &pal,
            state,
            scale,
            alpha_mult,
            open_elapsed,
        );

        let ox = px;
        let oy = py + panel_dy;

        // Header tabs (`.h-tabs`)
        self.draw_tab_bar(pixmap, ox, oy, panel_w, state, &pal, scale, alpha_mult);

        // Sub-view roll transition (`0.22s`, translateY 6px -> 0)
        let view_elapsed = now.duration_since(state.view_changed_at).as_secs_f32();
        let view_t = ease_horizon((view_elapsed / 0.22).clamp(0.0, 1.0));
        let body_y = oy + TAB_BAR_H + (1.0 - view_t) * 6.0;
        let body_alpha = alpha_mult * lerp(0.25, 1.0, view_t);

        match state.view {
            View::Controls => {
                match state.skin {
                    Skin::Horizon => self.draw_controls_view(
                        pixmap, ox, body_y, state, &pal, scale, body_alpha, now,
                    ),
                    Skin::Classic => self
                        .draw_classic_controls(pixmap, ox, body_y, state, &pal, scale, body_alpha),
                    Skin::Aurora => self
                        .draw_aurora_controls(pixmap, ox, body_y, state, &pal, scale, body_alpha),
                    Skin::Deck => {
                        self.draw_deck_controls(pixmap, ox, body_y, state, &pal, scale, body_alpha)
                    }
                }
            }
            View::Wifi => self.draw_wifi_view(pixmap, ox, body_y, state, &pal, scale, body_alpha),
            View::Bluetooth => {
                self.draw_bluetooth_view(pixmap, ox, body_y, state, &pal, scale, body_alpha)
            }
            View::Display => {
                self.draw_display_view(pixmap, ox, body_y, state, &pal, scale, body_alpha)
            }
            View::Sound => self.draw_sound_view(pixmap, ox, body_y, state, &pal, scale, body_alpha),
            View::Battery => {
                self.draw_battery_view(pixmap, ox, body_y, state, &pal, scale, body_alpha, now)
            }
            View::Hardware => {
                self.draw_hardware_view(pixmap, ox, body_y, state, &pal, scale, body_alpha)
            }
            View::Devices => {
                self.draw_devices_view(pixmap, ox, body_y, state, &pal, scale, body_alpha)
            }
            View::Today => self.draw_today_view(pixmap, ox, body_y, state, &pal, scale, body_alpha),
            View::GlassLive => {
                self.draw_glasslive_view(pixmap, ox, body_y, state, &pal, scale, body_alpha)
            }
            View::Notifications => {
                self.draw_notifications_view(pixmap, ox, body_y, state, &pal, scale, body_alpha)
            }
        }

        // Subtle Night Light warm overlay if enabled
        if state.night_light {
            let mut pb = PathBuilder::new();
            rounded_rect_path(&mut pb, ox, oy, panel_w, panel_h, PANEL_RADIUS);
            if let Some(path) = pb.finish() {
                let mut p = Paint::default();
                p.set_color(rgba(255, 168, 76, 0.08 * alpha_mult));
                p.anti_alias = true;
                pixmap.fill_path(
                    &path,
                    &p,
                    FillRule::Winding,
                    Transform::from_scale(scale, scale),
                    None,
                );
            }
        }
    }

    #[allow(dead_code)]
    fn draw_desktop_backdrop(
        &self,
        pixmap: &mut Pixmap,
        w: f32,
        h: f32,
        state: &AppState,
        scale: f32,
    ) {
        let tf = Transform::from_scale(scale, scale);
        let (top, mid, bot, glow_color, glow2) = state.theme.backdrop_colors();

        let mut pb = PathBuilder::new();
        if let Some(rect) = Rect::from_xywh(0.0, 0.0, w, h) {
            pb.push_rect(rect);
        }
        if let Some(path) = pb.finish() {
            if let Some(shader) = LinearGradient::new(
                Point::from_xy(0.0, 0.0),
                Point::from_xy(0.0, h),
                vec![
                    GradientStop::new(0.0, top),
                    GradientStop::new(0.55, mid),
                    GradientStop::new(1.0, bot),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let p = Paint {
                    shader,
                    ..Paint::default()
                };
                pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
            }
        }

        let dim = 1.0 - (1.0 - state.brightness / 100.0) * 0.32;
        let mut pb = PathBuilder::new();
        pb.push_circle(w * 0.72, h * 0.68, w * 0.56);
        if let Some(path) = pb.finish() {
            if let Some(shader) = RadialGradient::new(
                Point::from_xy(w * 0.72, h * 0.68),
                Point::from_xy(w * 0.72, h * 0.68),
                w * 0.56,
                vec![
                    GradientStop::new(0.0, glow_color),
                    GradientStop::new(1.0, rgba(0, 0, 0, 0.0)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let p = Paint {
                    shader,
                    ..Paint::default()
                };
                pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
            }
        }

        let mut pb = PathBuilder::new();
        pb.push_circle(w * 0.25, h * 0.22, w * 0.48);
        if let Some(path) = pb.finish() {
            if let Some(shader) = RadialGradient::new(
                Point::from_xy(w * 0.25, h * 0.22),
                Point::from_xy(w * 0.25, h * 0.22),
                w * 0.48,
                vec![
                    GradientStop::new(0.0, glow2),
                    GradientStop::new(1.0, rgba(0, 0, 0, 0.0)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let p = Paint {
                    shader,
                    ..Paint::default()
                };
                pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
            }
        }

        if dim < 0.99 {
            let mut pb = PathBuilder::new();
            if let Some(rect) = Rect::from_xywh(0.0, 0.0, w, h) {
                pb.push_rect(rect);
            }
            if let Some(path) = pb.finish() {
                let mut p = Paint::default();
                p.set_color(rgba(0, 0, 0, (1.0 - dim).clamp(0.0, 0.45)));
                pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_glass_panel(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        pal: &Palette,
        state: &AppState,
        scale: f32,
        alpha_mult: f32,
        open_elapsed: f32,
    ) {
        let tf = Transform::from_scale(scale, scale);

        let mut pb = PathBuilder::new();
        rounded_rect_path(&mut pb, x, y, w, h, r);
        if let Some(path) = pb.finish() {
            let (top_tint, mid_tint, bot_tint) = if state.theme == GlassTheme::OriginDew {
                // iOS Liquid Glass · Clear / Realistic (ultra-translucent white crystal, NOT black)
                (
                    rgba(255, 255, 255, 0.28 * alpha_mult),
                    rgba(244, 250, 255, 0.16 * alpha_mult),
                    rgba(232, 242, 255, 0.24 * alpha_mult),
                )
            } else if state.theme == GlassTheme::OriginMist {
                // iOS Liquid Glass · Frosted / Natural (airy milky-white frosted glass, NOT black!)
                (
                    rgba(245, 250, 255, 0.34 * alpha_mult),
                    rgba(225, 236, 252, 0.24 * alpha_mult),
                    rgba(210, 224, 246, 0.32 * alpha_mult),
                )
            } else if state.theme.is_dark() {
                (
                    rgba(32, 40, 56, 0.82 * alpha_mult),
                    rgba(22, 26, 36, 0.78 * alpha_mult),
                    rgba(14, 18, 28, 0.86 * alpha_mult),
                )
            } else {
                (
                    with_alpha(pal.glass_tint, alpha_mult * 1.04),
                    with_alpha(pal.glass_tint, alpha_mult * 0.92),
                    with_alpha(rgba(218, 232, 238, 0.68), alpha_mult),
                )
            };
            if let Some(shader) = LinearGradient::new(
                Point::from_xy(x, y),
                Point::from_xy(x + w * 0.4, y + h),
                vec![
                    GradientStop::new(0.0, top_tint),
                    GradientStop::new(0.55, mid_tint),
                    GradientStop::new(1.0, bot_tint),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let p = Paint {
                    shader,
                    anti_alias: true,
                    ..Paint::default()
                };
                pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
            }

            // iOS / OriginOS 7 Liquid Glass optical meniscus + diagonal curved reflection band
            if state.theme.is_liquid_glass() {
                let (top_c, mid_c, bot_c) = if state.theme == GlassTheme::OriginDew {
                    (
                        rgba(255, 255, 255, 0.56 * alpha_mult),
                        rgba(255, 255, 255, 0.0),
                        rgba(255, 255, 255, 0.34 * alpha_mult),
                    )
                } else {
                    (
                        rgba(255, 255, 255, 0.44 * alpha_mult),
                        rgba(255, 255, 255, 0.0),
                        rgba(255, 255, 255, 0.28 * alpha_mult),
                    )
                };
                if let Some(meniscus) = LinearGradient::new(
                    Point::from_xy(x, y),
                    Point::from_xy(x, y + h),
                    vec![
                        GradientStop::new(0.0, top_c),
                        GradientStop::new(0.16, mid_c),
                        GradientStop::new(0.84, mid_c),
                        GradientStop::new(1.0, bot_c),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let p = Paint {
                        shader: meniscus,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
                }
                // Static soft glossy diagonal reflection across top-left glass corner
                let gloss_a = if state.theme == GlassTheme::OriginDew {
                    0.28 * alpha_mult
                } else {
                    0.20 * alpha_mult
                };
                if let Some(gloss) = LinearGradient::new(
                    Point::from_xy(x, y),
                    Point::from_xy(x + w * 0.65, y + h * 0.42),
                    vec![
                        GradientStop::new(0.0, rgba(255, 255, 255, gloss_a)),
                        GradientStop::new(0.42, rgba(255, 255, 255, 0.0)),
                        GradientStop::new(1.0, rgba(255, 255, 255, 0.0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let p = Paint {
                        shader: gloss,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
                }
            }

            // Smooth specular glass light sweep gliding across the panel on open (zero idle cost).
            if open_elapsed < 0.72 {
                let s = (open_elapsed / 0.72).clamp(0.0, 1.0);
                let ease = ease_horizon(s);
                let sheen_x = lerp(-w * 0.55, w * 1.15, ease);
                let fade = (1.0 - s).powf(1.2) * 0.22 * alpha_mult;
                if fade > 0.002 {
                    if let Some(sheen) = LinearGradient::new(
                        Point::from_xy(x + sheen_x - 90.0, y),
                        Point::from_xy(x + sheen_x + 90.0, y + 120.0),
                        vec![
                            GradientStop::new(0.0, rgba(255, 255, 255, 0.0)),
                            GradientStop::new(0.5, rgba(255, 255, 255, fade)),
                            GradientStop::new(1.0, rgba(255, 255, 255, 0.0)),
                        ],
                        SpreadMode::Pad,
                        Transform::identity(),
                    ) {
                        let p = Paint {
                            shader: sheen,
                            anti_alias: true,
                            ..Paint::default()
                        };
                        pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
                    }
                }
            }

            // Double bevel optical glass rim (bright luminous white iOS Fresnel rim)
            let rim_boost = (1.0 - (open_elapsed / 0.65).clamp(0.0, 1.0)) * 0.24;
            let border_col = if state.theme == GlassTheme::OriginDew {
                rgba(
                    255,
                    255,
                    255,
                    (0.90 + rim_boost * 0.2).min(1.0) * alpha_mult,
                )
            } else if state.theme == GlassTheme::OriginMist {
                rgba(
                    255,
                    255,
                    255,
                    (0.68 + rim_boost * 0.4).min(1.0) * alpha_mult,
                )
            } else if state.theme.is_dark() {
                rgba(215, 232, 255, (0.34 + rim_boost) * alpha_mult)
            } else {
                with_alpha(pal.glass_inner_border, alpha_mult)
            };
            let mut stroke_paint = Paint::default();
            stroke_paint.set_color(border_col);
            stroke_paint.anti_alias = true;
            let st = Stroke {
                width: 1.5,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &stroke_paint, &st, tf, None);

            if state.theme.is_liquid_glass() {
                let mut inner_pb = PathBuilder::new();
                rounded_rect_path(
                    &mut inner_pb,
                    x + 1.5,
                    y + 1.5,
                    w - 3.0,
                    h - 3.0,
                    (r - 1.5).max(1.0),
                );
                if let Some(inner_path) = inner_pb.finish() {
                    let inner_col = if state.theme == GlassTheme::OriginDew {
                        rgba(255, 255, 255, 0.36 * alpha_mult)
                    } else {
                        rgba(255, 255, 255, 0.14 * alpha_mult)
                    };
                    let mut ip = Paint::default();
                    ip.set_color(inner_col);
                    ip.anti_alias = true;
                    let ist = Stroke {
                        width: 0.9,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&inner_path, &ip, &ist, tf, None);
                }
            }
        }
    }

    fn draw_tab_bar(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        oy: f32,
        _w: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha_mult: f32,
    ) {
        let tabs = [
            ("Controls", View::Controls),
            ("Today", View::Today),
            ("GlassLive", View::GlassLive),
        ];

        let mut tx = ox + BODY_PAD_X;
        let ty = oy + 14.0;
        let is_controls_family = matches!(
            state.view,
            View::Controls
                | View::Wifi
                | View::Bluetooth
                | View::Display
                | View::Sound
                | View::Battery
                | View::Hardware
                | View::Devices
                | View::Notifications
        );

        for (label, view) in tabs {
            let active = match view {
                View::Controls => {
                    is_controls_family && state.view != View::Today && state.view != View::GlassLive
                }
                _ => state.view == view,
            };
            let hovered = state.hovered == HoverId::Tab(view);
            let opacity = if active {
                1.0
            } else if hovered {
                0.85
            } else {
                0.56
            };
            let color = with_alpha(pal.ink, opacity * alpha_mult);
            let tw = self.draw_text(pixmap, label, tx, ty, 17.5, active, color, scale);
            self.hits.push(HitTarget {
                rect: RectF {
                    x: tx - 4.0,
                    y: oy + 6.0,
                    w: tw + 8.0,
                    h: 34.0,
                },
                id: HoverId::Tab(view),
            });
            tx += tw + 16.0;
        }

        // Right-side icon buttons: Settings, Bell, Phone
        let icons = [
            (Icon::Settings, HoverId::SettingsBtn),
            (Icon::Bell, HoverId::NotifBtn),
            (Icon::Phone, HoverId::PhoneBtn),
        ];
        let mut ix = tx + 10.0;
        for (icon, id) in icons {
            let hovered = state.hovered == id;
            let rect = RectF {
                x: ix - 4.0,
                y: oy + 9.0,
                w: 28.0,
                h: 28.0,
            };
            if hovered {
                self.fill_round_rect(
                    pixmap,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0,
                    with_alpha(pal.hover_bg, alpha_mult),
                    scale,
                );
            }
            let ic_color = with_alpha(pal.ink, if hovered { 0.92 } else { 0.62 } * alpha_mult);
            draw_icon(
                pixmap,
                icon,
                ix * scale,
                (oy + 14.0) * scale,
                18.0 * scale,
                ic_color,
            );
            self.hits.push(HitTarget { rect, id });
            ix += 32.0;
        }
    }

    fn draw_controls_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
        now: Instant,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let gap = 12.0_f32;
        let half_w = (inner_w - gap) * 0.5;
        let x1 = x0 + half_w + gap;
        let y = body_y + 10.0;

        let card_fill = if state.theme.is_dark() {
            rgba(255, 255, 255, 0.10)
        } else {
            rgba(255, 255, 255, 0.34)
        };
        let card_rim = if state.theme.is_dark() {
            rgba(255, 255, 255, 0.24)
        } else {
            rgba(255, 255, 255, 0.72)
        };
        let badge_off_bg = rgba(255, 255, 255, 0.16);
        let badge_on_bg = rgba(226, 245, 255, 0.94);
        let badge_on_fg = rgba(16, 48, 72, 0.96);

        let draw_bento_card = |renderer: &Self,
                               pm: &mut Pixmap,
                               cx: f32,
                               cy: f32,
                               cw: f32,
                               ch: f32,
                               r: f32,
                               hovered: bool| {
            let bg = if hovered { pal.hover_bg } else { card_fill };
            renderer.fill_round_rect(pm, cx, cy, cw, ch, r, with_alpha(bg, alpha), scale);
            renderer.stroke_round_rect(
                pm,
                cx + 0.5,
                cy + 0.5,
                cw - 1.0,
                ch - 1.0,
                (r - 0.5).max(1.0),
                1.0,
                with_alpha(card_rim, alpha * if hovered { 1.2 } else { 1.0 }),
                scale,
            );
        };

        // --- 1. LEFT TALL CONNECTIVITY GLASS CARD (Wi-Fi / Bluetooth / Hotspot) ---
        let conn_h = 192.0_f32;
        draw_bento_card(self, pixmap, x0, y, half_w, conn_h, 24.0, false);

        let conn_rows: [(
            Icon,
            &str,
            String,
            bool,
            f32,
            &TogglePulse,
            HoverId,
            HoverId,
        ); 3] = [
            (
                Icon::Wifi,
                "Wi-Fi",
                if state.wifi_on {
                    state.wifi_name.clone()
                } else {
                    "Off".to_string()
                },
                state.wifi_on,
                state.anim_wifi.current,
                &state.pulse_wifi,
                HoverId::WifiSwitch,
                HoverId::WifiRow,
            ),
            (
                Icon::Bluetooth,
                "Bluetooth",
                state.bt_subtitle(),
                state.bt_on,
                state.anim_bt.current,
                &state.pulse_bt,
                HoverId::BtSwitch,
                HoverId::BtRow,
            ),
            (
                Icon::Hotspot,
                "Nearby",
                if state.hotspot {
                    "On".to_string()
                } else {
                    "Off".to_string()
                },
                state.hotspot,
                state.anim_quick[4].current,
                &state.pulse_quick[4],
                HoverId::Quick(4),
                HoverId::Quick(4),
            ),
        ];

        for (i, (icon, title, sub, is_on, anim, pulse, badge_id, row_id)) in
            conn_rows.iter().enumerate()
        {
            let ry = y + 12.0 + i as f32 * 58.0;
            let anim_c = anim.clamp(0.0, 1.0);
            let row_hov = state.hovered == *row_id && *row_id != *badge_id;
            let badge_hov = state.hovered == *badge_id;
            if row_hov {
                self.fill_round_rect(
                    pixmap,
                    x0 + 8.0,
                    ry + 1.0,
                    half_w - 16.0,
                    52.0,
                    16.0,
                    with_alpha(pal.hover_bg, alpha * 0.7),
                    scale,
                );
            }
            // Circular liquid-glass icon badge with Android ripple & spring bounce
            let pop = Self::android_pop_scale(pulse, now);
            let bd = 38.0 * pop;
            let bx = x0 + 14.0 + (38.0 - bd) * 0.5;
            let by = ry + 8.0 + (38.0 - bd) * 0.5;
            let b_bg = lerp_color(
                if badge_hov {
                    rgba(255, 255, 255, 0.28)
                } else {
                    badge_off_bg
                },
                badge_on_bg,
                anim_c,
            );
            self.fill_round_rect(
                pixmap,
                bx,
                by,
                bd,
                bd,
                bd * 0.5,
                with_alpha(b_bg, alpha),
                scale,
            );
            self.draw_android_tile_ripple(
                pixmap,
                bx,
                by,
                bd,
                bd,
                bd * 0.5,
                pulse,
                rgba(255, 255, 255, 1.0),
                scale,
                alpha,
            );
            let ic_col = lerp_color(pal.ink, badge_on_fg, anim_c);
            self.draw_android_icon(
                pixmap,
                *icon,
                x0 + 23.0,
                ry + 17.0,
                20.0,
                with_alpha(ic_col, alpha),
                pulse,
                scale,
                alpha,
            );
            let sub_disp: String = if sub.chars().count() > 16 {
                let s: String = sub.chars().take(15).collect();
                format!("{s}…")
            } else {
                sub.clone()
            };
            self.draw_text(
                pixmap,
                title,
                x0 + 62.0,
                ry + 11.0,
                13.5,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                &sub_disp,
                x0 + 62.0,
                ry + 28.0,
                11.0,
                false,
                with_alpha(
                    if *is_on { pal.ink } else { pal.dim },
                    alpha * if *is_on { 0.85 } else { 0.78 },
                ),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: x0 + 8.0,
                    y: ry + 2.0,
                    w: 48.0,
                    h: 50.0,
                },
                id: *badge_id,
            });
            self.hits.push(HitTarget {
                rect: RectF {
                    x: x0 + 56.0,
                    y: ry + 2.0,
                    w: half_w - 64.0,
                    h: 50.0,
                },
                id: *row_id,
            });
        }

        // --- 2. RIGHT COLUMN: MEDIA ("Not Playing"), 2 MINI GLASS TILES, QUIET MODE PILL ---
        let media_h = 84.0_f32;
        draw_bento_card(self, pixmap, x1, y, half_w, media_h, 22.0, false);
        draw_icon(
            pixmap,
            Icon::Volume,
            (x1 + 14.0) * scale,
            (y + 13.0) * scale,
            16.0 * scale,
            with_alpha(pal.dim, alpha * 0.9),
        );
        self.draw_text(
            pixmap,
            "Media Controls",
            x1 + 14.0,
            y + 34.0,
            13.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        let media_btns: [(Icon, HoverId, f32); 3] = [
            (Icon::MediaPrev, HoverId::MediaPrev, x1 + 42.0),
            (Icon::MediaPlayPause, HoverId::MediaPlayPause, x1 + 92.0),
            (Icon::MediaNext, HoverId::MediaNext, x1 + 142.0),
        ];
        for (ic, id, bx) in media_btns {
            let hov = state.hovered == id;
            let brect = RectF {
                x: bx - 14.0,
                y: y + 52.0,
                w: 36.0,
                h: 26.0,
            };
            if hov {
                self.fill_round_rect(
                    pixmap,
                    brect.x,
                    brect.y,
                    brect.w,
                    brect.h,
                    10.0,
                    with_alpha(pal.hover_bg, alpha),
                    scale,
                );
            }
            draw_icon(
                pixmap,
                ic,
                (bx - 4.0) * scale,
                (y + 56.0) * scale,
                17.0 * scale,
                with_alpha(if hov { pal.ink } else { pal.dim }, alpha),
            );
            self.hits.push(HitTarget { rect: brect, id });
        }

        // Middle 2 mini glass tiles (Project + Devices)
        let tile_y = y + media_h + 10.0;
        let tile_w = (half_w - 10.0) * 0.5;
        let tile_h = 48.0_f32;
        for (i, (ic, id)) in [
            (Icon::Project, HoverId::ProjectBtn),
            (Icon::Gamepad, HoverId::DevicesRow),
        ]
        .iter()
        .enumerate()
        {
            let tx = x1 + i as f32 * (tile_w + 10.0);
            let hov = state.hovered == *id;
            draw_bento_card(self, pixmap, tx, tile_y, tile_w, tile_h, 18.0, hov);
            draw_icon(
                pixmap,
                *ic,
                (tx + (tile_w - 20.0) * 0.5) * scale,
                (tile_y + (tile_h - 20.0) * 0.5) * scale,
                20.0 * scale,
                with_alpha(pal.ink, alpha),
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: tx,
                    y: tile_y,
                    w: tile_w,
                    h: tile_h,
                },
                id: *id,
            });
        }

        // Quiet Mode / Do Not Disturb pill
        let qm_y = tile_y + tile_h + 10.0;
        let qm_h = 40.0_f32;
        let qm_anim = state.anim_quick[0].current.clamp(0.0, 1.0);
        let qm_pulse = &state.pulse_quick[0];
        let qm_hov = state.hovered == HoverId::Quick(0);
        let qm_pop = Self::android_pop_scale(qm_pulse, now);
        let qw = half_w * qm_pop;
        let qh = qm_h * qm_pop;
        let qx = x1 - (qw - half_w) * 0.5;
        let qy = qm_y - (qh - qm_h) * 0.5;
        draw_bento_card(self, pixmap, qx, qy, qw, qh, qh * 0.5, qm_hov);
        self.draw_android_tile_ripple(
            pixmap,
            qx,
            qy,
            qw,
            qh,
            qh * 0.5,
            qm_pulse,
            rgba(255, 255, 255, 1.0),
            scale,
            alpha,
        );
        let moon_bg = lerp_color(badge_off_bg, badge_on_bg, qm_anim);
        self.fill_round_rect(
            pixmap,
            qx + 7.0,
            qy + (qh - 26.0) * 0.5,
            26.0,
            26.0,
            13.0,
            with_alpha(moon_bg, alpha),
            scale,
        );
        self.draw_android_icon(
            pixmap,
            Icon::DoNotDisturb,
            qx + 12.0,
            qy + (qh - 16.0) * 0.5,
            16.0,
            with_alpha(lerp_color(pal.ink, badge_on_fg, qm_anim), alpha),
            qm_pulse,
            scale,
            alpha,
        );
        self.draw_text(
            pixmap,
            if state.dnd { "Quiet: On" } else { "Quiet Mode" },
            qx + 42.0,
            qy + (qh - 13.0) * 0.5,
            13.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x1,
                y: qm_y,
                w: half_w,
                h: qm_h,
            },
            id: HoverId::Quick(0),
        });

        // --- 3. HERO DARK MODE CIRCLE + QUICK FUNCTION PILLS ---
        let row2_y = y + conn_h + 14.0;
        let hero_d = 52.0_f32;
        let dm_anim = state.anim_quick[1].current.clamp(0.0, 1.0);
        let dm_pulse = &state.pulse_quick[1];
        let dm_pop = Self::android_pop_scale(dm_pulse, now);
        let hd = hero_d * dm_pop;
        let hcx = x0 + 6.0 + hero_d * 0.5;
        let hcy = row2_y + hero_d * 0.5;
        // Soft outer luminous halo matching the glowing circle in the reference photo
        self.fill_round_rect(
            pixmap,
            hcx - hd * 0.5 - 3.0,
            hcy - hd * 0.5 - 3.0,
            hd + 6.0,
            hd + 6.0,
            (hd + 6.0) * 0.5,
            rgba(220, 245, 255, (0.14 + 0.14 * dm_anim) * alpha),
            scale,
        );
        let dm_bg = lerp_color(badge_off_bg, rgba(240, 250, 255, 0.96), dm_anim);
        self.fill_round_rect(
            pixmap,
            hcx - hd * 0.5,
            hcy - hd * 0.5,
            hd,
            hd,
            hd * 0.5,
            with_alpha(dm_bg, alpha),
            scale,
        );
        self.draw_android_tile_ripple(
            pixmap,
            hcx - hd * 0.5,
            hcy - hd * 0.5,
            hd,
            hd,
            hd * 0.5,
            dm_pulse,
            rgba(255, 255, 255, 1.0),
            scale,
            alpha,
        );
        self.draw_android_icon(
            pixmap,
            Icon::DarkMode,
            hcx - 12.0,
            hcy - 12.0,
            24.0,
            with_alpha(lerp_color(pal.ink, rgba(24, 92, 168, 1.0), dm_anim), alpha),
            dm_pulse,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0 + 2.0,
                y: row2_y - 2.0,
                w: hero_d + 8.0,
                h: hero_d + 4.0,
            },
            id: HoverId::Quick(1),
        });

        // Remaining quick-function circular glass pills beside Dark Mode (every option preserved!)
        let quick_pills: [(Icon, HoverId, Option<usize>); 5] = [
            (Icon::KeepAwake, HoverId::Quick(2), Some(2)),
            (Icon::Airplane, HoverId::Quick(3), Some(3)),
            (Icon::NightLight, HoverId::Quick(5), Some(5)),
            (Icon::Captions, HoverId::Quick(6), Some(6)),
            (Icon::Accessibility, HoverId::AccessibilityBtn, None),
        ];
        let qp_start = x0 + hero_d + 22.0;
        let qp_step = (inner_w - (hero_d + 22.0)) / quick_pills.len() as f32;
        let qp_d = 42.0_f32;
        for (i, (ic, id, q_idx)) in quick_pills.iter().enumerate() {
            let cx = qp_start + i as f32 * qp_step + qp_step * 0.5;
            let cy = row2_y + hero_d * 0.5;
            let hov = state.hovered == *id;
            let anim_c = q_idx
                .map(|idx| state.anim_quick[idx].current.clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let pulse = q_idx.map(|idx| &state.pulse_quick[idx]);
            let pop = pulse
                .map(|p| Self::android_pop_scale(p, now))
                .unwrap_or(1.0);
            let d = qp_d * pop;
            let bg = lerp_color(
                if hov { pal.hover_bg } else { card_fill },
                badge_on_bg,
                anim_c,
            );
            self.fill_round_rect(
                pixmap,
                cx - d * 0.5,
                cy - d * 0.5,
                d,
                d,
                d * 0.5,
                with_alpha(bg, alpha),
                scale,
            );
            self.stroke_round_rect(
                pixmap,
                cx - d * 0.5,
                cy - d * 0.5,
                d,
                d,
                d * 0.5,
                1.0,
                with_alpha(card_rim, alpha),
                scale,
            );
            if let Some(p) = pulse {
                self.draw_android_tile_ripple(
                    pixmap,
                    cx - d * 0.5,
                    cy - d * 0.5,
                    d,
                    d,
                    d * 0.5,
                    p,
                    rgba(255, 255, 255, 1.0),
                    scale,
                    alpha,
                );
                self.draw_android_icon(
                    pixmap,
                    *ic,
                    cx - 10.0,
                    cy - 10.0,
                    20.0,
                    with_alpha(lerp_color(pal.ink, badge_on_fg, anim_c), alpha),
                    p,
                    scale,
                    alpha,
                );
            } else {
                draw_icon(
                    pixmap,
                    *ic,
                    (cx - 10.0) * scale,
                    (cy - 10.0) * scale,
                    20.0 * scale,
                    with_alpha(pal.ink, alpha),
                );
            }
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx - d * 0.5,
                    y: cy - d * 0.5,
                    w: d,
                    h: d,
                },
                id: *id,
            });
        }

        // --- 4. DISPLAY (BRIGHTNESS) THIN WHITE LIQUID GLASS SLIDER CARD ---
        let slider_card_h = 72.0_f32;
        let disp_y = row2_y + hero_d + 14.0;
        draw_bento_card(
            self,
            pixmap,
            x0,
            disp_y,
            inner_w,
            slider_card_h,
            22.0,
            false,
        );
        self.draw_text(
            pixmap,
            "Display",
            x0 + 16.0,
            disp_y + 12.0,
            13.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.brightness.round() as u32),
            x0 + inner_w - 16.0,
            disp_y + 13.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            Icon::Brightness,
            (x0 + 15.0) * scale,
            (disp_y + 39.0) * scale,
            16.0 * scale,
            with_alpha(pal.dim, alpha),
        );
        draw_icon(
            pixmap,
            Icon::Brightness,
            (x0 + inner_w - 35.0) * scale,
            (disp_y + 37.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, alpha),
        );
        let track_x = x0 + 40.0;
        let track_w = inner_w - 84.0;
        let b_hover = state.anim_meter_b_hover.current.clamp(0.0, 1.0);
        let b_th = lerp(6.0, 9.0, b_hover);
        let b_ty = disp_y + 47.0 - b_th * 0.5;
        let b_frac = (state.anim_brightness.current / 100.0).clamp(0.0, 1.0);
        self.fill_round_rect(
            pixmap,
            track_x,
            b_ty,
            track_w,
            b_th,
            b_th * 0.5,
            with_alpha(rgba(255, 255, 255, 0.22), alpha),
            scale,
        );
        self.fill_round_rect(
            pixmap,
            track_x,
            b_ty,
            (track_w * b_frac).max(b_th),
            b_th,
            b_th * 0.5,
            with_alpha(rgba(255, 255, 255, 0.96), alpha),
            scale,
        );
        self.brightness_slider_rect = RectF {
            x: track_x - 4.0,
            y: disp_y + 32.0,
            w: track_w + 8.0,
            h: 32.0,
        };
        self.hits.push(HitTarget {
            rect: self.brightness_slider_rect,
            id: HoverId::BrightnessSlider,
        });
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0 + 12.0,
                y: disp_y + 6.0,
                w: 84.0,
                h: 24.0,
            },
            id: HoverId::BrightnessRow,
        });

        // --- 5. SOUND (VOLUME) THIN WHITE LIQUID GLASS SLIDER CARD ---
        let snd_y = disp_y + slider_card_h + 12.0;
        draw_bento_card(self, pixmap, x0, snd_y, inner_w, slider_card_h, 22.0, false);
        self.draw_text(
            pixmap,
            "Sound",
            x0 + 16.0,
            snd_y + 12.0,
            13.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        let v_lbl = if state.muted {
            "Muted".to_string()
        } else {
            format!("{}%", state.volume.round() as u32)
        };
        self.draw_text_right(
            pixmap,
            &v_lbl,
            x0 + inner_w - 16.0,
            snd_y + 13.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        let vol_ic = if state.muted || state.volume <= 0.0 {
            Icon::VolumeMuted
        } else {
            Icon::Volume
        };
        self.draw_android_icon(
            pixmap,
            vol_ic,
            x0 + 15.0,
            snd_y + 39.0,
            16.0,
            with_alpha(
                lerp_color(pal.dim, rgba(248, 113, 113, 1.0), state.anim_mute.current),
                alpha,
            ),
            &state.pulse_mute,
            scale,
            alpha,
        );
        draw_icon(
            pixmap,
            Icon::Volume,
            (x0 + inner_w - 35.0) * scale,
            (snd_y + 37.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, alpha),
        );
        let v_hover = state.anim_meter_v_hover.current.clamp(0.0, 1.0);
        let v_th = lerp(6.0, 9.0, v_hover);
        let v_ty = snd_y + 47.0 - v_th * 0.5;
        let v_frac = if state.muted {
            0.0
        } else {
            (state.anim_volume.current / 100.0).clamp(0.0, 1.0)
        };
        self.fill_round_rect(
            pixmap,
            track_x,
            v_ty,
            track_w,
            v_th,
            v_th * 0.5,
            with_alpha(rgba(255, 255, 255, 0.22), alpha),
            scale,
        );
        if v_frac > 0.01 {
            self.fill_round_rect(
                pixmap,
                track_x,
                v_ty,
                (track_w * v_frac).max(v_th),
                v_th,
                v_th * 0.5,
                with_alpha(rgba(255, 255, 255, 0.96), alpha),
                scale,
            );
        }
        self.volume_slider_rect = RectF {
            x: track_x - 4.0,
            y: snd_y + 32.0,
            w: track_w + 8.0,
            h: 32.0,
        };
        self.hits.push(HitTarget {
            rect: self.volume_slider_rect,
            id: HoverId::VolumeSlider,
        });
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0 + 6.0,
                y: snd_y + 32.0,
                w: 30.0,
                h: 30.0,
            },
            id: HoverId::VolumeMute,
        });
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0 + 12.0,
                y: snd_y + 6.0,
                w: 84.0,
                h: 24.0,
            },
            id: HoverId::SoundRow,
        });

        // --- 6. SUBTLE TELEMETRY CAPSULE (CPU / RAM / GPU / BAT) ---
        let tel_y = snd_y + slider_card_h + 12.0;
        let tel_h = 34.0_f32;
        draw_bento_card(
            self,
            pixmap,
            x0,
            tel_y,
            inner_w,
            tel_h,
            17.0,
            state.hovered == HoverId::ReadingCpu,
        );
        let t = &state.sys.telemetry;
        let tel_txt = format!(
            "CPU {}%   ·   RAM {:.1}G   ·   GPU {}%   ·   BAT {}%",
            t.cpu_pct, t.mem_used_gb, t.gpu_pct, t.battery_pct
        );
        self.draw_text_center(
            pixmap,
            &tel_txt,
            x0 + inner_w * 0.5,
            tel_y + 10.5,
            11.5,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0,
                y: tel_y,
                w: inner_w,
                h: tel_h,
            },
            id: HoverId::ReadingCpu,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_radio_row(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        icon: Icon,
        title: &str,
        subtitle: &str,
        sub_color: Color,
        toggle_t: f32,
        pulse: &TogglePulse,
        row_hovered: bool,
        sw_hovered: bool,
        row_id: HoverId,
        sw_id: HoverId,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let row_rect = RectF {
            x: x - 4.0,
            y: y - 2.0,
            w: w - SWITCH_W - 6.0,
            h: 44.0,
        };
        let t_clamped = toggle_t.clamp(0.0, 1.0);
        let row_r = lerp(8.0, 16.0, t_clamped);
        if row_hovered {
            self.fill_round_rect(
                pixmap,
                row_rect.x,
                row_rect.y,
                row_rect.w,
                row_rect.h,
                row_r,
                with_alpha(pal.hover_bg, alpha),
                scale,
            );
        }
        self.draw_android_tile_ripple(
            pixmap,
            row_rect.x,
            row_rect.y,
            row_rect.w + SWITCH_W + 10.0,
            row_rect.h,
            row_r,
            pulse,
            pal.active,
            scale,
            alpha,
        );
        let ic_color = with_alpha(
            lerp_color(with_alpha(pal.ink, 0.58), pal.active, t_clamped),
            alpha,
        );
        self.draw_android_icon(
            pixmap,
            icon,
            x,
            y + 9.0,
            22.0,
            ic_color,
            pulse,
            scale,
            alpha,
        );
        self.draw_text(
            pixmap,
            title,
            x + 32.0,
            y + 4.0,
            14.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            subtitle,
            x + 32.0,
            y + 22.0,
            12.0,
            false,
            with_alpha(sub_color, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: row_rect,
            id: row_id,
        });

        let sw_x = x + w - SWITCH_W;
        let sw_y = y + 12.0;
        self.draw_switch(pixmap, sw_x, sw_y, toggle_t, sw_hovered, pal, scale, alpha);
        self.hits.push(HitTarget {
            rect: RectF {
                x: sw_x - 4.0,
                y: sw_y - 6.0,
                w: SWITCH_W + 8.0,
                h: SWITCH_H + 12.0,
            },
            id: sw_id,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_switch(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        t: f32,
        hovered: bool,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let t_clamped = t.clamp(0.0, 1.0);
        let track_color = lerp_color(pal.track, pal.switch_on, t_clamped);
        self.fill_round_rect(
            pixmap,
            x,
            y,
            SWITCH_W,
            SWITCH_H,
            SWITCH_H * 0.5,
            with_alpha(track_color, alpha),
            scale,
        );
        // Subtle inner track border when OFF (Android Material 3 outline style)
        if t_clamped < 0.95 {
            self.stroke_round_rect(
                pixmap,
                x + 0.5,
                y + 0.5,
                SWITCH_W - 1.0,
                SWITCH_H - 1.0,
                (SWITCH_H - 1.0) * 0.5,
                1.0,
                with_alpha(pal.hair, (1.0 - t_clamped) * alpha),
                scale,
            );
        }
        if hovered {
            self.stroke_round_rect(
                pixmap,
                x - 1.5,
                y - 1.5,
                SWITCH_W + 3.0,
                SWITCH_H + 3.0,
                (SWITCH_H + 3.0) * 0.5,
                1.5,
                rgba(255, 255, 255, 0.30 * alpha),
                scale,
            );
        }

        // Material 3 expressive thumb morph:
        // - Small circle when OFF (10.5px)
        // - Stretches horizontally into a pill mid-transition (+5.5px)
        // - Settles as a larger circle when ON (13.6px)
        let mid_stretch = (t_clamped * std::f32::consts::PI).sin();
        let knob_h = lerp(10.5, SWITCH_KNOB + 0.6, t_clamped);
        let knob_w = knob_h + 5.5 * mid_stretch;
        let max_travel = (SWITCH_W - knob_w - 4.0).max(0.0);
        // Allow gentle spring overshoot from `t` (outside 0..1) to push the thumb slightly
        let overshoot = (t - t_clamped).clamp(-0.14, 0.14);
        let knob_x = x + 2.0 + t_clamped * max_travel + overshoot * 8.0;
        let knob_y = y + (SWITCH_H - knob_h) * 0.5;
        let knob_color = lerp_color(rgba(255, 255, 255, 0.96), pal.switch_knob, t_clamped);

        // Soft Material touch/toggle halo expanding around thumb during motion
        if mid_stretch > 0.04 {
            let halo_r = SWITCH_H * (0.62 + 0.36 * mid_stretch);
            let hcx = knob_x + knob_w * 0.5;
            let hcy = y + SWITCH_H * 0.5;
            self.fill_round_rect(
                pixmap,
                hcx - halo_r,
                hcy - halo_r,
                halo_r * 2.0,
                halo_r * 2.0,
                halo_r,
                with_alpha(pal.active, 0.22 * mid_stretch * alpha),
                scale,
            );
        }

        self.fill_round_rect(
            pixmap,
            knob_x,
            knob_y,
            knob_w,
            knob_h,
            knob_h * 0.5,
            with_alpha(knob_color, alpha),
            scale,
        );
    }

    /// Tactile Android Material 3 squash-and-bounce scale curve for a toggle impulse.
    #[inline]
    fn android_pop_scale(pulse: &TogglePulse, now: Instant) -> f32 {
        match pulse.progress(now) {
            None => 1.0,
            Some((p, turning_on)) => {
                if p < 0.24 {
                    // Quick finger-press squash down
                    let k = p / 0.24;
                    lerp(1.0, if turning_on { 0.93 } else { 0.95 }, k)
                } else {
                    // Expressive spring rebound overshoot -> 1.0
                    let k = (p - 0.24) / 0.76;
                    let amp = if turning_on { 0.068 } else { 0.04 };
                    1.0 + amp * (k * std::f32::consts::PI * 1.35).sin() * (1.0 - k).powf(1.25)
                }
            }
        }
    }

    /// Draws an expanding Material You circular ripple wash clipped inside a rounded tile.
    /// Zero allocations when the pulse is idle.
    #[allow(clippy::too_many_arguments)]
    fn draw_android_tile_ripple(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        pulse: &TogglePulse,
        color: Color,
        scale: f32,
        alpha: f32,
    ) {
        let Some((p, turning_on)) = pulse.progress(self.frame_now) else {
            return;
        };
        let eased = ease_out_cubic(p);
        let fade = (1.0 - p).powf(1.35) * alpha;
        if fade <= 0.005 {
            return;
        }
        let max_r = (w * w + h * h).sqrt() * 0.54;
        let r = if turning_on {
            lerp(max_r * 0.14, max_r, eased)
        } else {
            lerp(max_r, max_r * 0.18, eased)
        };
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;

        let mut clip_pb = PathBuilder::new();
        rounded_rect_path(&mut clip_pb, x, y, w, h, radius);
        let Some(clip_path) = clip_pb.finish() else {
            return;
        };
        let Some(mut mask) = tiny_skia::Mask::new(pixmap.width(), pixmap.height()) else {
            return;
        };
        mask.fill_path(
            &clip_path,
            FillRule::Winding,
            true,
            Transform::from_scale(scale, scale),
        );

        let mut r_pb = PathBuilder::new();
        r_pb.push_circle(cx, cy, r.max(1.0));
        if let Some(r_path) = r_pb.finish() {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            let wave_alpha = if turning_on { 0.34 } else { 0.22 };
            paint.set_color(with_alpha(color, wave_alpha * fade));
            pixmap.fill_path(
                &r_path,
                &paint,
                FillRule::Winding,
                Transform::from_scale(scale, scale),
                Some(&mask),
            );
        }
        // Leading crisp ring edge on turn-ON for unmistakable Material You feel
        if turning_on && p < 0.85 {
            let mut edge_pb = PathBuilder::new();
            edge_pb.push_circle(cx, cy, (r * 0.96).max(1.0));
            if let Some(edge_path) = edge_pb.finish() {
                let mut paint = Paint::default();
                paint.anti_alias = true;
                paint.set_color(with_alpha(color, 0.38 * (1.0 - p) * alpha));
                let stroke = Stroke {
                    width: 2.0,
                    ..Stroke::default()
                };
                pixmap.stroke_path(
                    &edge_path,
                    &paint,
                    &stroke,
                    Transform::from_scale(scale, scale),
                    Some(&mask),
                );
            }
        }
    }

    /// Renders an icon with Android-style per-function micro-motion driven by `pulse`.
    #[allow(clippy::too_many_arguments)]
    fn draw_android_icon(
        &self,
        pixmap: &mut Pixmap,
        icon: Icon,
        x: f32,
        y: f32,
        size: f32,
        color: Color,
        pulse: &TogglePulse,
        scale: f32,
        alpha: f32,
    ) {
        let mut draw_x = x;
        let mut draw_y = y;
        let mut draw_sz = size;
        let cx = x + size * 0.5;
        let cy = y + size * 0.5;

        if let Some((p, turning_on)) = pulse.progress(self.frame_now) {
            let wave = (p * std::f32::consts::PI).sin();
            let decay = 1.0 - p;
            let bounce = 1.0 + (if turning_on { 0.22 } else { 0.14 }) * wave * decay.powf(0.45);
            draw_sz = size * bounce;

            match icon {
                Icon::Wifi | Icon::Hotspot => {
                    // Expanding concentric signal wave ring
                    let ring_r = size * (0.48 + 0.52 * ease_out_cubic(p));
                    self.stroke_round_rect(
                        pixmap,
                        cx - ring_r,
                        cy - ring_r,
                        ring_r * 2.0,
                        ring_r * 2.0,
                        ring_r,
                        1.4,
                        with_alpha(color, 0.42 * decay * alpha),
                        scale,
                    );
                    draw_y += if turning_on { -1.8 * wave } else { 1.0 * wave };
                }
                Icon::Airplane => {
                    // Diagonal takeoff/landing glide
                    let dir = if turning_on { 1.0 } else { -1.0 };
                    draw_x += 2.6 * wave * dir;
                    draw_y += -2.6 * wave * dir;
                }
                Icon::NightLight => {
                    // Warm expanding solar/amber glow behind icon
                    let glow_r = size * (0.55 + 0.42 * ease_out_cubic(p));
                    self.fill_round_rect(
                        pixmap,
                        cx - glow_r,
                        cy - glow_r,
                        glow_r * 2.0,
                        glow_r * 2.0,
                        glow_r,
                        rgba(255, 186, 86, 0.30 * decay * alpha),
                        scale,
                    );
                }
                Icon::DoNotDisturb | Icon::VolumeMuted | Icon::Volume => {
                    // Subtle horizontal shake/nudge
                    draw_x += (p * std::f32::consts::PI * 3.0).sin() * 1.8 * decay;
                }
                Icon::DarkMode => {
                    // Slight vertical eclipse bob + crisp pop
                    draw_y += -2.0 * wave;
                    let halo_r = size * (0.46 + 0.38 * ease_out_cubic(p));
                    self.stroke_round_rect(
                        pixmap,
                        cx - halo_r,
                        cy - halo_r,
                        halo_r * 2.0,
                        halo_r * 2.0,
                        halo_r,
                        1.2,
                        with_alpha(color, 0.32 * decay * alpha),
                        scale,
                    );
                }
                Icon::KeepAwake | Icon::Bluetooth | Icon::Captions => {
                    // Energetic vertical pop
                    draw_y += -2.2 * wave;
                }
                _ => {}
            }

            draw_x -= (draw_sz - size) * 0.5;
            draw_y -= (draw_sz - size) * 0.5;
        }

        draw_icon(
            pixmap,
            icon,
            draw_x * scale,
            draw_y * scale,
            draw_sz * scale,
            color,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_meter(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        ticks: usize,
        value: f32,
        muted: bool,
        hover_t: f32,
        base_tick_h: f32,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let lit_count = (value.clamp(0.0, 1.0) * ticks as f32).round() as usize;
        let step = w / ticks as f32;
        let tick_w = (if ticks > 40 { 2.0_f32 } else { 3.0_f32 }).min(step * 0.55);
        let tick_h = base_tick_h * lerp(1.0, 1.22, hover_t);
        let cy = y + h * 0.5;

        for i in 0..ticks {
            let tx = x + i as f32 * step + (step - tick_w) * 0.5;
            let ty = cy - tick_h * 0.5;
            let is_lit = i < lit_count;
            let op = if is_lit {
                if muted {
                    0.38
                } else {
                    0.94
                }
            } else {
                0.24
            };
            self.fill_round_rect(
                pixmap,
                tx,
                ty,
                tick_w,
                tick_h,
                tick_w * 0.5,
                with_alpha(pal.ink, op * alpha),
                scale,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_matrix_reading(
        &mut self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        value_str: &str,
        label: &str,
        lit_count: usize,
        lit_color: Color,
        hovered: bool,
        id: HoverId,
        open_s: f32,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let rect = RectF {
            x: x - 2.0,
            y: y - 4.0,
            w: w + 4.0,
            h: 66.0,
        };
        if hovered {
            self.fill_round_rect(
                pixmap,
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                10.0,
                with_alpha(pal.hover_bg, alpha),
                scale,
            );
        }
        self.draw_text_center(
            pixmap,
            value_str,
            x + w * 0.5,
            y + 1.0,
            13.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );

        // 2 rows x 10 cols dot matrix (`4x4px`, `2px` gap, staggered 18ms reveal)
        let dot = 4.0;
        let gap = 2.0;
        let mat_w = 10.0 * dot + 9.0 * gap;
        let mx = x + (w - mat_w) * 0.5;
        let my = y + 22.0;
        for row in 0..2 {
            for col in 0..10 {
                let idx = row * 10 + col;
                let dx = mx + col as f32 * (dot + gap);
                let dy = my + row as f32 * (dot + gap);
                let is_lit = idx < lit_count;
                let c = if is_lit {
                    let delay = idx as f32 * 0.018;
                    let t = ((open_s - delay) / 0.20).clamp(0.0, 1.0);
                    lerp_color(pal.dot_off, lit_color, t)
                } else {
                    pal.dot_off
                };
                self.fill_round_rect(pixmap, dx, dy, dot, dot, 1.0, with_alpha(c, alpha), scale);
            }
        }

        self.draw_text_center(
            pixmap,
            label,
            x + w * 0.5,
            y + 43.0,
            11.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        self.hits.push(HitTarget { rect, id });
    }

    // --- SUB-VIEWS ---

    fn draw_sub_header(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        y: f32,
        title: &str,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) -> f32 {
        let x0 = ox + BODY_PAD_X;
        let back_rect = RectF {
            x: x0 - 6.0,
            y: y + 4.0,
            w: 30.0,
            h: 30.0,
        };
        if state.hovered == HoverId::BackBtn {
            self.fill_round_rect(
                pixmap,
                back_rect.x,
                back_rect.y,
                back_rect.w,
                back_rect.h,
                8.0,
                with_alpha(pal.hover_bg, alpha),
                scale,
            );
        }
        draw_icon(
            pixmap,
            Icon::ChevronLeft,
            x0 * scale,
            (y + 10.0) * scale,
            18.0 * scale,
            with_alpha(pal.ink, alpha),
        );
        self.hits.push(HitTarget {
            rect: back_rect,
            id: HoverId::BackBtn,
        });
        self.draw_text(
            pixmap,
            title,
            x0 + 28.0,
            y + 10.0,
            16.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        y + 44.0
    }

    // --- ADDITIONAL GLASSLINE SKINS: CLASSIC, AURORA, DECK ---

    #[allow(clippy::too_many_arguments)]
    fn draw_pill_slider(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        value: f32,
        muted: bool,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let r = h * 0.5;
        self.fill_round_rect(
            pixmap,
            x,
            y,
            w,
            h,
            r,
            with_alpha(pal.track, alpha * 0.85),
            scale,
        );
        let fill_w = (w * value.clamp(0.0, 1.0)).max(h);
        let fill_c = if muted {
            with_alpha(pal.dim, 0.55)
        } else {
            pal.switch_on
        };
        self.fill_round_rect(
            pixmap,
            x,
            y,
            fill_w.min(w),
            h,
            r,
            with_alpha(fill_c, alpha),
            scale,
        );
        // Inner thumb dot
        let kx = (x + fill_w - h + 4.0).clamp(x + 4.0, x + w - h + 4.0);
        self.fill_round_rect(
            pixmap,
            kx,
            y + 4.0,
            h - 8.0,
            h - 8.0,
            (h - 8.0) * 0.5,
            with_alpha(pal.switch_knob, alpha),
            scale,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_ring_gauge(
        &mut self,
        pixmap: &mut Pixmap,
        cx: f32,
        cy: f32,
        r: f32,
        pct: f32,
        color: Color,
        val_str: &str,
        label: &str,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let tf = Transform::from_scale(scale, scale);
        // Track circle
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, r);
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(with_alpha(pal.track, alpha));
            p.anti_alias = true;
            pixmap.stroke_path(
                &path,
                &p,
                &Stroke {
                    width: 5.5,
                    ..Stroke::default()
                },
                tf,
                None,
            );
        }
        // Progress arc
        let sweep = (pct.clamp(0.0, 100.0) / 100.0) * 359.0;
        let mut pb = PathBuilder::new();
        let start = -90.0_f32.to_radians();
        let end = (-90.0 + sweep).to_radians();
        for i in 0..=36 {
            let a = start + (end - start) * (i as f32 / 36.0);
            let px = cx + a.cos() * r;
            let py = cy + a.sin() * r;
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(with_alpha(color, alpha));
            p.anti_alias = true;
            pixmap.stroke_path(
                &path,
                &p,
                &Stroke {
                    width: 5.5,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                },
                tf,
                None,
            );
        }
        self.draw_text_center(
            pixmap,
            val_str,
            cx,
            cy - 8.0,
            13.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_center(
            pixmap,
            label,
            cx,
            cy + r + 10.0,
            11.5,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
    }

    fn draw_classic_controls(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let half = (inner_w - 14.0) * 0.5;
        let mut y = body_y + 14.0;

        // 2x radio cards with blue circle icons
        for (i, (icon, title, sub, on, sw_id, row_id)) in [
            (
                Icon::Wifi,
                "Wi-Fi",
                if state.wifi_on {
                    state.wifi_name.as_str()
                } else {
                    "Off"
                },
                state.wifi_on,
                HoverId::WifiSwitch,
                HoverId::WifiRow,
            ),
            (
                Icon::Bluetooth,
                "Bluetooth",
                if state.bt_on {
                    if state.bt_devices.is_empty() {
                        "Not connected"
                    } else {
                        "Connected"
                    }
                } else {
                    "Off"
                },
                state.bt_on,
                HoverId::BtSwitch,
                HoverId::BtRow,
            ),
        ]
        .iter()
        .enumerate()
        {
            let cx = x0 + i as f32 * (half + 14.0);
            self.fill_round_rect(
                pixmap,
                cx,
                y,
                half,
                66.0,
                18.0,
                with_alpha(pal.card_bg, alpha),
                scale,
            );
            let circ_c = if *on { pal.classic_blue } else { pal.track };
            self.fill_round_rect(
                pixmap,
                cx + 14.0,
                y + 14.0,
                38.0,
                38.0,
                19.0,
                with_alpha(circ_c, alpha),
                scale,
            );
            draw_icon(
                pixmap,
                *icon,
                (cx + 23.0) * scale,
                (y + 23.0) * scale,
                20.0 * scale,
                rgba(255, 255, 255, if *on { 1.0 } else { 0.65 } * alpha),
            );
            self.draw_text(
                pixmap,
                title,
                cx + 62.0,
                y + 16.0,
                14.0,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                sub,
                cx + 62.0,
                y + 36.0,
                11.5,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx + 10.0,
                    y: y + 10.0,
                    w: 46.0,
                    h: 46.0,
                },
                id: *sw_id,
            });
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx + 56.0,
                    y,
                    w: half - 56.0,
                    h: 66.0,
                },
                id: *row_id,
            });
        }

        y += 82.0;

        // Brightness & Sound pill slider cards
        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            64.0,
            18.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            "Brightness",
            x0 + 16.0,
            y + 10.0,
            12.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.brightness.round() as u32),
            x0 + inner_w - 16.0,
            y + 10.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        self.brightness_slider_rect = RectF {
            x: x0 + 16.0,
            y: y + 32.0,
            w: inner_w - 32.0,
            h: 20.0,
        };
        self.draw_pill_slider(
            pixmap,
            x0 + 16.0,
            y + 32.0,
            inner_w - 32.0,
            20.0,
            state.brightness / 100.0,
            false,
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: self.brightness_slider_rect,
            id: HoverId::BrightnessSlider,
        });
        y += 76.0;

        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            64.0,
            18.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            if state.muted {
                "Sound · Muted"
            } else {
                "Sound · Speakers"
            },
            x0 + 16.0,
            y + 10.0,
            12.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.volume.round() as u32),
            x0 + inner_w - 16.0,
            y + 10.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        self.volume_slider_rect = RectF {
            x: x0 + 16.0,
            y: y + 32.0,
            w: inner_w - 32.0,
            h: 20.0,
        };
        self.draw_pill_slider(
            pixmap,
            x0 + 16.0,
            y + 32.0,
            inner_w - 32.0,
            20.0,
            state.volume / 100.0,
            state.muted,
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: self.volume_slider_rect,
            id: HoverId::VolumeSlider,
        });
        y += 80.0;

        // 6 circular quick-switch buttons (3x2 grid)
        let q_items: [(Icon, &str, usize); 6] = [
            (Icon::DoNotDisturb, "DND", 0),
            (Icon::DarkMode, "Dark", 1),
            (Icon::KeepAwake, "Awake", 2),
            (Icon::Airplane, "Plane", 3),
            (Icon::Hotspot, "Hotspot", 4),
            (Icon::NightLight, "Night", 5),
        ];
        let cw = inner_w / 3.0;
        for (i, (icon, label, idx)) in q_items.iter().enumerate() {
            let col = i % 3;
            let row = i / 3;
            let cx = x0 + col as f32 * cw + cw * 0.5;
            let cy = y + row as f32 * 70.0;
            let on = state.quick_state(*idx);
            let anim = state
                .anim_quick
                .get(*idx)
                .map(|a| a.current)
                .unwrap_or(if on { 1.0 } else { 0.0 });
            let pulse = &state.pulse_quick[(*idx).min(7)];
            let anim_c = anim.clamp(0.0, 1.0);
            let pop = Self::android_pop_scale(pulse, self.frame_now);
            let d = 44.0 * pop;
            let bx = cx - d * 0.5;
            let by = cy + 22.0 - d * 0.5;
            // Android Material You shape morph: squircle (13px) OFF -> full circle (22px) ON
            let morph_r = lerp(13.0, d * 0.5, anim_c);
            let bg = lerp_color(pal.card_bg, pal.classic_blue, anim_c);
            let ic = lerp_color(pal.ink, rgba(255, 255, 255, 1.0), anim_c);
            self.fill_round_rect(pixmap, bx, by, d, d, morph_r, with_alpha(bg, alpha), scale);
            self.draw_android_tile_ripple(
                pixmap,
                bx,
                by,
                d,
                d,
                morph_r,
                pulse,
                rgba(255, 255, 255, 1.0),
                scale,
                alpha,
            );
            self.draw_android_icon(
                pixmap,
                *icon,
                cx - 10.0,
                cy + 12.0,
                20.0,
                with_alpha(ic, alpha),
                pulse,
                scale,
                alpha,
            );
            let label_col = lerp_color(pal.dim, pal.ink, anim_c);
            self.draw_text_center(
                pixmap,
                label,
                cx,
                cy + 48.0,
                11.0,
                on,
                with_alpha(label_col, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx - 26.0,
                    y: cy - 2.0,
                    w: 52.0,
                    h: 64.0,
                },
                id: HoverId::Quick(*idx),
            });
        }
        y += 146.0;

        // Hardware summary bar
        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            42.0,
            14.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        let summary = format!(
            "CPU {}%   ·   RAM {:.1} GB   ·   GPU {}%   ·   BAT {}%",
            state.sys.telemetry.cpu_pct,
            state.sys.telemetry.mem_used_gb,
            state.sys.telemetry.gpu_pct,
            state.sys.telemetry.battery_pct
        );
        self.draw_text_center(
            pixmap,
            &summary,
            ox + PANEL_W * 0.5,
            y + 14.0,
            11.5,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0,
                y,
                w: inner_w,
                h: 42.0,
            },
            id: HoverId::ReadingCpu,
        });
        y += 52.0;

        // Devices row
        let dev_rect = RectF {
            x: x0 - 4.0,
            y,
            w: inner_w + 8.0,
            h: 36.0,
        };
        draw_icon(
            pixmap,
            Icon::Gamepad,
            x0 * scale,
            (y + 8.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, 0.9 * alpha),
        );
        self.draw_text(
            pixmap,
            "Devices",
            x0 + 30.0,
            y + 10.0,
            13.5,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            Icon::ChevronRight,
            (x0 + inner_w - 16.0) * scale,
            (y + 9.0) * scale,
            18.0 * scale,
            with_alpha(pal.dim, alpha),
        );
        self.hits.push(HitTarget {
            rect: dev_rect,
            id: HoverId::DevicesRow,
        });
    }

    fn draw_aurora_controls(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let half = (inner_w - 14.0) * 0.5;
        let mut y = body_y + 14.0;

        // Pill cards for Wi-Fi & Bluetooth (physical lift + sliding toggle dot + glow!)
        for (i, (icon, title, sub, anim, sw_id, row_id)) in [
            (
                Icon::Wifi,
                "Wi-Fi",
                if state.wifi_on {
                    state.wifi_name.as_str()
                } else {
                    "Off"
                },
                state.anim_wifi.current,
                HoverId::WifiSwitch,
                HoverId::WifiRow,
            ),
            (
                Icon::Bluetooth,
                "Bluetooth",
                if state.bt_on {
                    if state.bt_devices.is_empty() {
                        "Not connected"
                    } else {
                        "Connected"
                    }
                } else {
                    "Off"
                },
                state.anim_bt.current,
                HoverId::BtSwitch,
                HoverId::BtRow,
            ),
        ]
        .iter()
        .enumerate()
        {
            let cx = x0 + i as f32 * (half + 14.0);
            let pulse = if i == 0 {
                &state.pulse_wifi
            } else {
                &state.pulse_bt
            };
            let anim_c = anim.clamp(0.0, 1.0);
            let pop = Self::android_pop_scale(pulse, self.frame_now);
            let cw = half * pop;
            let ch = 60.0 * pop;
            let lift = -3.0 * anim_c;
            let dx = cx - (cw - half) * 0.5;
            let cy = y + lift - (ch - 60.0) * 0.5;
            let morph_r = lerp(18.0, 30.0, anim_c);
            let bg = lerp_color(pal.card_bg, pal.card_active_bg, anim_c);
            let border = lerp_color(pal.glass_inner_border, pal.active, anim_c);
            let ic = lerp_color(pal.ink, pal.active, anim_c);
            let border_w = 1.2 + 0.7 * anim_c;
            self.fill_round_rect(
                pixmap,
                dx,
                cy,
                cw,
                ch,
                morph_r,
                with_alpha(bg, alpha),
                scale,
            );
            self.draw_android_tile_ripple(
                pixmap, dx, cy, cw, ch, morph_r, pulse, pal.active, scale, alpha,
            );
            self.stroke_round_rect(
                pixmap,
                dx,
                cy,
                cw,
                ch,
                morph_r,
                border_w,
                with_alpha(border, alpha * (0.45 + 0.45 * anim_c)),
                scale,
            );
            self.draw_android_icon(
                pixmap,
                *icon,
                dx + 18.0,
                cy + 19.0,
                22.0,
                with_alpha(ic, alpha),
                pulse,
                scale,
                alpha,
            );
            self.draw_text(
                pixmap,
                title,
                cx + 48.0,
                cy + 14.0,
                13.5,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                sub,
                cx + 48.0,
                cy + 32.0,
                11.5,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            // Smooth sliding mini toggle pill on the right side of the card
            let sw_x = cx + half - 36.0;
            let sw_y = cy + 14.0;
            let track_col = lerp_color(pal.track, pal.active, *anim);
            self.fill_round_rect(
                pixmap,
                sw_x,
                sw_y,
                24.0,
                12.0,
                6.0,
                with_alpha(track_col, alpha * 0.85),
                scale,
            );
            let knob_x = sw_x + 2.0 + 12.0 * *anim;
            self.fill_round_rect(
                pixmap,
                knob_x,
                sw_y + 2.0,
                8.0,
                8.0,
                4.0,
                with_alpha(rgba(255, 255, 255, 1.0), alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx,
                    y,
                    w: 46.0,
                    h: 60.0,
                },
                id: *sw_id,
            });
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx + 46.0,
                    y,
                    w: half - 46.0,
                    h: 60.0,
                },
                id: *row_id,
            });
        }
        y += 76.0;

        // Smooth animated pill sliders
        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            56.0,
            28.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            Icon::Brightness,
            (x0 + 18.0) * scale,
            (y + 18.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, alpha),
        );
        self.brightness_slider_rect = RectF {
            x: x0 + 48.0,
            y: y + 19.0,
            w: inner_w - 108.0,
            h: 18.0,
        };
        self.draw_pill_slider(
            pixmap,
            x0 + 48.0,
            y + 19.0,
            inner_w - 108.0,
            18.0,
            state.anim_brightness.current / 100.0,
            false,
            pal,
            scale,
            alpha,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.brightness.round() as u32),
            x0 + inner_w - 18.0,
            y + 21.0,
            12.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: self.brightness_slider_rect,
            id: HoverId::BrightnessSlider,
        });
        y += 66.0;

        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            56.0,
            28.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        self.draw_android_tile_ripple(
            pixmap,
            x0,
            y,
            inner_w,
            56.0,
            28.0,
            &state.pulse_mute,
            rgba(248, 113, 113, 1.0),
            scale,
            alpha,
        );
        let mute_pop =
            1.0 + 0.18 * (state.anim_mute.current.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
        let mute_sz = 20.0 * mute_pop;
        let mute_col = lerp_color(pal.ink, rgba(248, 113, 113, 1.0), state.anim_mute.current);
        self.draw_android_icon(
            pixmap,
            if state.muted {
                Icon::VolumeMuted
            } else {
                Icon::Volume
            },
            x0 + 28.0 - mute_sz * 0.5,
            y + 28.0 - mute_sz * 0.5,
            mute_sz,
            with_alpha(mute_col, alpha),
            &state.pulse_mute,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0 + 8.0,
                y: y + 8.0,
                w: 36.0,
                h: 40.0,
            },
            id: HoverId::VolumeMute,
        });
        self.volume_slider_rect = RectF {
            x: x0 + 48.0,
            y: y + 19.0,
            w: inner_w - 108.0,
            h: 18.0,
        };
        self.draw_pill_slider(
            pixmap,
            x0 + 48.0,
            y + 19.0,
            inner_w - 108.0,
            18.0,
            state.anim_volume.current / 100.0,
            state.muted,
            pal,
            scale,
            alpha,
        );
        let v_lbl = if state.muted {
            "Mute".to_string()
        } else {
            format!("{}%", state.volume.round() as u32)
        };
        self.draw_text_right(
            pixmap,
            &v_lbl,
            x0 + inner_w - 18.0,
            y + 21.0,
            12.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: self.volume_slider_rect,
            id: HoverId::VolumeSlider,
        });
        y += 74.0;

        // Dynamic customizable quick switches row (1..=8 toggles configured in GlassLive)
        let all_quick: [(Icon, &str, usize); 8] = [
            (Icon::DoNotDisturb, "DND", 0),
            (Icon::DarkMode, "Dark", 1),
            (Icon::KeepAwake, "Awake", 2),
            (Icon::Airplane, "Flight", 3),
            (Icon::Hotspot, "Hotspot", 4),
            (Icon::NightLight, "Night", 5),
            (Icon::Captions, "Capt.", 6),
            (Icon::Accessibility, "Access", 7),
        ];
        let active_slots: Vec<(Icon, &str, usize)> = state
            .quick_slots
            .iter()
            .filter_map(|&id| all_quick.get(id).copied())
            .take(8)
            .collect();
        let n_slots = active_slots.len().max(1);
        let step = inner_w / n_slots as f32;
        let btn_r = if n_slots >= 7 { 19.0 } else { 21.0 };
        let btn_d = btn_r * 2.0;
        for (i, (icon, label, idx)) in active_slots.iter().enumerate() {
            let cx = x0 + i as f32 * step + step * 0.5;
            let on = state.quick_state(*idx);
            let anim = state
                .anim_quick
                .get(*idx)
                .map(|a| a.current)
                .unwrap_or(if on { 1.0 } else { 0.0 });
            let hovered = state.hovered == HoverId::Quick(*idx);
            let pulse = &state.pulse_quick[(*idx).min(7)];
            let anim_c = anim.clamp(0.0, 1.0);
            let off_bg = if hovered { pal.hover_bg } else { pal.card_bg };
            let bg = lerp_color(off_bg, pal.active, anim_c);
            let ic = lerp_color(pal.ink, pal.switch_knob, anim_c);
            // Android Material You shape morph + tactile press-dip/overshoot bounce + lift
            let pop = Self::android_pop_scale(pulse, self.frame_now);
            let cur_r = btn_r * pop;
            let morph_r = lerp(cur_r * 0.58, cur_r, anim_c);
            let lift = -3.0 * anim_c;
            let cy_center = y + btn_r + lift;
            if anim_c > 0.02 {
                let ring_r = cur_r + 2.8 * anim_c;
                let ring_mr = lerp(ring_r * 0.58, ring_r, anim_c);
                self.stroke_round_rect(
                    pixmap,
                    cx - ring_r,
                    cy_center - ring_r,
                    ring_r * 2.0,
                    ring_r * 2.0,
                    ring_mr,
                    1.5,
                    with_alpha(pal.active, 0.42 * anim_c * alpha),
                    scale,
                );
            }
            self.fill_round_rect(
                pixmap,
                cx - cur_r,
                cy_center - cur_r,
                cur_r * 2.0,
                cur_r * 2.0,
                morph_r,
                with_alpha(bg, alpha),
                scale,
            );
            self.draw_android_tile_ripple(
                pixmap,
                cx - cur_r,
                cy_center - cur_r,
                cur_r * 2.0,
                cur_r * 2.0,
                morph_r,
                pulse,
                rgba(255, 255, 255, 1.0),
                scale,
                alpha,
            );
            let ic_sz = 20.0 * pop;
            self.draw_android_icon(
                pixmap,
                *icon,
                cx - ic_sz * 0.5,
                cy_center - ic_sz * 0.5,
                ic_sz,
                with_alpha(ic, alpha),
                pulse,
                scale,
                alpha,
            );
            let label_col = if hovered {
                pal.ink
            } else {
                lerp_color(pal.dim, pal.ink, anim)
            };
            self.draw_text_center(
                pixmap,
                label,
                cx,
                y + btn_d + 4.0 + lift * 0.35,
                10.0,
                on || hovered,
                with_alpha(label_col, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx - step * 0.48,
                    y: y - 2.0,
                    w: step * 0.96,
                    h: btn_d + 20.0,
                },
                id: HoverId::Quick(*idx),
            });
        }
        y += 72.0;

        // 3 Circular Gauge Rings (Processor, Memory, Graphics)
        let gstep = inner_w / 3.0;
        let t = &state.sys.telemetry;
        self.draw_ring_gauge(
            pixmap,
            x0 + gstep * 0.5,
            y + 48.0,
            34.0,
            t.cpu_pct as f32,
            pal.cpu,
            &format!("{}%", t.cpu_pct),
            "Processor",
            pal,
            scale,
            alpha,
        );
        self.draw_ring_gauge(
            pixmap,
            x0 + gstep * 1.5,
            y + 48.0,
            34.0,
            t.mem_pct as f32,
            pal.mem,
            &format!("{}%", t.mem_pct),
            "Memory",
            pal,
            scale,
            alpha,
        );
        self.draw_ring_gauge(
            pixmap,
            x0 + gstep * 2.5,
            y + 48.0,
            34.0,
            t.gpu_pct as f32,
            pal.gpu,
            &format!("{}%", t.gpu_pct),
            "Graphics",
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0,
                y: y + 8.0,
                w: inner_w,
                h: 106.0,
            },
            id: HoverId::ReadingCpu,
        });
        y += 126.0;

        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 14.0;
        let dev_rect = RectF {
            x: x0 - 4.0,
            y,
            w: inner_w + 8.0,
            h: 36.0,
        };
        draw_icon(
            pixmap,
            Icon::Gamepad,
            x0 * scale,
            (y + 8.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, 0.9 * alpha),
        );
        self.draw_text(
            pixmap,
            "Devices",
            x0 + 30.0,
            y + 10.0,
            13.5,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            Icon::ChevronRight,
            (x0 + inner_w - 16.0) * scale,
            (y + 9.0) * scale,
            18.0 * scale,
            with_alpha(pal.dim, alpha),
        );
        self.hits.push(HitTarget {
            rect: dev_rect,
            id: HoverId::DevicesRow,
        });
    }

    fn draw_deck_controls(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let left_w = inner_w * 0.68;
        let right_w = inner_w - left_w - 14.0;
        let rx = x0 + left_w + 14.0;
        let mut y = body_y + 14.0;

        // Stacked Wi-Fi & Bluetooth cards on the left
        for (i, (icon, title, sub, _on, sw_id, row_id)) in [
            (
                Icon::Wifi,
                "Wi-Fi",
                if state.wifi_on {
                    state.wifi_name.as_str()
                } else {
                    "Off"
                },
                state.wifi_on,
                HoverId::WifiSwitch,
                HoverId::WifiRow,
            ),
            (
                Icon::Bluetooth,
                "Bluetooth",
                if state.bt_on {
                    if state.bt_devices.is_empty() {
                        "Not connected"
                    } else {
                        "Connected"
                    }
                } else {
                    "Off"
                },
                state.bt_on,
                HoverId::BtSwitch,
                HoverId::BtRow,
            ),
        ]
        .iter()
        .enumerate()
        {
            let (anim, pulse) = if i == 0 {
                (state.anim_wifi.current, &state.pulse_wifi)
            } else {
                (state.anim_bt.current, &state.pulse_bt)
            };
            let anim_c = anim.clamp(0.0, 1.0);
            let pop = Self::android_pop_scale(pulse, self.frame_now);
            let dw = left_w * pop;
            let dh = 70.0 * pop;
            let dx = x0 - (dw - left_w) * 0.5;
            let cy = y + i as f32 * 82.0 - (dh - 70.0) * 0.5;
            let morph_r = lerp(16.0, 26.0, anim_c);
            let bg = lerp_color(pal.card_bg, pal.card_active_bg, anim_c);
            self.fill_round_rect(
                pixmap,
                dx,
                cy,
                dw,
                dh,
                morph_r,
                with_alpha(bg, alpha),
                scale,
            );
            self.draw_android_tile_ripple(
                pixmap, dx, cy, dw, dh, morph_r, pulse, pal.active, scale, alpha,
            );
            let ic = lerp_color(pal.ink, pal.active, anim_c);
            self.draw_android_icon(
                pixmap,
                *icon,
                dx + 18.0,
                cy + 24.0,
                22.0,
                with_alpha(ic, alpha),
                pulse,
                scale,
                alpha,
            );
            self.draw_text(
                pixmap,
                title,
                x0 + 50.0,
                cy + 16.0,
                14.5,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                sub,
                x0 + 50.0,
                cy + 36.0,
                12.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            self.draw_switch(
                pixmap,
                x0 + left_w - SWITCH_W - 14.0,
                cy + 26.0,
                anim,
                false,
                pal,
                scale,
                alpha,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: x0 + left_w - 58.0,
                    y: cy + 14.0,
                    w: 50.0,
                    h: 42.0,
                },
                id: *sw_id,
            });
            self.hits.push(HitTarget {
                rect: RectF {
                    x: x0,
                    y: cy,
                    w: left_w - 60.0,
                    h: 70.0,
                },
                id: *row_id,
            });
        }

        // Tall vertical volume bar on the right
        let vh = 152.0;
        self.fill_round_rect(
            pixmap,
            rx,
            y,
            right_w,
            vh,
            22.0,
            with_alpha(pal.track, alpha * 0.72),
            scale,
        );
        let fill_h = (vh * (state.volume / 100.0)).max(24.0);
        let fill_c = if state.muted {
            with_alpha(pal.dim, 0.5)
        } else {
            pal.switch_on
        };
        self.fill_round_rect(
            pixmap,
            rx,
            y + vh - fill_h,
            right_w,
            fill_h,
            22.0,
            with_alpha(fill_c, alpha),
            scale,
        );
        let v_lbl = if state.muted {
            "Mute".to_string()
        } else {
            format!("{}%", state.volume.round() as u32)
        };
        self.draw_text_center(
            pixmap,
            &v_lbl,
            rx + right_w * 0.5,
            y + 20.0,
            15.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            if state.muted {
                Icon::VolumeMuted
            } else {
                Icon::Volume
            },
            (rx + right_w * 0.5 - 11.0) * scale,
            (y + vh - 38.0) * scale,
            22.0 * scale,
            with_alpha(pal.switch_knob, alpha),
        );
        self.volume_slider_rect = RectF {
            x: rx,
            y,
            w: right_w,
            h: vh,
        };
        self.hits.push(HitTarget {
            rect: self.volume_slider_rect,
            id: HoverId::VolumeSlider,
        });

        y += 168.0;

        // Horizontal brightness pill
        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            54.0,
            18.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            Icon::Brightness,
            (x0 + 16.0) * scale,
            (y + 17.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, alpha),
        );
        self.brightness_slider_rect = RectF {
            x: x0 + 46.0,
            y: y + 18.0,
            w: inner_w - 106.0,
            h: 18.0,
        };
        self.draw_pill_slider(
            pixmap,
            x0 + 46.0,
            y + 18.0,
            inner_w - 106.0,
            18.0,
            state.brightness / 100.0,
            false,
            pal,
            scale,
            alpha,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.brightness.round() as u32),
            x0 + inner_w - 16.0,
            y + 20.0,
            12.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: self.brightness_slider_rect,
            id: HoverId::BrightnessSlider,
        });
        y += 70.0;

        // 6 circular quick switches
        let q_items: [(Icon, &str, usize); 6] = [
            (Icon::DoNotDisturb, "DND", 0),
            (Icon::DarkMode, "Dark", 1),
            (Icon::KeepAwake, "Awake", 2),
            (Icon::Airplane, "Plane", 3),
            (Icon::Hotspot, "Hotspot", 4),
            (Icon::NightLight, "Night", 5),
        ];
        let step = inner_w / 6.0;
        for (i, (icon, label, idx)) in q_items.iter().enumerate() {
            let cx = x0 + i as f32 * step + step * 0.5;
            let on = state.quick_state(*idx);
            let anim = state
                .anim_quick
                .get(*idx)
                .map(|a| a.current)
                .unwrap_or(if on { 1.0 } else { 0.0 });
            let pulse = &state.pulse_quick[(*idx).min(7)];
            let anim_c = anim.clamp(0.0, 1.0);
            let pop = Self::android_pop_scale(pulse, self.frame_now);
            let d = 44.0 * pop;
            let bx = cx - d * 0.5;
            let by = y + 22.0 - d * 0.5;
            // Android Material You shape morph: squircle (13px) OFF -> full circle (22px) ON
            let morph_r = lerp(13.0, d * 0.5, anim_c);
            let bg = lerp_color(pal.card_bg, pal.active, anim_c);
            let ic = lerp_color(pal.ink, pal.switch_knob, anim_c);
            self.fill_round_rect(pixmap, bx, by, d, d, morph_r, with_alpha(bg, alpha), scale);
            self.draw_android_tile_ripple(
                pixmap,
                bx,
                by,
                d,
                d,
                morph_r,
                pulse,
                rgba(255, 255, 255, 1.0),
                scale,
                alpha,
            );
            self.draw_android_icon(
                pixmap,
                *icon,
                cx - 10.0,
                y + 12.0,
                20.0,
                with_alpha(ic, alpha),
                pulse,
                scale,
                alpha,
            );
            let label_col = lerp_color(pal.dim, pal.ink, anim_c);
            self.draw_text_center(
                pixmap,
                label,
                cx,
                y + 48.0,
                10.5,
                on,
                with_alpha(label_col, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: cx - 24.0,
                    y: y - 2.0,
                    w: 48.0,
                    h: 64.0,
                },
                id: HoverId::Quick(*idx),
            });
        }
        y += 78.0;

        // 3 metric pills
        let pw = (inner_w - 16.0) / 3.0;
        let t = &state.sys.telemetry;
        for (i, (c, lbl, val)) in [
            (pal.cpu, "CPU", format!("{}%", t.cpu_pct)),
            (pal.mem, "RAM", format!("{:.1}G", t.mem_used_gb)),
            (pal.gpu, "GPU", format!("{}%", t.gpu_pct)),
        ]
        .iter()
        .enumerate()
        {
            let px = x0 + i as f32 * (pw + 8.0);
            self.fill_round_rect(
                pixmap,
                px,
                y,
                pw,
                48.0,
                14.0,
                with_alpha(pal.card_bg, alpha),
                scale,
            );
            self.fill_round_rect(
                pixmap,
                px + 14.0,
                y + 19.0,
                10.0,
                10.0,
                5.0,
                with_alpha(*c, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                lbl,
                px + 30.0,
                y + 17.0,
                11.5,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            self.draw_text_right(
                pixmap,
                val,
                px + pw - 14.0,
                y + 16.0,
                13.5,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: RectF {
                    x: px,
                    y,
                    w: pw,
                    h: 48.0,
                },
                id: HoverId::ReadingCpu,
            });
        }
        y += 66.0;

        let dev_rect = RectF {
            x: x0 - 4.0,
            y,
            w: inner_w + 8.0,
            h: 36.0,
        };
        draw_icon(
            pixmap,
            Icon::Gamepad,
            x0 * scale,
            (y + 8.0) * scale,
            20.0 * scale,
            with_alpha(pal.ink, 0.9 * alpha),
        );
        self.draw_text(
            pixmap,
            "Devices",
            x0 + 30.0,
            y + 10.0,
            13.5,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        draw_icon(
            pixmap,
            Icon::ChevronRight,
            (x0 + inner_w - 16.0) * scale,
            (y + 9.0) * scale,
            18.0 * scale,
            with_alpha(pal.dim, alpha),
        );
        self.hits.push(HitTarget {
            rect: dev_rect,
            id: HoverId::DevicesRow,
        });
    }

    fn draw_wifi_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Wi-Fi", state, pal, scale, alpha);
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 14.0;

        let is_connected = state.wifi_on
            && state.wifi_name != "Not connected"
            && state.wifi_name != "Checking..."
            && state.wifi_name != "Off";
        let wifi_title = if state.wifi_on {
            state.wifi_name.as_str()
        } else {
            "Wi-Fi is Off"
        };
        let wifi_sub = if state.wifi_on {
            if is_connected {
                "Connected, secured"
            } else {
                "No network connected"
            }
        } else {
            "Turn on to connect"
        };
        self.draw_text(
            pixmap,
            wifi_title,
            x0,
            y + 2.0,
            15.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            wifi_sub,
            x0,
            y + 22.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        let sw_x = x0 + inner_w - SWITCH_W;
        self.draw_switch(
            pixmap,
            sw_x,
            y + 10.0,
            state.anim_wifi.current,
            state.hovered == HoverId::WifiSwitch,
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: sw_x - 4.0,
                y: y + 4.0,
                w: SWITCH_W + 8.0,
                h: 30.0,
            },
            id: HoverId::WifiSwitch,
        });

        if is_connected {
            let btn_w = 88.0;
            let btn_h = 26.0;
            let btn_x = sw_x - btn_w - 10.0;
            let btn_y = y + 8.0;
            let btn_rect = RectF {
                x: btn_x,
                y: btn_y,
                w: btn_w,
                h: btn_h,
            };
            let bg = if state.hovered == HoverId::SubItem(98) {
                pal.hover_bg
            } else {
                pal.card_bg
            };
            self.fill_round_rect(
                pixmap,
                btn_x,
                btn_y,
                btn_w,
                btn_h,
                7.0,
                with_alpha(bg, alpha),
                scale,
            );
            self.draw_text_center(
                pixmap,
                "Disconnect",
                btn_x + btn_w * 0.5,
                btn_y + 7.0,
                11.5,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect: btn_rect,
                id: HoverId::SubItem(98),
            });
        }

        y += 52.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 14.0;
        self.draw_text(
            pixmap,
            "Available networks",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        let ref_rect = RectF {
            x: x0 + inner_w - 22.0,
            y: y - 5.0,
            w: 24.0,
            h: 24.0,
        };
        if state.hovered == HoverId::SubItem(97) {
            self.fill_round_rect(
                pixmap,
                ref_rect.x,
                ref_rect.y,
                ref_rect.w,
                ref_rect.h,
                6.0,
                with_alpha(pal.hover_bg, alpha),
                scale,
            );
        }
        draw_icon(
            pixmap,
            Icon::Refresh,
            (x0 + inner_w - 18.0) * scale,
            (y - 2.0) * scale,
            16.0 * scale,
            with_alpha(pal.dim, alpha),
        );
        self.hits.push(HitTarget {
            rect: ref_rect,
            id: HoverId::SubItem(97),
        });
        y += 28.0;

        if state.wifi_networks.is_empty() {
            let msg = if state.sync_ready {
                "No other networks detected"
            } else {
                "Scanning networks..."
            };
            self.draw_text_center(
                pixmap,
                msg,
                ox + PANEL_W * 0.5,
                y + 40.0,
                13.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
        } else {
            for (i, name) in state.wifi_networks.iter().take(6).enumerate() {
                let rect = RectF {
                    x: x0 - 4.0,
                    y,
                    w: inner_w + 8.0,
                    h: 48.0,
                };
                if state.hovered == HoverId::SubItem(i) {
                    self.fill_round_rect(
                        pixmap,
                        rect.x,
                        rect.y,
                        rect.w,
                        rect.h,
                        9.0,
                        with_alpha(pal.hover_bg, alpha),
                        scale,
                    );
                }
                draw_icon(
                    pixmap,
                    Icon::Wifi,
                    (x0 + 4.0) * scale,
                    (y + 13.0) * scale,
                    20.0 * scale,
                    with_alpha(pal.ink, 0.85 * alpha),
                );
                self.draw_text(
                    pixmap,
                    name,
                    x0 + 34.0,
                    y + 10.0,
                    14.0,
                    false,
                    with_alpha(pal.ink, alpha),
                    scale,
                );
                self.draw_text(
                    pixmap,
                    "Available",
                    x0 + 34.0,
                    y + 28.0,
                    11.0,
                    false,
                    with_alpha(pal.dim, alpha),
                    scale,
                );
                draw_icon(
                    pixmap,
                    Icon::Lock,
                    (x0 + inner_w - 18.0) * scale,
                    (y + 15.0) * scale,
                    15.0 * scale,
                    with_alpha(pal.dim, alpha),
                );
                self.hits.push(HitTarget {
                    rect,
                    id: HoverId::SubItem(i),
                });
                y += 52.0;
            }
        }
    }

    fn draw_bluetooth_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Bluetooth", state, pal, scale, alpha);
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 14.0;

        let status = if state.bt_on {
            match state.bt_devices.len() {
                0 => "On · No devices connected".to_string(),
                1 => "On · 1 device connected".to_string(),
                n => format!("On · {} devices connected", n),
            }
        } else {
            "Off".to_string()
        };
        self.draw_text(
            pixmap,
            &status,
            x0,
            y + 8.0,
            14.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        let sw_x = x0 + inner_w - SWITCH_W;
        self.draw_switch(
            pixmap,
            sw_x,
            y + 6.0,
            state.anim_bt.current,
            state.hovered == HoverId::BtSwitch,
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: sw_x - 4.0,
                y,
                w: SWITCH_W + 8.0,
                h: 30.0,
            },
            id: HoverId::BtSwitch,
        });

        y += 46.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 14.0;
        self.draw_text(
            pixmap,
            "Connected devices",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 28.0;

        if state.bt_devices.is_empty() {
            self.fill_round_rect(
                pixmap,
                x0 - 2.0,
                y,
                inner_w + 4.0,
                62.0,
                12.0,
                with_alpha(pal.card_bg, alpha),
                scale,
            );
            self.draw_text_center(
                pixmap,
                if state.sync_ready {
                    "No Bluetooth devices connected"
                } else {
                    "Checking Bluetooth devices..."
                },
                ox + PANEL_W * 0.5,
                y + 23.0,
                13.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
        } else {
            for dev in state.bt_devices.iter().take(4) {
                self.fill_round_rect(
                    pixmap,
                    x0 - 2.0,
                    y,
                    inner_w + 4.0,
                    54.0,
                    12.0,
                    with_alpha(pal.card_bg, alpha),
                    scale,
                );
                draw_icon(
                    pixmap,
                    Icon::Bluetooth,
                    (x0 + 10.0) * scale,
                    (y + 16.0) * scale,
                    22.0 * scale,
                    with_alpha(pal.active, alpha),
                );
                self.draw_text(
                    pixmap,
                    dev,
                    x0 + 42.0,
                    y + 10.0,
                    13.5,
                    true,
                    with_alpha(pal.ink, alpha),
                    scale,
                );
                self.draw_text(
                    pixmap,
                    "Connected",
                    x0 + 42.0,
                    y + 29.0,
                    11.5,
                    false,
                    with_alpha(pal.healthy, alpha),
                    scale,
                );
                y += 62.0;
            }
        }
    }

    fn draw_display_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Display", state, pal, scale, alpha);
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 26.0;

        // 160x160 rotary Brightness dial with 51 radial ticks in a 270° arc
        let cx = ox + PANEL_W * 0.5;
        let cy = y + 86.0;
        let r = 74.0;
        self.dial_center = (cx, cy, r);
        let tf = Transform::from_scale(scale, scale);

        let ticks = 51;
        let start_deg = 135.0_f32;
        let sweep_deg = 270.0_f32;
        let lit_ticks = ((state.brightness / 100.0) * ticks as f32).round() as usize;

        for i in 0..ticks {
            let deg = start_deg + sweep_deg * (i as f32 / (ticks - 1) as f32);
            let a = deg.to_radians();
            let r_in = r - 12.0;
            let r_out = if i % 5 == 0 { r } else { r - 3.0 };
            let mut pb = PathBuilder::new();
            pb.move_to(cx + a.cos() * r_in, cy + a.sin() * r_in);
            pb.line_to(cx + a.cos() * r_out, cy + a.sin() * r_out);
            if let Some(path) = pb.finish() {
                let mut p = Paint::default();
                let op = if i < lit_ticks { 0.92 } else { 0.22 };
                p.set_color(with_alpha(pal.ink, op * alpha));
                p.anti_alias = true;
                let st = Stroke {
                    width: 2.2,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &p, &st, tf, None);
            }
        }

        // Inner circular glass knob
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, 46.0);
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(with_alpha(pal.card_bg, alpha));
            p.anti_alias = true;
            pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
            let mut sp = Paint::default();
            sp.set_color(with_alpha(pal.glass_inner_border, alpha));
            sp.anti_alias = true;
            pixmap.stroke_path(
                &path,
                &sp,
                &Stroke {
                    width: 1.5,
                    ..Stroke::default()
                },
                tf,
                None,
            );
        }

        let b_str = format!("{}%", state.brightness.round() as u32);
        self.draw_text_center(
            pixmap,
            &b_str,
            cx,
            cy - 12.0,
            26.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_center(
            pixmap,
            "Brightness",
            cx,
            cy + 16.0,
            11.5,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );

        // Indicator dot riding cleanly along the knob rim
        let indicator_a = (start_deg + sweep_deg * (state.brightness / 100.0)).to_radians();
        let mut pb = PathBuilder::new();
        pb.push_circle(
            cx + indicator_a.cos() * 46.0,
            cy + indicator_a.sin() * 46.0,
            4.0,
        );
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(with_alpha(pal.active, alpha));
            p.anti_alias = true;
            pixmap.fill_path(&path, &p, FillRule::Winding, tf, None);
        }

        y += 196.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 18.0;

        // Night light toggle row
        draw_icon(
            pixmap,
            Icon::NightLight,
            x0 * scale,
            (y + 3.0) * scale,
            22.0 * scale,
            with_alpha(
                if state.night_light {
                    pal.active
                } else {
                    pal.ink
                },
                alpha,
            ),
        );
        self.draw_text(
            pixmap,
            "Night light",
            x0 + 34.0,
            y + 6.0,
            14.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        let sw_x = x0 + inner_w - SWITCH_W;
        self.draw_switch(
            pixmap,
            sw_x,
            y + 5.0,
            if state.night_light { 1.0 } else { 0.0 },
            state.hovered == HoverId::Quick(5),
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: RectF {
                x: x0,
                y,
                w: inner_w,
                h: 34.0,
            },
            id: HoverId::Quick(5),
        });
    }

    fn draw_sound_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Sound", state, pal, scale, alpha);

        // Master 61-tick meter
        let pct_str = if state.muted {
            "Muted".into()
        } else {
            format!("{}%", state.volume.round() as u32)
        };
        self.draw_text(
            pixmap,
            &pct_str,
            x0,
            y + 4.0,
            28.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_right(
            pixmap,
            "Speakers",
            x0 + inner_w,
            y + 14.0,
            13.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 42.0;

        self.volume_slider_rect = RectF {
            x: x0,
            y,
            w: inner_w,
            h: 34.0,
        };
        self.draw_meter(
            pixmap,
            x0,
            y,
            inner_w,
            34.0,
            METER_TICKS_SOUND,
            state.volume / 100.0,
            state.muted,
            state.anim_meter_v_hover.current,
            12.0,
            pal,
            scale,
            alpha,
        );
        self.hits.push(HitTarget {
            rect: self.volume_slider_rect,
            id: HoverId::VolumeSlider,
        });
        y += 46.0;

        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 12.0;
        self.draw_text(
            pixmap,
            "Output",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 24.0;

        let outputs = [
            ("Speakers", "High Definition Audio Device"),
            ("WH-1000XM5", "Bluetooth headphones"),
        ];
        for (i, (name, desc)) in outputs.iter().enumerate() {
            let rect = RectF {
                x: x0 - 4.0,
                y,
                w: inner_w + 8.0,
                h: 46.0,
            };
            if state.output_idx == i {
                self.fill_round_rect(
                    pixmap,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    9.0,
                    with_alpha(pal.card_active_bg, alpha),
                    scale,
                );
            } else if state.hovered == HoverId::SubItem(i) {
                self.fill_round_rect(
                    pixmap,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    9.0,
                    with_alpha(pal.hover_bg, alpha),
                    scale,
                );
            }
            self.draw_text(
                pixmap,
                name,
                x0 + 8.0,
                y + 6.0,
                13.5,
                state.output_idx == i,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                desc,
                x0 + 8.0,
                y + 24.0,
                11.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            if state.output_idx == i {
                draw_icon(
                    pixmap,
                    Icon::Check,
                    (x0 + inner_w - 22.0) * scale,
                    (y + 13.0) * scale,
                    18.0 * scale,
                    with_alpha(pal.active, alpha),
                );
            }
            self.hits.push(HitTarget {
                rect,
                id: HoverId::SubItem(i),
            });
            y += 50.0;
        }

        y += 6.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 14.0;

        // Microphone slider
        draw_icon(
            pixmap,
            Icon::Mic,
            x0 * scale,
            (y + 4.0) * scale,
            18.0 * scale,
            with_alpha(pal.ink, alpha),
        );
        self.draw_text(
            pixmap,
            "Microphone",
            x0 + 26.0,
            y + 5.0,
            13.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.mic_slider_rect = RectF {
            x: x0 + 124.0,
            y,
            w: inner_w - 170.0,
            h: 26.0,
        };
        self.draw_meter(
            pixmap,
            self.mic_slider_rect.x,
            y,
            self.mic_slider_rect.w,
            26.0,
            25,
            state.mic_volume / 100.0,
            false,
            0.0,
            8.0,
            pal,
            scale,
            alpha,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.mic_volume.round() as u32),
            x0 + inner_w,
            y + 6.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 38.0;

        self.draw_text(
            pixmap,
            "Apps",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 22.0;

        self.draw_text(
            pixmap,
            "Media Player",
            x0,
            y + 5.0,
            12.5,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.app1_slider_rect = RectF {
            x: x0 + 124.0,
            y,
            w: inner_w - 170.0,
            h: 24.0,
        };
        self.draw_meter(
            pixmap,
            self.app1_slider_rect.x,
            y,
            self.app1_slider_rect.w,
            24.0,
            25,
            state.app_vol_media / 100.0,
            false,
            0.0,
            7.0,
            pal,
            scale,
            alpha,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.app_vol_media.round() as u32),
            x0 + inner_w,
            y + 5.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 32.0;

        self.draw_text(
            pixmap,
            "System Sounds",
            x0,
            y + 5.0,
            12.5,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.app2_slider_rect = RectF {
            x: x0 + 124.0,
            y,
            w: inner_w - 170.0,
            h: 24.0,
        };
        self.draw_meter(
            pixmap,
            self.app2_slider_rect.x,
            y,
            self.app2_slider_rect.w,
            24.0,
            25,
            state.app_vol_sys / 100.0,
            false,
            0.0,
            7.0,
            pal,
            scale,
            alpha,
        );
        self.draw_text_right(
            pixmap,
            &format!("{}%", state.app_vol_sys.round() as u32),
            x0 + inner_w,
            y + 5.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
    }

    fn draw_battery_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
        now: Instant,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Battery", state, pal, scale, alpha);
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 22.0;

        let t = ease_horizon(
            (now.duration_since(state.view_changed_at).as_secs_f32() / 0.75).clamp(0.0, 1.0),
        );
        let bat = state.sys.telemetry.battery_pct;
        let health = state.sys.telemetry.battery_health;

        // Dual 70x162 battery cells
        let c1x = ox + PANEL_W * 0.28 - 35.0;
        let c2x = ox + PANEL_W * 0.72 - 35.0;
        draw_battery_cell(
            pixmap,
            c1x * scale,
            y * scale,
            70.0 * scale,
            152.0 * scale,
            (bat as f32 / 100.0) * t,
            with_alpha(pal.ink, 0.85 * alpha),
            with_alpha(pal.healthy_fill_top, alpha),
            with_alpha(pal.healthy_fill_bot, alpha),
            12.0 * scale,
        );
        self.draw_text_center(
            pixmap,
            &format!("{}%", bat),
            c1x + 35.0,
            y + 166.0,
            24.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_center(
            pixmap,
            if state.sys.telemetry.battery_charging {
                "Charge · Charging"
            } else {
                "Charge"
            },
            c1x + 35.0,
            y + 196.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );

        draw_battery_cell(
            pixmap,
            c2x * scale,
            y * scale,
            70.0 * scale,
            152.0 * scale,
            (health as f32 / 100.0) * t,
            with_alpha(pal.ink, 0.85 * alpha),
            with_alpha(pal.active, 0.78 * alpha),
            with_alpha(pal.active, 0.92 * alpha),
            12.0 * scale,
        );
        self.draw_text_center(
            pixmap,
            &format!("{}%", health),
            c2x + 35.0,
            y + 166.0,
            24.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_center(
            pixmap,
            "Health",
            c2x + 35.0,
            y + 196.0,
            12.0,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );

        y += 232.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 16.0;
        self.draw_text(
            pixmap,
            "Power mode",
            x0,
            y,
            12.5,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 26.0;

        let modes = [
            ("Efficiency", PowerMode::Efficiency),
            ("Balanced", PowerMode::Balanced),
            ("Performance", PowerMode::Performance),
        ];
        let seg_w = (inner_w - 8.0) / 3.0;
        for (i, (label, mode)) in modes.iter().enumerate() {
            let sx = x0 + i as f32 * (seg_w + 4.0);
            let rect = RectF {
                x: sx,
                y,
                w: seg_w,
                h: 34.0,
            };
            let active = state.power_mode == *mode;
            let bg = if active { pal.switch_on } else { pal.card_bg };
            let tc = if active { pal.switch_knob } else { pal.ink };
            self.fill_round_rect(
                pixmap,
                sx,
                y,
                seg_w,
                34.0,
                9.0,
                with_alpha(bg, alpha),
                scale,
            );
            self.draw_text_center(
                pixmap,
                label,
                sx + seg_w * 0.5,
                y + 9.0,
                12.5,
                active,
                with_alpha(tc, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect,
                id: HoverId::SubItem(i),
            });
        }
    }

    fn draw_hardware_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Hardware", state, pal, scale, alpha);
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 16.0;

        self.draw_text(
            pixmap,
            "Last minute",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 22.0;

        // Multi-series line chart
        let ch = 150.0;
        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            ch,
            12.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        let tf = Transform::from_scale(scale, scale);

        // Horizontal gridlines
        for g in 1..4 {
            let gy = y + ch * (g as f32 / 4.0);
            let mut pb = PathBuilder::new();
            pb.move_to(x0 + 8.0, gy);
            pb.line_to(x0 + inner_w - 8.0, gy);
            if let Some(path) = pb.finish() {
                let mut p = Paint::default();
                p.set_color(with_alpha(pal.hair, alpha));
                pixmap.stroke_path(
                    &path,
                    &p,
                    &Stroke {
                        width: 1.0,
                        ..Stroke::default()
                    },
                    tf,
                    None,
                );
            }
        }

        self.draw_series(
            pixmap,
            x0 + 8.0,
            y + 8.0,
            inner_w - 16.0,
            ch - 16.0,
            &state.mem_hist,
            pal.mem,
            alpha,
            tf,
        );
        self.draw_series(
            pixmap,
            x0 + 8.0,
            y + 8.0,
            inner_w - 16.0,
            ch - 16.0,
            &state.cpu_hist,
            pal.cpu,
            alpha,
            tf,
        );
        self.draw_series(
            pixmap,
            x0 + 8.0,
            y + 8.0,
            inner_w - 16.0,
            ch - 16.0,
            &state.gpu_hist,
            pal.gpu,
            alpha,
            tf,
        );

        y += ch + 22.0;
        let t = &state.sys.telemetry;
        let rows = [
            (
                pal.cpu,
                &t.cpu_name,
                format!("{}% · {} cores", t.cpu_pct, t.cpu_cores),
            ),
            (
                pal.mem,
                &String::from("Memory"),
                format!(
                    "{:.1} / {:.1} GB ({}%)",
                    t.mem_used_gb, t.mem_total_gb, t.mem_pct
                ),
            ),
            (pal.gpu, &t.gpu_name, format!("{}% usage", t.gpu_pct)),
        ];
        for (dot_c, title, val) in rows {
            self.fill_round_rect(
                pixmap,
                x0,
                y + 6.0,
                10.0,
                10.0,
                5.0,
                with_alpha(dot_c, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                title,
                x0 + 20.0,
                y + 3.0,
                13.5,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                &val,
                x0 + 20.0,
                y + 22.0,
                12.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            y += 48.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_series(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        data: &std::collections::VecDeque<f32>,
        color: Color,
        alpha: f32,
        tf: Transform,
    ) {
        if data.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        for (i, v) in data.iter().enumerate() {
            let px = x + (i as f32 / (data.len() - 1) as f32) * w;
            let py = y + h - (v.clamp(0.0, 100.0) / 100.0) * h;
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(with_alpha(color, alpha));
            p.anti_alias = true;
            let st = Stroke {
                width: 2.0,
                line_join: LineJoin::Round,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &p, &st, tf, None);
        }
    }

    fn draw_devices_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(pixmap, ox, body_y, "Devices", state, pal, scale, alpha);
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 18.0;

        let dev_hdr = match state.bt_devices.len() {
            0 => "Connected · 0 devices".to_string(),
            1 => "Connected · 1 device".to_string(),
            n => format!("Connected · {} devices", n),
        };
        self.draw_text(
            pixmap,
            &dev_hdr,
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 24.0;

        if state.bt_devices.is_empty() {
            self.fill_round_rect(
                pixmap,
                x0,
                y,
                inner_w,
                56.0,
                12.0,
                with_alpha(pal.card_bg, alpha),
                scale,
            );
            self.draw_text_center(
                pixmap,
                if state.sync_ready {
                    "No devices connected"
                } else {
                    "Checking connected devices..."
                },
                ox + PANEL_W * 0.5,
                y + 21.0,
                13.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            y += 72.0;
        } else {
            for dev in state.bt_devices.iter().take(3) {
                self.fill_round_rect(
                    pixmap,
                    x0,
                    y,
                    inner_w,
                    54.0,
                    12.0,
                    with_alpha(pal.card_bg, alpha),
                    scale,
                );
                draw_icon(
                    pixmap,
                    Icon::Bluetooth,
                    (x0 + 12.0) * scale,
                    (y + 16.0) * scale,
                    22.0 * scale,
                    with_alpha(pal.active, alpha),
                );
                self.draw_text(
                    pixmap,
                    dev,
                    x0 + 44.0,
                    y + 10.0,
                    13.5,
                    true,
                    with_alpha(pal.ink, alpha),
                    scale,
                );
                self.draw_text(
                    pixmap,
                    "Connected",
                    x0 + 44.0,
                    y + 29.0,
                    11.5,
                    false,
                    with_alpha(pal.healthy, alpha),
                    scale,
                );
                y += 62.0;
            }
            y += 10.0;
        }

        self.draw_text(
            pixmap,
            "Drives",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 24.0;
        if state.drives.is_empty() {
            self.fill_round_rect(
                pixmap,
                x0,
                y,
                inner_w,
                56.0,
                12.0,
                with_alpha(pal.card_bg, alpha),
                scale,
            );
            self.draw_text_center(
                pixmap,
                if state.sync_ready {
                    "No drives reported"
                } else {
                    "Reading drives..."
                },
                ox + PANEL_W * 0.5,
                y + 21.0,
                13.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
        } else {
            for (name, desc) in state.drives.iter().take(3) {
                self.fill_round_rect(
                    pixmap,
                    x0,
                    y,
                    inner_w,
                    54.0,
                    12.0,
                    with_alpha(pal.card_bg, alpha),
                    scale,
                );
                draw_icon(
                    pixmap,
                    Icon::Drives,
                    (x0 + 12.0) * scale,
                    (y + 16.0) * scale,
                    22.0 * scale,
                    with_alpha(pal.ink, alpha),
                );
                self.draw_text(
                    pixmap,
                    name,
                    x0 + 44.0,
                    y + 10.0,
                    13.5,
                    true,
                    with_alpha(pal.ink, alpha),
                    scale,
                );
                self.draw_text(
                    pixmap,
                    desc,
                    x0 + 44.0,
                    y + 29.0,
                    11.5,
                    false,
                    with_alpha(pal.healthy, alpha),
                    scale,
                );
                y += 62.0;
            }
        }
    }

    fn draw_today_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = body_y + 14.0;

        let lt = state.local_time;
        let weekdays = [
            "MONDAY",
            "TUESDAY",
            "WEDNESDAY",
            "THURSDAY",
            "FRIDAY",
            "SATURDAY",
            "SUNDAY",
        ];
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let wname = weekdays
            .get(lt.weekday as usize)
            .copied()
            .unwrap_or("TODAY");
        let mname = months
            .get(lt.month.saturating_sub(1) as usize)
            .copied()
            .unwrap_or("December");

        self.draw_text(
            pixmap,
            wname,
            x0,
            y,
            11.5,
            true,
            with_alpha(pal.active, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            &format!("{} {}, {}", mname, lt.day, lt.year),
            x0,
            y + 18.0,
            22.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text_right(
            pixmap,
            &format!("{:02}:{:02}", lt.hour, lt.minute),
            x0 + inner_w,
            y + 16.0,
            26.0,
            false,
            with_alpha(pal.ink, alpha),
            scale,
        );
        y += 60.0;

        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 18.0;

        // Live calendar grid for current month
        let days = ["M", "T", "W", "T", "F", "S", "S"];
        let cw = inner_w / 7.0;
        for (i, d) in days.iter().enumerate() {
            self.draw_text_center(
                pixmap,
                d,
                x0 + i as f32 * cw + cw * 0.5,
                y,
                11.0,
                true,
                with_alpha(pal.dim, alpha),
                scale,
            );
        }
        y += 24.0;
        let days_in_month = match lt.month {
            2 => {
                if (lt.year % 4 == 0 && lt.year % 100 != 0) || lt.year % 400 == 0 {
                    29
                } else {
                    28
                }
            }
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        // Compute weekday of day 1 from today's weekday
        let first_wd = ((lt.weekday as i32) - ((lt.day as i32 - 1) % 7) + 7) % 7;
        for day in 1..=days_in_month {
            let slot = (first_wd + day as i32 - 1) as usize;
            let col = slot % 7;
            let row = slot / 7;
            let dx = x0 + col as f32 * cw + cw * 0.5;
            let dy = y + row as f32 * 32.0;
            let is_today = day == lt.day;
            if is_today {
                self.fill_round_rect(
                    pixmap,
                    dx - 13.0,
                    dy - 5.0,
                    26.0,
                    26.0,
                    13.0,
                    with_alpha(pal.switch_on, alpha),
                    scale,
                );
            }
            let tc = if is_today { pal.switch_knob } else { pal.ink };
            self.draw_text_center(
                pixmap,
                &day.to_string(),
                dx,
                dy + 2.0,
                12.5,
                is_today,
                with_alpha(tc, alpha),
                scale,
            );
        }
        y += 186.0;

        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 16.0;
        self.draw_text(
            pixmap,
            "System Status",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 26.0;
        let t = &state.sys.telemetry;
        self.fill_round_rect(
            pixmap,
            x0,
            y,
            inner_w,
            56.0,
            12.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            &format!(
                "Battery {}% · {}",
                t.battery_pct,
                if t.battery_charging {
                    "Charging"
                } else {
                    "On battery"
                }
            ),
            x0 + 14.0,
            y + 10.0,
            13.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.draw_text(
            pixmap,
            &format!(
                "CPU {}% · RAM {:.1}/{:.1} GB",
                t.cpu_pct, t.mem_used_gb, t.mem_total_gb
            ),
            x0 + 14.0,
            y + 30.0,
            11.5,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
    }

    fn draw_glasslive_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = body_y + 12.0;

        self.draw_text(
            pixmap,
            "Control Center Skin",
            x0,
            y,
            12.5,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 24.0;

        // 4 Skin segmented buttons
        let gap = 8.0;
        let sw = (inner_w - gap * 3.0) / 4.0;
        for (i, skin) in Skin::ALL.iter().enumerate() {
            let sx = x0 + i as f32 * (sw + gap);
            let rect = RectF {
                x: sx,
                y,
                w: sw,
                h: 42.0,
            };
            let active = state.skin == *skin;
            let hovered = state.hovered == HoverId::SkinChoice(i);
            let bg = if active {
                pal.switch_on
            } else if hovered {
                pal.hover_bg
            } else {
                pal.card_bg
            };
            let fg = if active { pal.switch_knob } else { pal.ink };
            self.fill_round_rect(pixmap, sx, y, sw, 42.0, 12.0, with_alpha(bg, alpha), scale);
            self.draw_text_center(
                pixmap,
                skin.name(),
                sx + sw * 0.5,
                y + 14.0,
                13.0,
                active,
                with_alpha(fg, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect,
                id: HoverId::SkinChoice(i),
            });
        }

        y += 58.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 16.0;

        self.draw_text(
            pixmap,
            "Glass Theme",
            x0,
            y,
            12.5,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 24.0;

        // 8 Theme swatches (2 columns x 4 rows) — compact height so Quick Toggles never overlap.
        let t_gap = 7.0;
        let tw = (inner_w - t_gap) * 0.5;
        let th = 42.0;
        for (i, theme) in GlassTheme::ALL.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let tx = x0 + col as f32 * (tw + t_gap);
            let ty = y + row as f32 * (th + t_gap);
            let rect = RectF {
                x: tx,
                y: ty,
                w: tw,
                h: th,
            };
            let active = state.theme == *theme;
            let (top, mid, bot, bloom, _) = theme.backdrop_colors();

            // Swatch gradient card
            let mut pb = PathBuilder::new();
            rounded_rect_path(&mut pb, tx, ty, tw, th, 12.0);
            if let Some(path) = pb.finish() {
                if let Some(shader) = LinearGradient::new(
                    Point::from_xy(tx, ty),
                    Point::from_xy(tx + tw, ty + th),
                    vec![
                        GradientStop::new(0.0, top),
                        GradientStop::new(0.55, mid),
                        GradientStop::new(1.0, bot),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let p = Paint {
                        shader,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    pixmap.fill_path(
                        &path,
                        &p,
                        FillRule::Winding,
                        Transform::from_scale(scale, scale),
                        None,
                    );
                }
                // Accent bloom dot
                self.fill_round_rect(
                    pixmap,
                    tx + tw - 34.0,
                    ty + 11.0,
                    20.0,
                    20.0,
                    10.0,
                    with_alpha(bloom, 0.9),
                    scale,
                );
                let border_c = if active {
                    pal.active
                } else {
                    pal.glass_inner_border
                };
                let bw = if active { 2.2 } else { 1.0 };
                self.stroke_round_rect(
                    pixmap,
                    tx,
                    ty,
                    tw,
                    th,
                    12.0,
                    bw,
                    with_alpha(border_c, alpha),
                    scale,
                );
            }

            let label_c = if theme.is_dark() {
                rgba(255, 255, 255, 0.96)
            } else {
                rgba(6, 17, 29, 0.94)
            };
            let mode_lbl = match theme {
                GlassTheme::OriginDew => "Realistic glass",
                GlassTheme::OriginMist => "Natural glass",
                _ if theme.is_dark() => "Dark glass",
                _ => "Light glass",
            };
            let sub_c = with_alpha(label_c, 0.72);
            self.draw_text(
                pixmap,
                theme.name(),
                tx + 12.0,
                ty + 7.5,
                12.5,
                true,
                with_alpha(label_c, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                mode_lbl,
                tx + 12.0,
                ty + 23.0,
                10.0,
                false,
                with_alpha(sub_c, alpha),
                scale,
            );
            if active {
                draw_icon(
                    pixmap,
                    Icon::Check,
                    (tx + tw - 24.0) * scale,
                    (ty + (th - 14.0) * 0.5) * scale,
                    14.0 * scale,
                    with_alpha(label_c, alpha),
                );
            }
            self.hits.push(HitTarget {
                rect,
                id: HoverId::ThemeChoice(i),
            });
        }

        let theme_rows = GlassTheme::ALL.len().div_ceil(2) as f32;
        y += theme_rows * (th + t_gap) + 6.0;
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 12.0;

        self.draw_text(
            pixmap,
            "Quick Toggles (Click to Add / Remove)",
            x0,
            y,
            12.0,
            true,
            with_alpha(pal.dim, alpha),
            scale,
        );
        y += 22.0;

        let all_quick: [(Icon, &str, usize); 8] = [
            (Icon::DoNotDisturb, "DND", 0),
            (Icon::DarkMode, "Dark", 1),
            (Icon::KeepAwake, "Awake", 2),
            (Icon::Airplane, "Flight", 3),
            (Icon::Hotspot, "Hotspot", 4),
            (Icon::NightLight, "Night", 5),
            (Icon::Captions, "Capt.", 6),
            (Icon::Accessibility, "Access", 7),
        ];
        let q_gap = 8.0;
        let qw = (inner_w - q_gap * 3.0) / 4.0;
        let qh = 34.0;
        for (i, (icon, label, id)) in all_quick.iter().enumerate() {
            let col = i % 4;
            let row = i / 4;
            let qx = x0 + col as f32 * (qw + q_gap);
            let qy = y + row as f32 * (qh + q_gap);
            let rect = RectF {
                x: qx,
                y: qy,
                w: qw,
                h: qh,
            };
            let enabled = state.quick_slots.contains(id);
            let hovered = state.hovered == HoverId::SubItem(100 + *id);
            let bg = if enabled {
                pal.active
            } else if hovered {
                pal.hover_bg
            } else {
                pal.card_bg
            };
            let fg = if enabled { pal.switch_knob } else { pal.ink };
            self.fill_round_rect(pixmap, qx, qy, qw, qh, 10.0, with_alpha(bg, alpha), scale);
            draw_icon(
                pixmap,
                *icon,
                (qx + 8.0) * scale,
                (qy + 9.0) * scale,
                16.0 * scale,
                with_alpha(fg, alpha),
            );
            self.draw_text(
                pixmap,
                label,
                qx + 28.0,
                qy + 10.0,
                11.5,
                enabled,
                with_alpha(fg, alpha),
                scale,
            );
            self.hits.push(HitTarget {
                rect,
                id: HoverId::SubItem(100 + *id),
            });
        }

        y += 2.0 * (qh + q_gap) + 6.0;
        self.draw_text_center(
            pixmap,
            "Shortcuts: T cycle skin · 1-4 skin · D dark/light · Esc close",
            ox + PANEL_W * 0.5,
            y,
            10.5,
            false,
            with_alpha(pal.dim, alpha),
            scale,
        );
    }

    fn draw_notifications_view(
        &mut self,
        pixmap: &mut Pixmap,
        ox: f32,
        body_y: f32,
        state: &AppState,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        let x0 = ox + BODY_PAD_X;
        let inner_w = PANEL_W - BODY_PAD_X * 2.0;
        let mut y = self.draw_sub_header(
            pixmap,
            ox,
            body_y,
            "Notifications",
            state,
            pal,
            scale,
            alpha,
        );
        self.draw_divider(pixmap, x0, y, inner_w, pal, scale, alpha);
        y += 16.0;

        if state.notifications.is_empty() {
            self.draw_text_center(
                pixmap,
                "No new notifications",
                ox + PANEL_W * 0.5,
                y + 60.0,
                13.5,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            return;
        }

        for (app, body) in &state.notifications {
            self.fill_round_rect(
                pixmap,
                x0,
                y,
                inner_w,
                56.0,
                12.0,
                with_alpha(pal.card_bg, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                app,
                x0 + 14.0,
                y + 10.0,
                13.0,
                true,
                with_alpha(pal.ink, alpha),
                scale,
            );
            self.draw_text(
                pixmap,
                body,
                x0 + 14.0,
                y + 30.0,
                12.0,
                false,
                with_alpha(pal.dim, alpha),
                scale,
            );
            y += 66.0;
        }

        let clear_rect = RectF {
            x: x0 + inner_w - 86.0,
            y: y + 4.0,
            w: 86.0,
            h: 30.0,
        };
        self.fill_round_rect(
            pixmap,
            clear_rect.x,
            clear_rect.y,
            clear_rect.w,
            clear_rect.h,
            8.0,
            with_alpha(pal.card_bg, alpha),
            scale,
        );
        self.draw_text_center(
            pixmap,
            "Clear All",
            clear_rect.x + 43.0,
            clear_rect.y + 8.0,
            12.0,
            true,
            with_alpha(pal.ink, alpha),
            scale,
        );
        self.hits.push(HitTarget {
            rect: clear_rect,
            id: HoverId::SubItem(99),
        });
    }

    // --- DRAWING PRIMITIVES ---

    fn draw_divider(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        pal: &Palette,
        scale: f32,
        alpha: f32,
    ) {
        self.fill_round_rect(
            pixmap,
            x,
            y,
            w,
            1.0,
            0.0,
            with_alpha(pal.hair, alpha),
            scale,
        );
    }

    fn fill_round_rect(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        color: Color,
        scale: f32,
    ) {
        let mut pb = PathBuilder::new();
        rounded_rect_path(&mut pb, x, y, w, h, r);
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(color);
            p.anti_alias = true;
            pixmap.fill_path(
                &path,
                &p,
                FillRule::Winding,
                Transform::from_scale(scale, scale),
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke_round_rect(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        stroke_w: f32,
        color: Color,
        scale: f32,
    ) {
        let mut pb = PathBuilder::new();
        rounded_rect_path(&mut pb, x, y, w, h, r);
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.set_color(color);
            p.anti_alias = true;
            pixmap.stroke_path(
                &path,
                &p,
                &Stroke {
                    width: stroke_w,
                    ..Stroke::default()
                },
                Transform::from_scale(scale, scale),
                None,
            );
        }
    }

    fn measure_text(&mut self, text: &str, px_size: f32, bold: bool, scale: f32) -> f32 {
        let size_key = (px_size * 1.14 * scale).round().max(1.0) as u16;
        let mut total = 0.0_f32;
        for ch in text.chars() {
            let entry = self.get_glyph(ch, size_key, bold);
            total += entry.0.advance_width;
        }
        total / scale
    }

    fn get_glyph(&mut self, ch: char, size_px: u16, bold: bool) -> &(Metrics, Vec<u8>) {
        let key = (ch, size_px, bold);
        let font = if bold {
            &self.font_bold
        } else {
            &self.font_regular
        };
        self.glyph_cache
            .entry(key)
            .or_insert_with(|| font.rasterize(ch, size_px as f32))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        px_size: f32,
        bold: bool,
        color: Color,
        scale: f32,
    ) -> f32 {
        let scaled_px = px_size * 1.14;
        let size_key = (scaled_px * scale).round().max(1.0) as u16;
        let baseline = (y * scale) + (scaled_px * scale * 0.78);
        let mut pen_x = x * scale;
        let cr = color.red();
        let cg = color.green();
        let cb = color.blue();
        let ca = color.alpha();

        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;

        for ch in text.chars() {
            let (metrics, bitmap) = {
                let g = self.get_glyph(ch, size_key, bold);
                (g.0, g.1.clone())
            };
            let gx = (pen_x + metrics.xmin as f32).round() as i32;
            let gy = (baseline - metrics.height as f32 - metrics.ymin as f32).round() as i32;
            let data = pixmap.data_mut();

            for row in 0..metrics.height {
                let dy = gy + row as i32;
                if dy < 0 || dy >= ph {
                    continue;
                }
                for col in 0..metrics.width {
                    let dx = gx + col as i32;
                    if dx < 0 || dx >= pw {
                        continue;
                    }
                    let cov = bitmap[row * metrics.width + col] as f32 / 255.0;
                    if cov <= 0.004 {
                        continue;
                    }
                    let sa = ca * cov;
                    let idx = ((dy * pw + dx) * 4) as usize;
                    // Premultiplied alpha source-over blend into tiny-skia Pixmap
                    let dr = data[idx] as f32 / 255.0;
                    let dg = data[idx + 1] as f32 / 255.0;
                    let db = data[idx + 2] as f32 / 255.0;
                    let da = data[idx + 3] as f32 / 255.0;
                    let inv = 1.0 - sa;
                    data[idx] = ((cr * sa + dr * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    data[idx + 1] = ((cg * sa + dg * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    data[idx + 2] = ((cb * sa + db * inv).clamp(0.0, 1.0) * 255.0) as u8;
                    data[idx + 3] = ((sa + da * inv).clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
            pen_x += metrics.advance_width;
        }
        (pen_x / scale) - x
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_right(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        right_x: f32,
        y: f32,
        px_size: f32,
        bold: bool,
        color: Color,
        scale: f32,
    ) {
        let w = self.measure_text(text, px_size, bold, scale);
        self.draw_text(pixmap, text, right_x - w, y, px_size, bold, color, scale);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_center(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        center_x: f32,
        y: f32,
        px_size: f32,
        bold: bool,
        color: Color,
        scale: f32,
    ) {
        let w = self.measure_text(text, px_size, bold, scale);
        self.draw_text(
            pixmap,
            text,
            center_x - w * 0.5,
            y,
            px_size,
            bold,
            color,
            scale,
        );
    }

    pub fn hit_test(&self, px: f32, py: f32) -> HoverId {
        for h in self.hits.iter().rev() {
            if h.rect.contains(px, py) {
                return h.id;
            }
        }
        HoverId::None
    }
}

fn load_first_font(candidates: &[&str]) -> Option<Vec<u8>> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(bytes);
        }
    }
    None
}
