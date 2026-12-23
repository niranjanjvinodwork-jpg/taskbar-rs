use crate::animation::DockAnimationState;
use crate::settings::{PillStyle, TaskbarEdge};

/// Computed layout rectangle for a dock-like pill backdrop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub corner_radius: f64,
    pub border_thickness: f64,
    pub expansion: f64,
}

impl PillBounds {
    /// Compute a pill rectangle enclosing a base region `[base_x, base_y, base_w, base_h]`.
    /// When `style.dynamic_expand` is enabled, the pill expands symmetrically along the
    /// taskbar main axis to wrap magnified icons without clipping.
    pub fn compute(
        edge: TaskbarEdge,
        base_x: f64,
        base_y: f64,
        base_w: f64,
        base_h: f64,
        expansion: f64,
        style: &PillStyle,
    ) -> Option<Self> {
        if !style.enabled {
            return None;
        }

        let extra = if style.dynamic_expand {
            expansion.max(0.0)
        } else {
            0.0
        };

        let (x, y, width, height) = if edge.is_vertical() {
            let h = base_h + style.padding_y * 2.0 + extra;
            let w = base_w + style.padding_x * 2.0;
            let y = base_y - style.padding_y - extra / 2.0;
            let x = match edge {
                TaskbarEdge::Left => base_x + style.margin_edge - style.padding_x,
                TaskbarEdge::Right => base_x - style.margin_edge - style.padding_x,
                _ => unreachable!(),
            };
            (x, y, w, h)
        } else {
            let w = base_w + style.padding_x * 2.0 + extra;
            let h = base_h + style.padding_y * 2.0;
            let x = base_x - style.padding_x - extra / 2.0;
            let y = match edge {
                TaskbarEdge::Top => base_y + style.margin_edge - style.padding_y,
                TaskbarEdge::Bottom => base_y - style.margin_edge - style.padding_y,
                _ => unreachable!(),
            };
            (x, y, w, h)
        };

        Some(Self {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
            corner_radius: style.corner_radius,
            border_thickness: style.border_thickness,
            expansion: extra,
        })
    }

    /// Compute pill bounds directly from an active `DockAnimationState`.
    pub fn from_state(
        state: &DockAnimationState,
        base_x: f64,
        base_y: f64,
        base_w: f64,
        base_h: f64,
        style: &PillStyle,
    ) -> Option<Self> {
        Self::compute(
            state.edge,
            base_x,
            base_y,
            base_w,
            base_h,
            state.last_total_expansion,
            style,
        )
    }
}

/// Complete frame snapshot covering both dock pills requested by the user:
/// 1. Apps dock pill (Start / Search / all pinned & running apps)
/// 2. Bottom-right Control Center & Notification Center pill
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaskbarPillFrame {
    pub apps_pill: Option<PillBounds>,
    pub tray_pill: Option<PillBounds>,
    pub control_center_pill: Option<PillBounds>,
    pub notification_center_pill: Option<PillBounds>,
}
