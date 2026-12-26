use crate::classify::ButtonKind;
use crate::settings::{AnimationCurve, DockSettings, TaskbarEdge};
use std::f64::consts::PI;

/// Exact constants from `taskbar-dock-animation-plus.wh.cpp`.
pub const MOUSE_STOP_THRESHOLD: f64 = 0.5;
pub const BOUNCE_PERIOD_MS: f64 = 1200.0;
pub const BOUNCE_SCALE_AMOUNT: f64 = 0.05;
pub const BOUNCE_TRANSLATE_Y: f64 = -4.0;
pub const DIRTY_CHECK_INTERVAL_MS: f64 = 120.0;

/// FNV-1a signature of an icon host used for dirty-checking layout changes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HostSignature {
    pub count: usize,
    pub main_axis_extent: f64,
    pub order_hash: u64,
}

impl HostSignature {
    pub fn compute(items: &[(u64, f64)], main_axis_extent: f64) -> Self {
        let mut h: u64 = 1_469_598_103_934_665_603;
        for &(id, size) in items {
            h ^= id;
            h = h.wrapping_mul(1_099_511_628_211);
            let quantized = (size * 10.0) as u64;
            h ^= quantized;
            h = h.wrapping_mul(1_099_511_628_211);
        }
        Self {
            count: items.len(),
            main_axis_extent,
            order_hash: h,
        }
    }

    pub fn differs_from(self, other: Self) -> bool {
        self.count != other.count
            || (self.main_axis_extent - other.main_axis_extent).abs() > 0.5
            || self.order_hash != other.order_hash
    }
}

/// Output transform matching the 4-child XAML `TransformGroup`:
/// `[0] waveScale, [1] waveTranslate, [2] bounceScale, [3] bounceTranslate`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconTransform {
    pub wave_scale: f64,
    pub wave_translate_x: f64,
    pub wave_translate_y: f64,
    pub bounce_scale: f64,
    pub bounce_translate_x: f64,
    pub bounce_translate_y: f64,
    pub origin_x: f32,
    pub origin_y: f32,
}

impl Default for IconTransform {
    fn default() -> Self {
        Self {
            wave_scale: 1.0,
            wave_translate_x: 0.0,
            wave_translate_y: 0.0,
            bounce_scale: 1.0,
            bounce_translate_x: 0.0,
            bounce_translate_y: 0.0,
            origin_x: 0.5,
            origin_y: 1.0,
        }
    }
}

/// Compute the normalized `RenderTransformOrigin` for a taskbar item given the
/// current taskbar edge and label compatibility mode.
pub fn compute_transform_origin(
    edge: TaskbarEdge,
    element_size: f64,
    taskbar_labels_mode: bool,
    disable_vertical_bounce: bool,
) -> (f32, f32) {
    let x_origin = if edge.is_vertical() {
        if edge == TaskbarEdge::Left {
            0.0
        } else {
            1.0
        }
    } else {
        0.5
    };

    let y_origin = if edge.is_vertical() || disable_vertical_bounce {
        0.5
    } else if edge == TaskbarEdge::Top {
        0.0
    } else {
        1.0
    };

    if taskbar_labels_mode {
        let icon_center_px = 24.0_f32;
        let proportion = if element_size > 0.0 {
            (icon_center_px / element_size as f32).clamp(0.0, 1.0)
        } else {
            0.5
        };
        if edge.is_vertical() {
            (x_origin, proportion)
        } else {
            (proportion, y_origin)
        }
    } else {
        (x_origin, y_origin)
    }
}

/// Tracked state for a single taskbar or system tray item.
/// Icons are never replaced: only transform state is kept per native element ID.
#[derive(Debug, Clone)]
pub struct TaskbarItem {
    pub id: u64,
    pub kind: ButtonKind,
    /// Center coordinate along the main axis (or start coordinate in `taskbar_labels_mode`).
    pub original_anchor: f64,
    /// Width (horizontal) or height (vertical) in logical pixels.
    pub size: f64,
    /// Whether this item is hovered/animated on the current group.
    pub animatable: bool,
    /// Smoothed wave scale.
    pub wave_scale: f64,
    /// Smoothed wave translation along the main axis.
    pub wave_translate_main: f64,
    /// Latest computed transform applied to the native element.
    pub transform: IconTransform,
}

impl TaskbarItem {
    pub fn new(
        id: u64,
        kind: ButtonKind,
        original_anchor: f64,
        size: f64,
        animatable: bool,
    ) -> Self {
        Self {
            id,
            kind,
            original_anchor,
            size,
            animatable,
            wave_scale: 1.0,
            wave_translate_main: 0.0,
            transform: IconTransform::default(),
        }
    }

    pub fn reset(&mut self) {
        self.wave_scale = 1.0;
        self.wave_translate_main = 0.0;
        self.transform = IconTransform::default();
    }
}

