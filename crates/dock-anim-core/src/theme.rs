//! Muelle-faithful glass material, appearance, palette, and dock visibility definitions.
//!
//! Color tokens, meniscus coating stops, inner bevel stops, and rim brightness values match
//! `crafter-station/Muelle` (`apps/dock/src/scene/theme.rs` and `crates/muelle-config/src/look.rs`).

use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Straight RGBA byte color `(r, g, b, a)`.
pub type Rgba = (u8, u8, u8, u8);

/// What the glass surface is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    /// Standard light or dark macOS-style dock glass.
    Standard,
    /// Diffuse frosted glass.
    Frosted,
    /// Barely tinted glass with a bright lens-like rim (light content).
    Clear,
    /// Neutral curved optical lens glass with meniscus coating and inner bevel.
    LiquidGlass,
}

impl Material {
    pub const ALL: [Self; 4] = [
        Self::Standard,
        Self::Frosted,
        Self::Clear,
        Self::LiquidGlass,
    ];
}

/// All selectable dock & panel appearances.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// Realistic light OriginOS 7 dew-crystal liquid glass (default).
    #[default]
    #[serde(rename = "liquidGlass")]
    LiquidGlass,
    /// Natural dark OriginOS 7 misty-quartz liquid glass.
    #[serde(rename = "liquidMist")]
    LiquidMist,
    /// Diffuse frosted glass following Windows' light/dark palette.
    Frosted,
    /// Barely tinted glass with a bright rim. Always light-on-dark content.
    Clear,
    /// Standard dark macOS glass.
    Dark,
    /// Standard light macOS glass.
    Light,
    /// Follow Windows' system light/dark mode automatically.
    Auto,
}

impl Appearance {
    pub const ALL: [Self; 7] = [
        Self::LiquidGlass,
        Self::LiquidMist,
        Self::Frosted,
        Self::Clear,
        Self::Dark,
        Self::Light,
        Self::Auto,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::LiquidGlass => "Liquid Glass · Origin Dew",
            Self::LiquidMist => "Liquid Glass · Origin Mist",
            Self::Frosted => "Frosted",
            Self::Clear => "Clear",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Auto => "Follow Windows",
        }
    }

    #[must_use]
    pub const fn config_key(self) -> &'static str {
        match self {
            Self::LiquidGlass => "liquidglass",
            Self::LiquidMist => "liquidmist",
            Self::Frosted => "frosted",
            Self::Clear => "clear",
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Auto => "auto",
        }
    }
}

impl FromStr for Appearance {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "liquidmist" | "mist" | "originmist" => Self::LiquidMist,
            "frosted" => Self::Frosted,
            "clear" => Self::Clear,
            "dark" => Self::Dark,
            "light" => Self::Light,
            "auto" | "system" | "follow" => Self::Auto,
            _ => Self::LiquidGlass,
        })
    }
}

/// Dock visibility behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisibilityMode {
    /// Visible on desktop and non-overlapping windows; hides only when the active
    /// window reaches under the dock (Muelle Intelligent Hide — default).
    #[default]
    Intelligent,
    /// Always hidden until the cursor touches the bottom edge.
    AutoHide,
    /// Always visible on screen.
    AlwaysVisible,
}

impl VisibilityMode {
    pub const ALL: [Self; 3] = [Self::Intelligent, Self::AutoHide, Self::AlwaysVisible];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Intelligent => "Intelligent Auto-Hide",
            Self::AutoHide => "Always Auto-Hide",
            Self::AlwaysVisible => "Always Visible",
        }
    }

    #[must_use]
    pub const fn config_key(self) -> &'static str {
        match self {
            Self::Intelligent => "intelligent",
            Self::AutoHide => "autohide",
            Self::AlwaysVisible => "always",
        }
    }
}

impl FromStr for VisibilityMode {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "autohide" | "auto" => Self::AutoHide,
            "always" | "visible" => Self::AlwaysVisible,
            _ => Self::Intelligent,
        })
    }
}

/// OriginOS 7 curved-glass optical meniscus gradient stops (top to bottom).
pub const LENS_COATING_LIGHT: [(f32, Rgba); 6] = [
    (0.0, (255, 255, 255, 86)),
    (0.14, (238, 250, 255, 22)),
    (0.44, (255, 255, 255, 0)),
    (0.76, (18, 42, 62, 12)),
    (0.92, (230, 248, 255, 22)),
    (1.0, (255, 255, 255, 68)),
];

