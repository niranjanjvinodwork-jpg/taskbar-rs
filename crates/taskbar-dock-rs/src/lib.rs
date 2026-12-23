pub mod config;
#[cfg(windows)]
pub mod windows;

use dock_anim_core::{
    classify_button, should_animate_button, ButtonKind, DockAnimationState, DockSettings,
    PillBounds, TaskbarEdge, TaskbarItem, TaskbarPillFrame,
};
use std::collections::HashMap;

/// XAML target descriptors for Windows 11 `Taskbar.View.dll`.
/// Icons are never swapped or replaced: transforms and pill borders wrap native elements.
pub const XAML_APPS_HOST_SELECTORS: &[&str] = &[
    "Taskbar.TaskbarFrameRepeater",
    "Taskbar.TaskbarItemHost",
];
pub const XAML_CONTROL_CENTER_SELECTOR: &str = "SystemTray.OmniButton#ControlCenterButton";
pub const XAML_NOTIFICATION_CENTER_SELECTOR: &str =
    "SystemTray.OmniButton#NotificationCenterButton";
pub const XAML_TRAY_STACK_SELECTOR: &str = "SystemTray.SystemTrayFrame";

/// Per-monitor dock state combining the apps pill and bottom-right tray pill.
#[derive(Debug, Clone)]
pub struct MonitorDockContext {
    pub monitor_key: usize,
    pub edge: TaskbarEdge,
    pub apps_state: DockAnimationState,
    pub tray_state: DockAnimationState,
}

impl MonitorDockContext {
    pub fn new(monitor_key: usize, edge: TaskbarEdge) -> Self {
        Self {
            monitor_key,
            edge,
            apps_state: DockAnimationState::new(edge),
            tray_state: DockAnimationState::new(edge),
        }
    }

    pub fn set_edge(&mut self, edge: TaskbarEdge) {
        self.edge = edge;
        self.apps_state.edge = edge;
        self.tray_state.edge = edge;
    }

    /// Register a native taskbar item using its original element ID and OS icon.
    pub fn upsert_native_item(
        &mut self,
        settings: &DockSettings,
        id: u64,
        class_name: &str,
        name: &str,
        automation_id: &str,
        original_anchor: f64,
        size: f64,
    ) -> ButtonKind {
        let kind = classify_button(class_name, name, automation_id);
        let animatable = should_animate_button(
            kind,
            settings.exclude_system_buttons_mode,
            settings.tray_pill.hover_effect_enabled,
        );
        let item = TaskbarItem::new(id, kind, original_anchor, size, animatable);

        if kind.is_tray_pill_member() {
            if let Some(existing) = self.tray_state.items.iter_mut().find(|i| i.id == id) {
                existing.original_anchor = original_anchor;
                existing.size = size;
                existing.animatable = animatable;
            } else {
                self.tray_state.items.push(item);
            }
        } else if let Some(existing) = self.apps_state.items.iter_mut().find(|i| i.id == id) {
            existing.original_anchor = original_anchor;
            existing.size = size;
            existing.animatable = animatable;
        } else {
            self.apps_state.items.push(item);
        }

        kind
    }

    /// Advance both the apps dock animation and bottom-right tray pill animation.
    pub fn tick(&mut self, settings: &DockSettings, dt_ms: f64) {
        self.apps_state.tick(settings, dt_ms, false);
        if settings.tray_pill.hover_effect_enabled {
            self.tray_state.tick(settings, dt_ms, true);
        }
    }