/// Exact port of `CalculateScale` from `taskbar-dock-animation-plus.wh.cpp`.
pub fn calculate_scale(distance: f64, radius: f64, max_scale: f64, curve: AnimationCurve) -> f64 {
    if radius <= 0.0 || distance > radius {
        return 1.0;
    }

    let t = (distance / radius).clamp(0.0, 1.0);
    let factor = match curve {
        AnimationCurve::Linear => 1.0 - t,
        AnimationCurve::Exponential => (1.0 - t).powi(3),
        AnimationCurve::Cosine => ((t * PI).cos() + 1.0) / 2.0,
    }
    .max(0.0);

    (max_scale - 1.0) * factor + 1.0
}

/// Muelle inverted smoothstep curve: `1.0` under the cursor, `0.0` at `|d| >= 1.0`.
#[must_use]
pub fn elastic_falloff(d: f64) -> f64 {
    let d = d.abs().min(1.0);
    1.0 - 3.0 * d * d + 2.0 * d * d * d
}

/// Closed-form integral of [`elastic_falloff`] from `0` to `u`, odd and clamped at `±0.5`.
///
/// Using the integral guarantees adjacent icons slide apart smoothly without overlap or jitter.
#[must_use]
pub fn elastic_falloff_integral(u: f64) -> f64 {
    let d = u.abs().min(1.0);
    (d - d * d * d + d * d * d * d * 0.5).copysign(u)
}

/// Per-group (apps pill or tray pill) animation state machine.
#[derive(Debug, Clone)]
pub struct DockAnimationState {
    pub edge: TaskbarEdge,
    pub items: Vec<TaskbarItem>,
    pub last_sig: HostSignature,
    pub is_mouse_inside: bool,
    pub last_mouse_pos: Option<f64>,
    pub animation_intensity: f64,
    pub is_bouncing: bool,
    pub bounce_intensity: f64,
    /// Monotonic time in milliseconds since state creation.
    pub time_since_move_ms: f64,
    pub bounce_elapsed_ms: f64,
    /// Total horizontal/vertical extra space currently added by magnification.
    pub last_total_expansion: f64,
    /// Index of the closest item to the pointer when inside the radius.
    pub closest_index: Option<usize>,
}

impl Default for DockAnimationState {
    fn default() -> Self {
        Self::new(TaskbarEdge::Bottom)
    }
}

impl DockAnimationState {
    pub fn new(edge: TaskbarEdge) -> Self {
        Self {
            edge,
            items: Vec::new(),
            last_sig: HostSignature::default(),
            is_mouse_inside: false,
            last_mouse_pos: None,
            animation_intensity: 0.0,
            is_bouncing: false,
            bounce_intensity: 0.0,
            time_since_move_ms: 0.0,
            bounce_elapsed_ms: 0.0,
            last_total_expansion: 0.0,
            closest_index: None,
        }
    }

    pub fn on_pointer_moved(&mut self, main_axis_pos: f64) {
        self.is_mouse_inside = true;
        if let Some(prev) = self.last_mouse_pos {
            if (main_axis_pos - prev).abs() > MOUSE_STOP_THRESHOLD {
                self.time_since_move_ms = 0.0;
            }
        } else {
            self.time_since_move_ms = 0.0;
        }
        self.last_mouse_pos = Some(main_axis_pos);
    }

    pub fn on_pointer_exited(&mut self) {
        self.is_mouse_inside = false;
        self.is_bouncing = false;
    }

    pub fn is_idle(&self) -> bool {
        !self.is_mouse_inside && self.animation_intensity <= 0.0 && self.bounce_intensity <= 0.0
    }