pub const LENS_COATING_DARK: [(f32, Rgba); 6] = [
    (0.0, (218, 242, 255, 64)),
    (0.16, (185, 224, 248, 14)),
    (0.46, (220, 240, 255, 0)),
    (0.76, (4, 12, 24, 30)),
    (0.92, (165, 220, 245, 16)),
    (1.0, (225, 246, 255, 48)),
];

/// Inner refractive bevel drawn 1px inside the outer specular rim for Liquid Glass.
pub const LENS_BEVEL_LIGHT: [(f32, Rgba); 5] = [
    (0.0, (255, 255, 255, 96)),
    (0.28, (230, 248, 255, 14)),
    (0.55, (0, 0, 0, 0)),
    (0.80, (16, 36, 56, 14)),
    (1.0, (255, 255, 255, 72)),
];

pub const LENS_BEVEL_DARK: [(f32, Rgba); 5] = [
    (0.0, (210, 240, 255, 72)),
    (0.28, (180, 225, 250, 10)),
    (0.55, (0, 0, 0, 0)),
    (0.80, (0, 4, 12, 32)),
    (1.0, (190, 230, 252, 48)),
];

/// Resolved palette shared across the dock pills, tooltip, preview card, and Control Panel RS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MuellePalette {
    pub material: Material,
    pub light: bool,
    pub tint: Rgba,
    /// Slightly denser variant used for text-heavy popups (Control Panel RS, previews).
    pub panel_tint: Rgba,
    pub lens: bool,
    /// Top-edge sheen opacity (0..=255).
    pub sheen: u8,
    /// Outer rim alphas: `[top, side, bottom, corner]`.
    pub rim: [u8; 4],
    pub separator: Rgba,
    pub shadow: Rgba,
    pub indicator: Rgba,
    pub text: Rgba,
    pub text_dim: Rgba,
}

impl MuellePalette {
    /// Resolve an [`Appearance`] against the system light-mode preference.
    ///
    /// - `LiquidGlass` (**Origin Dew**) always uses realistic light mineral dew glass.
    /// - `LiquidMist` (**Origin Mist**) always uses natural dark smoky quartz glass.
    /// - `Frosted` and `Auto` follow `system_light`.
    #[must_use]
    pub const fn resolve(choice: Appearance, system_light: bool) -> Self {
        let (material, light) = match choice {
            Appearance::Auto => (Material::Standard, system_light),
            Appearance::Light => (Material::Standard, true),
            Appearance::Dark => (Material::Standard, false),
            Appearance::Frosted => (Material::Frosted, system_light),
            Appearance::Clear => (Material::Clear, false),
            Appearance::LiquidGlass => (Material::LiquidGlass, true),
            Appearance::LiquidMist => (Material::LiquidGlass, false),
        };
        let tint = match (material, light) {
            (Material::Standard, true) => (240, 242, 246, 178),
            (Material::Standard, false) => (28, 28, 30, 176),
            (Material::Frosted, true) => (248, 250, 253, 206),
            (Material::Frosted, false) => (34, 38, 46, 206),
            (Material::Clear, _) => (255, 255, 255, 36),
            // iOS Liquid Glass (Clear / Realistic): pure translucent crystal glass matching Control Panel
            (Material::LiquidGlass, true) => (255, 255, 255, 30),
            // iOS Liquid Glass (Frosted / Natural): airy clear frosted glass matching Control Panel
            (Material::LiquidGlass, false) => (225, 238, 255, 36),
        };
        let panel_tint = match (material, light) {
            (Material::Standard, true) => (246, 246, 248, 232),
            (Material::Standard, false) => (34, 36, 42, 232),
            (Material::Frosted, true) => (246, 248, 252, 236),
            (Material::Frosted, false) => (36, 40, 48, 236),
            (Material::Clear, _) => (255, 255, 255, 62),
            (Material::LiquidGlass, true) => (248, 252, 255, 52),
            (Material::LiquidGlass, false) => (228, 238, 252, 58),
        };
        let (sheen, rim) = match (material, light) {
            (Material::Standard, _) => (38, [150, 40, 30, 105]),
            (Material::Frosted, true) => (46, [190, 60, 50, 135]),
            (Material::Frosted, false) => (30, [115, 35, 28, 90]),
            (Material::Clear, _) => (78, [255, 110, 62, 245]),
            (Material::LiquidGlass, true) => (54, [238, 122, 68, 246]),
            (Material::LiquidGlass, false) => (46, [230, 108, 62, 242]),
        };
        Self {
            material,
            light,
            tint,
            panel_tint,
            lens: matches!(material, Material::LiquidGlass),
            sheen,
            rim,
            separator: match material {
                Material::LiquidGlass => (255, 255, 255, 108),
                _ if light => (0, 0, 0, 56),
                _ => (255, 255, 255, 64),
            },
            shadow: match material {
                Material::LiquidGlass => (0, 0, 0, 34),
                _ if light => (0, 0, 0, 56),
                _ => (0, 0, 0, 96),
            },
            indicator: match material {
                Material::LiquidGlass => (255, 255, 255, 240),
                _ if light => (0, 0, 0, 180),
                _ => (255, 255, 255, 225),
            },
            text: match material {
                // Crisp luminous white text reads cleanly on iOS translucent glass over dark/mixed wallpapers
                Material::LiquidGlass => (255, 255, 255, 252),
                _ if light => (18, 22, 30, 245),
                _ => (244, 247, 252, 248),
            },
            text_dim: match material {
                Material::LiquidGlass => (235, 244, 255, 225),
                _ if light => (71, 85, 105, 225),
                _ => (196, 208, 224, 220),
            },
        }
    }