    /// Compute the floating glass pill bounds for the apps dock and the bottom-right
    /// Control Center & Notification Center area.
    pub fn compute_pill_frame(
        &self,
        settings: &DockSettings,
        apps_rect: (f64, f64, f64, f64),
        control_center_rect: (f64, f64, f64, f64),
        notification_center_rect: (f64, f64, f64, f64),
    ) -> TaskbarPillFrame {
        let apps_pill = PillBounds::from_state(
            &self.apps_state,
            apps_rect.0,
            apps_rect.1,
            apps_rect.2,
            apps_rect.3,
            &settings.apps_pill,
        );

        let (tray_pill, control_center_pill, notification_center_pill) =
            if settings.tray_pill.unified_pill {
                let min_x = control_center_rect.0.min(notification_center_rect.0);
                let min_y = control_center_rect.1.min(notification_center_rect.1);
                let max_x = (control_center_rect.0 + control_center_rect.2)
                    .max(notification_center_rect.0 + notification_center_rect.2);
                let max_y = (control_center_rect.1 + control_center_rect.3)
                    .max(notification_center_rect.1 + notification_center_rect.3);
                let unified = PillBounds::from_state(
                    &self.tray_state,
                    min_x,
                    min_y,
                    max_x - min_x,
                    max_y - min_y,
                    &settings.tray_pill.pill,
                );
                (unified, None, None)
            } else {
                let cc = PillBounds::from_state(
                    &self.tray_state,
                    control_center_rect.0,
                    control_center_rect.1,
                    control_center_rect.2,
                    control_center_rect.3,
                    &settings.tray_pill.pill,
                );
                let nc = PillBounds::from_state(
                    &self.tray_state,
                    notification_center_rect.0,
                    notification_center_rect.1,
                    notification_center_rect.2,
                    notification_center_rect.3,
                    &settings.tray_pill.pill,
                );
                (None, cc, nc)
            };

        TaskbarPillFrame {
            apps_pill,
            tray_pill,
            control_center_pill,
            notification_center_pill,
        }
    }
}

/// Multi-monitor engine mirroring `g_contexts` in Taskbar Dock Animation Plus.
#[derive(Debug, Default)]
pub struct TaskbarDockEngine {
    pub settings: DockSettings,
    pub monitors: HashMap<usize, MonitorDockContext>,
}

impl TaskbarDockEngine {
    pub fn new(settings: DockSettings) -> Self {
        Self {
            settings: settings.sanitized(),
            monitors: HashMap::new(),
        }
    }

    pub fn update_settings(&mut self, settings: DockSettings) {
        self.settings = settings.sanitized();
        for ctx in self.monitors.values_mut() {
            for item in &mut ctx.apps_state.items {
                item.animatable = should_animate_button(
                    item.kind,
                    self.settings.exclude_system_buttons_mode,
                    self.settings.tray_pill.hover_effect_enabled,
                );
            }
            for item in &mut ctx.tray_state.items {
                item.animatable = should_animate_button(
                    item.kind,
                    self.settings.exclude_system_buttons_mode,
                    self.settings.tray_pill.hover_effect_enabled,
                );
            }
        }
    }

    pub fn monitor_mut(&mut self, key: usize, edge: TaskbarEdge) -> &mut MonitorDockContext {
        let entry = self
            .monitors
            .entry(key)
            .or_insert_with(|| MonitorDockContext::new(key, edge));
        entry.set_edge(edge);
        entry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_supports_unified_and_split_right_bottom_pills() {
        let mut settings = DockSettings::default();
        let mut engine = TaskbarDockEngine::new(settings.clone());
        let ctx = engine.monitor_mut(1, TaskbarEdge::Bottom);

        ctx.upsert_native_item(&settings, 10, "Taskbar.TaskListButton", "Chrome", "Appid:Chrome", 500.0, 44.0);
        ctx.upsert_native_item(
            &settings,
            20,
            "SystemTray.OmniButton",
            "Quick Settings",
            "ControlCenterButton",
            1750.0,
            78.0,
        );
        ctx.upsert_native_item(
            &settings,
            21,
            "SystemTray.OmniButton",
            "Notification Center",
            "NotificationCenterButton",
            1845.0,
            96.0,
        );

        assert_eq!(ctx.apps_state.items.len(), 1);
        assert_eq!(ctx.tray_state.items.len(), 2);
        assert!(ctx.tray_state.items.iter().all(|i| i.animatable));

        ctx.tray_state.on_pointer_moved(1750.0);
        ctx.tick(&settings, 160.0);

        let unified = ctx.compute_pill_frame(
            &settings,
            (460.0, 8.0, 260.0, 40.0),
            (1711.0, 8.0, 78.0, 40.0),
            (1797.0, 8.0, 96.0, 40.0),
        );
        assert!(unified.apps_pill.is_some());
        assert!(unified.tray_pill.is_some());
        assert!(unified.control_center_pill.is_none());
        assert!(unified.notification_center_pill.is_none());

        settings.tray_pill.unified_pill = false;
        engine.update_settings(settings.clone());
        let split = engine.monitors[&1].compute_pill_frame(
            &settings,
            (460.0, 8.0, 260.0, 40.0),
            (1711.0, 8.0, 78.0, 40.0),
            (1797.0, 8.0, 96.0, 40.0),
        );
        assert!(split.tray_pill.is_none());
        assert!(split.control_center_pill.is_some());
        assert!(split.notification_center_pill.is_some());
    }
}
