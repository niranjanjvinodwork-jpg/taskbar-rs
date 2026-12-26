pub mod animation;
pub mod classify;
pub mod pill;
pub mod settings;
pub mod theme;

pub use animation::{
    calculate_scale, compute_transform_origin, elastic_falloff, elastic_falloff_integral,
    DockAnimationState, HostSignature, IconTransform, TaskbarItem, BOUNCE_PERIOD_MS,
    BOUNCE_SCALE_AMOUNT, BOUNCE_TRANSLATE_Y, DIRTY_CHECK_INTERVAL_MS, MOUSE_STOP_THRESHOLD,
};
pub use classify::{classify_button, should_animate_button, ButtonKind};
pub use pill::{PillBounds, TaskbarPillFrame};
pub use settings::{
    AnimationCurve, DockSettings, ExcludeSystemButtonsMode, PillStyle, TaskbarEdge,
    TrayPillSettings,
};
pub use theme::{
    sample_gradient, Appearance, Material, MuellePalette, Rgba, VisibilityMode, LENS_BEVEL_DARK,
    LENS_BEVEL_LIGHT, LENS_COATING_DARK, LENS_COATING_LIGHT,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_curve_matches_original_endpoints() {
        let s_center = calculate_scale(0.0, 100.0, 1.3, AnimationCurve::Cosine);
        let s_mid = calculate_scale(50.0, 100.0, 1.3, AnimationCurve::Cosine);
        let s_edge = calculate_scale(100.0, 100.0, 1.3, AnimationCurve::Cosine);
        let s_out = calculate_scale(120.0, 100.0, 1.3, AnimationCurve::Cosine);

        assert!((s_center - 1.3).abs() < 1e-9);
        assert!((s_mid - 1.15).abs() < 1e-6);
        assert!((s_edge - 1.0).abs() < 1e-9);
        assert!((s_out - 1.0).abs() < 1e-9);
    }

    #[test]
    fn linear_and_exponential_curves_are_monotonic() {
        let l1 = calculate_scale(25.0, 100.0, 1.5, AnimationCurve::Linear);
        let l2 = calculate_scale(75.0, 100.0, 1.5, AnimationCurve::Linear);
        assert!(l1 > l2 && l2 > 1.0);

        let e1 = calculate_scale(25.0, 100.0, 1.5, AnimationCurve::Exponential);
        let e2 = calculate_scale(75.0, 100.0, 1.5, AnimationCurve::Exponential);
        assert!(e1 > e2 && e2 > 1.0);
        // Exponential decays faster than linear at midpoint.
        let e_mid = calculate_scale(50.0, 100.0, 1.5, AnimationCurve::Exponential);
        let l_mid = calculate_scale(50.0, 100.0, 1.5, AnimationCurve::Linear);
        assert!(e_mid < l_mid);
    }

    #[test]
    fn default_animates_every_app_and_tray_button() {
        let settings = DockSettings::default();
        assert_eq!(
            settings.exclude_system_buttons_mode,
            ExcludeSystemButtonsMode::AnimateAll
        );
        assert!(settings.preserve_native_icons);
        assert!(settings.apps_pill.enabled);
        assert!(settings.tray_pill.pill.enabled);
        assert!(settings.tray_pill.hover_effect_enabled);

        for kind in [
            ButtonKind::App,
            ButtonKind::Start,
            ButtonKind::Search,
            ButtonKind::TaskView,
            ButtonKind::Widgets,
            ButtonKind::ControlCenter,
            ButtonKind::NotificationCenter,
            ButtonKind::SystemTrayItem,
        ] {
            assert!(should_animate_button(
                kind,
                settings.exclude_system_buttons_mode,
                settings.tray_pill.hover_effect_enabled
            ));
        }
    }

    #[test]
    fn classifier_detects_apps_and_right_bottom_omni_buttons() {
        assert_eq!(
            classify_button("Taskbar.TaskListButton", "Firefox", "Appid:Mozilla.Firefox"),
            ButtonKind::App
        );
        assert_eq!(
            classify_button(
                "SystemTray.OmniButton",
                "Quick Settings",
                "ControlCenterButton"
            ),
            ButtonKind::ControlCenter
        );
        assert_eq!(
            classify_button(
                "SystemTray.OmniButton",
                "Clock & Notifications",
                "NotificationCenterButton"
            ),
            ButtonKind::NotificationCenter
        );
        assert_eq!(
            classify_button("Taskbar.ExperienceToggleButton", "Start", "StartButton"),
            ButtonKind::Start
        );
    }

    #[test]
    fn dock_state_focus_bounce_and_reset() {
        let settings = DockSettings {
            focus_duration_ms: 100.0,
            bounce_delay_ms: 200,
            lerp_speed: 0.0,
            ..DockSettings::default()
        };
        let mut state = DockAnimationState::new(TaskbarEdge::Bottom);
        state.items = vec![
            TaskbarItem::new(1, ButtonKind::App, 100.0, 44.0, true),
            TaskbarItem::new(2, ButtonKind::App, 148.0, 44.0, true),
            TaskbarItem::new(3, ButtonKind::App, 196.0, 44.0, true),
        ];

        state.on_pointer_moved(148.0);
        state.tick(&settings, 100.0, false);

        assert!((state.animation_intensity - 1.0).abs() < 1e-9);
        assert!((state.items[1].transform.wave_scale - 1.55).abs() < 1e-6);
        // Neighbors push apart symmetrically.
        assert!(state.items[0].transform.wave_translate_x < 0.0);
        assert!(state.items[2].transform.wave_translate_x > 0.0);
        assert!(state.last_total_expansion > 0.0);

        // Wait past bounce_delay_ms so idle breathing fades in smoothly.
        state.tick(&settings, 250.0, false);
        assert!(state.is_bouncing);
        assert!(state.bounce_intensity > 0.0);

        // Exit and fade out completely.
        state.on_pointer_exited();
        state.tick(&settings, 120.0, false);
        assert!(state.is_idle());
        assert!((state.items[1].transform.wave_scale - 1.0).abs() < 1e-9);
        assert!((state.last_total_expansion - 0.0).abs() < 1e-9);
    }

    #[test]
    fn pill_bounds_expand_symmetrically_with_magnification() {
        let style = PillStyle::default();
        let idle = PillBounds::compute(TaskbarEdge::Bottom, 400.0, 10.0, 240.0, 40.0, 0.0, &style)
            .expect("pill enabled");
        let hovered =
            PillBounds::compute(TaskbarEdge::Bottom, 400.0, 10.0, 240.0, 40.0, 28.0, &style)
                .expect("pill enabled");

        assert!((hovered.width - (idle.width + 28.0)).abs() < 1e-9);
        assert!((hovered.x - (idle.x - 14.0)).abs() < 1e-9);
        assert_eq!(hovered.corner_radius, style.corner_radius);
    }

    #[test]
    fn vertical_taskbar_uses_y_axis_translation() {
        let settings = DockSettings {
            lerp_speed: 0.0,
            focus_duration_ms: 50.0,
            ..DockSettings::default()
        };
        let mut state = DockAnimationState::new(TaskbarEdge::Left);
        state.items = vec![
            TaskbarItem::new(1, ButtonKind::App, 100.0, 44.0, true),
            TaskbarItem::new(2, ButtonKind::App, 148.0, 44.0, true),
        ];

        state.on_pointer_moved(100.0);
        state.tick(&settings, 50.0, false);

        assert_eq!(state.items[0].transform.wave_translate_x, 0.0);
        assert!(state.items[1].transform.wave_translate_y > 0.0);
        assert_eq!(state.items[0].transform.origin_x, 0.0);
    }

    #[test]
    fn host_signature_detects_reorder_and_size_change() {
        let s1 = HostSignature::compute(&[(1, 44.0), (2, 44.0)], 88.0);
        let s2 = HostSignature::compute(&[(2, 44.0), (1, 44.0)], 88.0);
        let s3 = HostSignature::compute(&[(1, 44.0), (2, 48.0)], 92.0);
        assert!(s1.differs_from(s2));
        assert!(s1.differs_from(s3));
        assert!(!s1.differs_from(s1));
    }
}