    /// Advance animation by `dt_ms` milliseconds using exact Plus math.
    /// When `use_tray_scale` is true, caps magnification with `tray_pill.tray_max_scale_pct`.
    pub fn tick(&mut self, settings: &DockSettings, dt_ms: f64, use_tray_scale: bool) {
        let dt_ms = dt_ms.max(0.0);
        let dt_sec = dt_ms / 1000.0;
        let focus_duration = settings.focus_duration_ms.max(1.0);
        let intensity_change = dt_ms / focus_duration;

        if self.is_mouse_inside {
            self.animation_intensity = (self.animation_intensity + intensity_change).min(1.0);
            self.time_since_move_ms += dt_ms;
        } else {
            self.animation_intensity = (self.animation_intensity - intensity_change).max(0.0);
        }

        if !self.is_mouse_inside && self.animation_intensity <= 0.0 {
            for item in &mut self.items {
                item.reset();
            }
            self.last_mouse_pos = None;
            self.is_bouncing = false;
            self.bounce_intensity = 0.0;
            self.bounce_elapsed_ms = 0.0;
            self.last_total_expansion = 0.0;
            self.closest_index = None;
            return;
        }

        if settings.disable_bounce {
            self.is_bouncing = false;
        } else if self.is_mouse_inside && self.time_since_move_ms > settings.bounce_delay_ms as f64
        {
            if !self.is_bouncing {
                self.is_bouncing = true;
                self.bounce_elapsed_ms = 0.0;
            } else {
                self.bounce_elapsed_ms += dt_ms;
            }
        } else {
            self.is_bouncing = false;
        }

        let target_bounce = if self.is_bouncing { 1.0 } else { 0.0 };
        let bounce_fade_duration = focus_duration / 1000.0;
        let bounce_delta = dt_sec / bounce_fade_duration.max(0.001);
        if target_bounce > self.bounce_intensity {
            self.bounce_intensity = (self.bounce_intensity + bounce_delta).min(target_bounce);
        } else {
            self.bounce_intensity = (self.bounce_intensity - bounce_delta).max(target_bounce);
        }

        let mouse_pos = self.last_mouse_pos.unwrap_or(0.0);
        let max_scale = if use_tray_scale {
            settings.tray_max_scale()
        } else {
            settings.max_scale()
        };
        let spacing_factor = settings.spacing_factor();
        let radius = settings.effect_radius.max(1.0);
        let is_vertical = self.edge.is_vertical();

        let mut scales = vec![1.0; self.items.len()];
        let mut extra_widths = vec![0.0; self.items.len()];
        let mut total_expansion = 0.0;
        let mut closest_index: Option<usize> = None;
        let mut min_distance = radius + 1.0;

        for (i, item) in self.items.iter().enumerate() {
            if !item.animatable {
                continue;
            }

            let distance = if settings.taskbar_labels_mode {
                let start = item.original_anchor;
                let end = start + item.size;
                if mouse_pos < start {
                    start - mouse_pos
                } else if mouse_pos > end {
                    mouse_pos - end
                } else {
                    0.0
                }
            } else {
                (mouse_pos - item.original_anchor).abs()
            };

            let s = calculate_scale(distance, radius, max_scale, settings.animation_type);
            scales[i] = s;
            let extra = (s - 1.0) * item.size * spacing_factor;
            extra_widths[i] = extra;
            total_expansion += extra;

            if distance < min_distance {
                min_distance = distance;
                closest_index = Some(i);
            }
        }

        let mut bounce_scale_factor = 1.0;
        let mut bounce_translate_offset = 0.0;

        if self.bounce_intensity > 0.0 && closest_index.is_some() && min_distance < (radius / 2.0) {
            let t = (self.bounce_elapsed_ms % BOUNCE_PERIOD_MS) / BOUNCE_PERIOD_MS;
            let normalized_wave = (t * PI).sin();
            bounce_scale_factor =
                1.0 + (normalized_wave * BOUNCE_SCALE_AMOUNT * self.bounce_intensity);
            bounce_translate_offset = normalized_wave * BOUNCE_TRANSLATE_Y * self.bounce_intensity;

            if is_vertical {
                if self.edge == TaskbarEdge::Left {
                    bounce_translate_offset *= -1.0;
                }
            } else if self.edge == TaskbarEdge::Top {
                bounce_translate_offset *= -1.0;
            }
        }

        let alpha = if settings.lerp_speed > 0.0 {
            (1.0 - (-settings.lerp_speed * dt_sec).exp()).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let mut cumulative_shift = 0.0;
        let intensity = self.animation_intensity;

        for (i, item) in self.items.iter_mut().enumerate() {
            let (origin_x, origin_y) = compute_transform_origin(
                self.edge,
                item.size,
                settings.taskbar_labels_mode,
                settings.disable_vertical_bounce,
            );

            if !item.animatable {
                item.reset();
                item.transform.origin_x = origin_x;
                item.transform.origin_y = origin_y;
                continue;
            }

            let self_shift = extra_widths[i] / 2.0;
            let center_offset = total_expansion / 2.0;
            let final_shift = cumulative_shift + self_shift - center_offset;
            cumulative_shift += extra_widths[i];

            let target_scale = 1.0 + (scales[i] - 1.0) * intensity;
            let target_translate = final_shift * intensity;

            if settings.lerp_speed > 0.0 {
                item.wave_scale += (target_scale - item.wave_scale) * alpha;
                item.wave_translate_main += (target_translate - item.wave_translate_main) * alpha;
            } else {
                item.wave_scale = target_scale;
                item.wave_translate_main = target_translate;
            }

            let (wave_tx, wave_ty) = if is_vertical {
                (0.0, item.wave_translate_main)
            } else {
                (item.wave_translate_main, 0.0)
            };

            let (b_scale, b_tx, b_ty) = if closest_index == Some(i) && self.bounce_intensity > 0.0 {
                let (bx, by) = if !settings.disable_bounce && !settings.disable_vertical_bounce {
                    if is_vertical {
                        (bounce_translate_offset, 0.0)
                    } else {
                        (0.0, bounce_translate_offset)
                    }
                } else {
                    (0.0, 0.0)
                };
                (bounce_scale_factor, bx, by)
            } else {
                (1.0, 0.0, 0.0)
            };

            item.transform = IconTransform {
                wave_scale: item.wave_scale,
                wave_translate_x: wave_tx,
                wave_translate_y: wave_ty,
                bounce_scale: b_scale,
                bounce_translate_x: b_tx,
                bounce_translate_y: b_ty,
                origin_x,
                origin_y,
            };
        }

        self.last_total_expansion = total_expansion * intensity;
        self.closest_index = closest_index;
    }
}