    #[must_use]
    pub const fn lens_coating(&self) -> &'static [(f32, Rgba)] {
        if self.light {
            &LENS_COATING_LIGHT
        } else {
            &LENS_COATING_DARK
        }
    }

    #[must_use]
    pub const fn lens_bevel(&self) -> &'static [(f32, Rgba)] {
        if self.light {
            &LENS_BEVEL_LIGHT
        } else {
            &LENS_BEVEL_DARK
        }
    }
}

/// Evaluate a multi-stop vertical gradient at normalized position `t` in `[0.0, 1.0]`.
#[must_use]
pub fn sample_gradient(stops: &[(f32, Rgba)], t: f32) -> Rgba {
    if stops.is_empty() {
        return (0, 0, 0, 0);
    }
    let t = t.clamp(0.0, 1.0);
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for pair in stops.windows(2) {
        let (t0, c0) = pair[0];
        let (t1, c1) = pair[1];
        if t <= t1 {
            let span = (t1 - t0).max(1e-5);
            let f = ((t - t0) / span).clamp(0.0, 1.0);
            let lerp = |a: u8, b: u8| -> u8 {
                (a as f32 + (b as f32 - a as f32) * f)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            return (
                lerp(c0.0, c1.0),
                lerp(c0.1, c1.1),
                lerp(c0.2, c1.2),
                lerp(c0.3, c1.3),
            );
        }
    }
    stops[stops.len() - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_from_str_round_trips_all_variants() {
        for a in Appearance::ALL {
            let Ok(parsed) = a.config_key().parse::<Appearance>();
            assert_eq!(parsed, a, "round-trip failed for {a:?}");
        }
    }

    #[test]
    fn visibility_from_str_round_trips_all_variants() {
        for v in VisibilityMode::ALL {
            let Ok(parsed) = v.config_key().parse::<VisibilityMode>();
            assert_eq!(parsed, v, "round-trip failed for {v:?}");
        }
    }

    #[test]
    fn resolve_enables_lens_only_for_liquid_glass() {
        for sys_light in [false, true] {
            let dew = MuellePalette::resolve(Appearance::LiquidGlass, sys_light);
            assert!(dew.lens);
            assert!(dew.light);

            let mist = MuellePalette::resolve(Appearance::LiquidMist, sys_light);
            assert!(mist.lens);
            assert!(!mist.light);

            let dark = MuellePalette::resolve(Appearance::Dark, sys_light);
            assert!(!dark.lens);
            assert!(!dark.light);

            let light = MuellePalette::resolve(Appearance::Light, sys_light);
            assert!(!light.lens);
            assert!(light.light);

            let clear = MuellePalette::resolve(Appearance::Clear, sys_light);
            assert!(!clear.lens);
            assert!(!clear.light);
        }
    }

    #[test]
    fn sample_gradient_interpolates_endpoints_and_midpoint() {
        let stops = [(0.0, (0, 0, 0, 0)), (1.0, (100, 200, 250, 255))];
        assert_eq!(sample_gradient(&stops, 0.0), (0, 0, 0, 0));
        assert_eq!(sample_gradient(&stops, 1.0), (100, 200, 250, 255));
        let mid = sample_gradient(&stops, 0.5);
        assert_eq!(mid, (50, 100, 125, 128));
    }
}
