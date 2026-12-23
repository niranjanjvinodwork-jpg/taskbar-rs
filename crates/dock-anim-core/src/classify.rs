use crate::settings::ExcludeSystemButtonsMode;

/// Classification of taskbar & system tray buttons.
/// Extended from Taskbar Dock Animation Plus to also identify bottom-right
/// Control Center and Notification Center omni-buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonKind {
    App,
    Start,
    Search,
    TaskView,
    Widgets,
    Weather,
    ControlCenter,
    NotificationCenter,
    SystemTrayItem,
    SystemOther,
}

impl ButtonKind {
    pub fn is_tray_pill_member(self) -> bool {
        matches!(
            self,
            Self::ControlCenter | Self::NotificationCenter | Self::SystemTrayItem
        )
    }

    pub fn is_apps_pill_member(self) -> bool {
        matches!(
            self,
            Self::App | Self::Start | Self::Search | Self::TaskView | Self::Widgets | Self::Weather
        )
    }
}

/// Port of `ClassifyButton` from `taskbar-dock-animation-plus.wh.cpp`,
/// plus detection for `SystemTray.OmniButton#ControlCenterButton` and
/// `SystemTray.OmniButton#NotificationCenterButton`.
pub fn classify_button(class_name: &str, name: &str, automation_id: &str) -> ButtonKind {
    let cn = class_name.to_lowercase();
    let aid = automation_id.to_lowercase();
    let fe = name.to_lowercase();

    let matches = |needle: &str| cn.contains(needle) || aid.contains(needle) || fe.contains(needle);

    if matches("controlcenterbutton") || matches("quicksettings") || matches("controlcenter") {
        return ButtonKind::ControlCenter;
    }
    if matches("notificationcenterbutton") || matches("notificationcenter") {
        return ButtonKind::NotificationCenter;
    }
    if matches("systemtray.notifyiconview")
        || matches("systemtray.chevron")
        || matches("trayicon")
        || matches("omnibutton")
    {
        return ButtonKind::SystemTrayItem;
    }

    if matches("startbutton") {
        return ButtonKind::Start;
    }
    if matches("searchbutton") {
        return ButtonKind::Search;
    }
    if matches("taskviewbutton") {
        return ButtonKind::TaskView;
    }
    if matches("widgetsbutton") {
        return ButtonKind::Widgets;
    }
    if matches("weather") {
        return ButtonKind::Weather;
    }

    if matches("appid:") {
        return ButtonKind::App;
    }

    if cn == "taskbar.tasklistbutton" || cn.ends_with(".tasklistbutton") {
        return ButtonKind::App;
    }

    ButtonKind::SystemOther
}

/// Returns whether a classified button should receive hover magnification.
/// With the default `ExcludeSystemButtonsMode::AnimateAll`, every app and
/// system button is animated (matching "Every app should be supported and
/// everything should have the hover effect").
pub fn should_animate_button(
    kind: ButtonKind,
    mode: ExcludeSystemButtonsMode,
    tray_hover_enabled: bool,
) -> bool {
    if kind.is_tray_pill_member() {
        return tray_hover_enabled;
    }

    match mode {
        ExcludeSystemButtonsMode::AnimateAll => true,
        ExcludeSystemButtonsMode::ExcludeStart => kind != ButtonKind::Start,
        ExcludeSystemButtonsMode::AppsOnly => kind == ButtonKind::App,
    }
}
