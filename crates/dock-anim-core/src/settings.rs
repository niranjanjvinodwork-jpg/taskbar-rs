use serde::{Deserialize, Serialize};

/// Magnification falloff curve from Taskbar Dock Animation Plus (`AnimationType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum AnimationCurve {
    /// `0 = Cosine (Smooth)`: `(cos(t * PI) + 1) / 2`
    #[default]
    Cosine = 0,
    /// `1 = Linear`: `1 - t`
    Linear = 1,
    /// `2 = Exponential (Snappy)`: `(1 - t)^3`
    Exponential = 2,
}

/// Which buttons receive dock hover animation (`ExcludeSystemButtonsMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum ExcludeSystemButtonsMode {
    /// Animate every taskbar item: all apps, Start, Search, Task View, Widgets, and tray.
    #[default]
    AnimateAll = 0,
    /// Exclude only the Start button.
    ExcludeStart = 1,
    /// Animate application buttons only.
    AppsOnly = 2,
}

/// Taskbar placement on a monitor (`TaskbarEdge`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TaskbarEdge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl TaskbarEdge {
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// Styling parameters for a dock-like translucent pill container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PillStyle {
    /// Whether this pill container is enabled.
    pub enabled: bool,
    /// Corner radius in logical pixels (e.g., `18.0` for full dock pill feel).
    pub corner_radius: f64,
    /// Inner horizontal padding around the group in logical pixels.
    pub padding_x: f64,
    /// Inner vertical padding around the group in logical pixels.
    pub padding_y: f64,
    /// Extra distance lifted away from the screen edge in logical pixels.
    pub margin_edge: f64,
    /// Background ARGB hex string (e.g., `#A81E1E22` for dark frosted glass).
    pub background_argb: String,
    /// Subtle 1px border ARGB hex string (e.g., `#38FFFFFF`).
    pub border_argb: String,
    /// Border thickness in logical pixels.
    pub border_thickness: f64,
    /// Expand pill width/height smoothly as icons magnify on hover.
    pub dynamic_expand: bool,
    /// Enable soft drop shadow beneath the pill.
    pub shadow_enabled: bool,
    /// Blur/acrylic backdrop mode (`"acrylic"`, `"mica"`, or `"solid"`).
    pub backdrop: String,
}

impl Default for PillStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            corner_radius: 18.0,
            padding_x: 10.0,
            padding_y: 4.0,
            margin_edge: 4.0,
            background_argb: "#B218181C".to_string(),
            border_argb: "#38FFFFFF".to_string(),
            border_thickness: 1.0,
            dynamic_expand: true,
            shadow_enabled: true,
            backdrop: "acrylic".to_string(),
        }
    }
}

/// Configuration for the bottom-right Control Center & Notification Center pill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayPillSettings {
    /// Pill style wrapping the Control Center (Wi-Fi/Volume/Battery) and Notification Center (Bell/Clock).
    pub pill: PillStyle,
    /// Apply the same hover dock magnification to Control Center, Notification Center, and tray items.
    pub hover_effect_enabled: bool,
    /// Slightly gentler default max scale for tray pills so text/clock stays crisp.
    pub tray_max_scale_pct: f64,
    /// Keep native Windows/system icons untouched (never replace glyph/icon assets).
    pub preserve_native_icons: bool,
    /// Combine Control Center and Notification Center into a single unified right-bottom pill
    /// (`true`) or render two adjacent pills (`false`).
    pub unified_pill: bool,
}

impl Default for TrayPillSettings {
    fn default() -> Self {
        Self {
            pill: PillStyle {
                corner_radius: 16.0,
                padding_x: 10.0,
                padding_y: 4.0,
                margin_edge: 4.0,
                ..PillStyle::default()
            },
            hover_effect_enabled: true,
            tray_max_scale_pct: 120.0,
            preserve_native_icons: true,
            unified_pill: true,
        }
    }
}

/// Complete settings matching Windhawk Taskbar Dock Animation Plus v2.0.1
/// plus dock-pill and bottom-right control/notification center options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockSettings {
    /// Falloff curve (0 = Cosine, 1 = Linear, 2 = Exponential).
    pub animation_type: AnimationCurve,
    /// Maximum hover scale percentage (clamped 101..=220, default 130).
    pub max_scale_pct: u32,
    /// Radius around cursor in logical pixels where icons react (default 100).
    pub effect_radius: f64,
    /// How strongly neighbor icons push apart in percent (default 50).
    pub spacing_factor_pct: f64,
    /// Delay after pointer stops moving before idle breathing starts in ms (default 500).
    pub bounce_delay_ms: u64,
    /// Focus in/out fade duration in ms (default 150).
    pub focus_duration_ms: f64,
    /// Disable the perpendicular "breathing" translation (useful on vertical taskbars).
    pub disable_vertical_bounce: bool,
    /// Compatibility mode for taskbars showing rectangular window title labels.
    pub taskbar_labels_mode: bool,
    /// Exclude system buttons mode (default `AnimateAll` so everything has hover effect).
    pub exclude_system_buttons_mode: ExcludeSystemButtonsMode,
    /// Exponential lerp smoothing speed (clamped 0..=60, 0 = instant direct application).
    pub lerp_speed: f64,
    /// Completely disable idle breathing bounce animation.
    pub disable_bounce: bool,
    /// Always keep the exact native OS icons (transform existing visual elements in place).
    pub preserve_native_icons: bool,
    /// Dock-like floating pill container around the taskbar apps area.
    pub apps_pill: PillStyle,
    /// Dock-like floating pill container around bottom-right Control Center & Notification Center.
    pub tray_pill: TrayPillSettings,
}

impl Default for DockSettings {
    fn default() -> Self {
        Self {
            animation_type: AnimationCurve::Cosine,
            max_scale_pct: 155,
            effect_radius: 130.0,
            spacing_factor_pct: 65.0,
            bounce_delay_ms: 500,
            focus_duration_ms: 140.0,
            disable_vertical_bounce: false,
            taskbar_labels_mode: false,
            exclude_system_buttons_mode: ExcludeSystemButtonsMode::AnimateAll,
            lerp_speed: 60.0,
            disable_bounce: false,
            preserve_native_icons: true,
            apps_pill: PillStyle::default(),
            tray_pill: TrayPillSettings::default(),
        }
    }
}

impl DockSettings {
    /// Sanitize settings with the exact clamping rules from `LoadSettings()` in the C++ mod.
    pub fn sanitized(mut self) -> Self {
        self.max_scale_pct = self.max_scale_pct.clamp(101, 220);
        if self.effect_radius <= 0.0 {
            self.effect_radius = 100.0;
        }
        if self.spacing_factor_pct < 0.0 {
            self.spacing_factor_pct = 50.0;
        }
        if self.focus_duration_ms <= 0.0 {
            self.focus_duration_ms = 150.0;
        }
        self.lerp_speed = self.lerp_speed.clamp(0.0, 60.0);
        self.tray_pill.tray_max_scale_pct = self.tray_pill.tray_max_scale_pct.clamp(101.0, 220.0);
        self
    }

    pub fn max_scale(&self) -> f64 {
        (self.max_scale_pct.clamp(101, 220) as f64) / 100.0
    }

    pub fn tray_max_scale(&self) -> f64 {
        self.tray_pill.tray_max_scale_pct.clamp(101.0, 220.0) / 100.0
    }

    pub fn spacing_factor(&self) -> f64 {
        self.spacing_factor_pct.max(0.0) / 100.0
    }
}
