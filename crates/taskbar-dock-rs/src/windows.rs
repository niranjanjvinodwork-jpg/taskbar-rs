//! Live Windows 11 native dock & hover overlay for `TaskbarRS.exe`.
//!
//! Double-clicking `TaskbarRS.exe` launches a frameless, click-through-where-transparent
//! layered overlay (`UpdateLayeredWindow`) anchored to the bottom of the primary monitor:
//! - Discovers ALL visible top-level Windows 11 apps (`EnumWindows`) + pinned `.lnk` shortcuts.
//! - Extracts each app's **exact real Windows 11 icon** (`WM_GETICON` / `GCLP_HICON` / `SHGetFileInfoW`).
//! - Renders a translucent anti-aliased **Apps Dock Pill** at bottom center with **60 FPS macOS wave hover**
//!   using `dock-anim-core` (`Cosine`, `155%` scale, `130px` radius, `65%` spacing, lift, idle bounce, tooltip).
//! - Renders a translucent **Control Center & Notification Center Pill** at bottom right:
//!   - Live Wi-Fi / Volume / Battery (`Win + A` opens real Windows 11 Quick Settings!)
//!   - Live Clock / Date / Bell (`Win + N` opens real Windows 11 Notification Center!)
//! - Safely hides the native Windows 11 taskbar (`Shell_TrayWnd`) while running and **ALWAYS**
//!   restores it on exit, right-click → Exit, `Ctrl + Alt + Q`, or panic.

use crate::win_canvas::{Canvas, IconBitmap};
use dock_anim_core::{
    Appearance, ButtonKind, DockAnimationState, DockSettings, MuellePalette, TaskbarEdge,
    TaskbarItem, VisibilityMode,
};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, MAX_PATH, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC,
    DeleteObject, DrawTextW, GetDC, GetDIBits, GetObjectW, ReleaseDC, SelectObject, SetBkMode,
    SetStretchBltMode, SetTextColor, StretchBlt, AC_SRC_ALPHA, AC_SRC_OVER, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY, DIB_RGB_COLORS, DT_CENTER,
    DT_NOCLIP, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FW_MEDIUM, FW_NORMAL, HALFTONE, HBITMAP, HDC,
    HFONT, HGDIOBJ, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, ShellExecuteW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, EnumWindows, FindWindowW, GetClassLongPtrW, GetCursorPos,
    GetForegroundWindow, GetIconInfo, GetMessageW, GetSystemMetrics, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW,
    SendMessageTimeoutW, SetForegroundWindow, SetTimer, ShowWindow, TrackPopupMenu,
    TranslateMessage, UpdateLayeredWindow, GCLP_HICON, GCLP_HICONSM, GWL_EXSTYLE, HICON, ICON_BIG,
    ICON_SMALL2, IDC_ARROW, MF_SEPARATOR, MF_STRING, MSG, SMTO_ABORTIFHUNG, SM_CXSCREEN,
    SM_CYSCREEN, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, ULW_ALPHA, WM_CLOSE, WM_DESTROY, WM_GETICON, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_MBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_FRAME: usize = 1;
const TIMER_REFRESH_APPS: usize = 2;
const HOTKEY_QUIT: i32 = 1001;

const TIMER_FAST_MS: u32 = 16; // 60 FPS while hovering/animating
const TIMER_IDLE_MS: u32 = 200; // 5 Hz ultra-low-power polling when hidden/idle
const TIMER_REFRESH_MS: u32 = 3000; // Refresh window list every 3s (only when visible)

const MENU_TOGGLE_TASKBAR: usize = 101;
const MENU_TOGGLE_UNIFIED: usize = 102;
const MENU_TOGGLE_STARTUP: usize = 105;
const MENU_SHOW_TRAY_OVERFLOW: usize = 107;
const MENU_RESTORE_WALLPAPER: usize = 108;
const MENU_REFRESH: usize = 103;
const MENU_EXIT: usize = 104;
const MENU_TOGGLE_SHIMMER: usize = 220;
const MENU_ADD_TRAY_APP: usize = 221;
const MENU_APP_BASE: usize = 201; // 201..=206 -> Appearance::ALL
const MENU_VIS_BASE: usize = 211; // 211..=213 -> VisibilityMode::ALL

const OVERLAY_HEIGHT: i32 = 254;
const PILL_HEIGHT: f32 = 66.0;
const PILL_BOTTOM_MARGIN: f32 = 8.0;
const BASE_ICON_SIZE: f32 = 38.0;
const BASE_ITEM_SLOT: f32 = 48.0;
const RECYCLE_BIN_ID: u64 = 9_999;
const TRAY_CELL_HIDDEN_ICONS: u64 = u64::MAX;
const TRAY_CELL_ADD_APP: u64 = u64::MAX - 1;
const CUSTOM_TRAY_ID_BASE: u64 = 50_000;
const WINDOWS_TRAY_ID_BASE: u64 = 2_000_000;

struct CustomTrayApp {
    id: u64,
    label: String,
    path: String,
    icon: Option<IconBitmap>,
}

#[derive(Clone)]
struct PreviewCard {
    hwnd: isize,
    title: String,
    subtitle: &'static str,
    is_active: bool,
    icon: Option<IconBitmap>,
    snapshot: Option<IconBitmap>,
}

#[derive(Clone)]
enum EntryAction {
    StartMenu,
    Window { hwnd: isize },
    Shortcut { path: String },
    RecycleBin { empty: bool },
}

struct DockEntry {
    id: u64,
    label: String,
    action: EntryAction,
    /// All open top-level window HWNDs grouped under this app (for multi-window previews).
    windows: Vec<isize>,
    icon: Option<IconBitmap>,
    is_running: bool,
    is_active: bool,
    /// Last rendered screen rect (window-local coordinates) for click hit-testing.
    hit_rect: (f32, f32, f32, f32),
}

struct CachedPinned {
    id: u64,
    label: String,
    path: String,
    icon: Option<IconBitmap>,
}

/// Reusable DIB section + cached Segoe UI fonts so dock frames allocate zero GDI objects.
struct DockDib {
    hdc: isize,
    dib: isize,
    old_obj: isize,
    bits: usize,
    width: i32,
    height: i32,
    font_time: isize,
    font_date: isize,
    font_tooltip: isize,
    font_preview_sub: isize,
}

impl DockDib {
    fn new() -> Self {
        Self {
            hdc: 0,
            dib: 0,
            old_obj: 0,
            bits: 0,
            width: 0,
            height: 0,
            font_time: 0,
            font_date: 0,
            font_tooltip: 0,
            font_preview_sub: 0,
        }
    }

    fn make_font(size: i32, bold: bool) -> isize {
        unsafe {
            CreateFontW(
                size,
                0,
                0,
                0,
                if bold {
                    FW_MEDIUM.0 as i32
                } else {
                    FW_NORMAL.0 as i32
                },
                0,
                0,
                0,
                0,
                0,
                0,
                CLEARTYPE_QUALITY.0 as u32,
                0,
                w!("Segoe UI"),
            )
            .0 as isize
        }
    }

    fn ensure_size(&mut self, w: i32, h: i32) -> bool {
        if self.hdc != 0 && self.dib != 0 && self.width == w && self.height == h {
            return true;
        }
        self.release_surface();
        unsafe {
            let hdc_mem = CreateCompatibleDC(None);
            if hdc_mem.0.is_null() {
                return false;
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(hdc_mem, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(hdc_mem);
                return false;
            };
            if bits.is_null() {
                let _ = DeleteObject(dib);
                let _ = DeleteDC(hdc_mem);
                return false;
            }
            let old = SelectObject(hdc_mem, dib);
            self.hdc = hdc_mem.0 as isize;
            self.dib = dib.0 as isize;
            self.old_obj = old.0 as isize;
            self.bits = bits as usize;
            self.width = w;
            self.height = h;
            if self.font_time == 0 {
                self.font_time = Self::make_font(28, true);
            }
            if self.font_date == 0 {
                self.font_date = Self::make_font(22, false);
            }
            if self.font_tooltip == 0 {
                self.font_tooltip = Self::make_font(20, true);
            }
            if self.font_preview_sub == 0 {
                self.font_preview_sub = Self::make_font(14, false);
            }
            true
        }
    }

    fn release_surface(&mut self) {
        unsafe {
            if self.hdc != 0 && self.old_obj != 0 {
                let _ = SelectObject(
                    HDC(self.hdc as *mut c_void),
                    HGDIOBJ(self.old_obj as *mut c_void),
                );
            }
            if self.dib != 0 {
                let _ = DeleteObject(HBITMAP(self.dib as *mut c_void));
            }
            if self.hdc != 0 {
                let _ = DeleteDC(HDC(self.hdc as *mut c_void));
            }
        }
        self.hdc = 0;
        self.dib = 0;
        self.old_obj = 0;
        self.bits = 0;
        self.width = 0;
        self.height = 0;
    }
}

impl Drop for DockDib {
    fn drop(&mut self) {
        self.release_surface();
        unsafe {
            for f in [
                self.font_time,
                self.font_date,
                self.font_tooltip,
                self.font_preview_sub,
            ] {
                if f != 0 {
                    let _ = DeleteObject(HFONT(f as *mut c_void));
                }
            }
        }
    }
}

struct AppState {
    settings: DockSettings,
    screen_w: i32,
    screen_h: i32,
    overlay_hwnd: isize,
    native_taskbar_hidden: bool,
    entries: Vec<DockEntry>,
    pinned_cache: Option<Vec<CachedPinned>>,
    pinned_dir_mtime: Option<std::time::SystemTime>,
    icon_cache: HashMap<String, IconBitmap>,
    apps_anim: DockAnimationState,
    tray_anim: DockAnimationState,
    apps_pill_rect: (f32, f32, f32, f32),
    overflow_rect: (f32, f32, f32, f32),
    cc_rect: (f32, f32, f32, f32),
    nc_rect: (f32, f32, f32, f32),
    tray_popup_open: bool,
    tray_popup_rect: (f32, f32, f32, f32),
    tray_popup_items: Vec<(f32, f32, f32, f32, u64)>,
    custom_tray_apps: Vec<CustomTrayApp>,
    windows_tray_apps: Vec<CustomTrayApp>,
    windows_tray_synced_at: Option<std::time::Instant>,
    canvas: Canvas,
    dib: DockDib,
    hovered_tooltip: Option<(String, f32, f32)>,
    hovered_previews: Vec<PreviewCard>,
    preview_anchor: (f32, f32),
    preview_rects: Vec<(f32, f32, f32, f32, isize)>,
    preview_close_rects: Vec<(f32, f32, f32, f32, isize)>,
    hover_app_id: Option<u64>,
    hover_started_at: Option<std::time::Instant>,
    preview_cache: HashMap<isize, (std::time::Instant, IconBitmap)>,
    last_cursor: (i32, i32),
    last_minute: u16,
    battery_cache: (u8, bool, Option<std::time::Instant>),
    recycle_bin_cache: (bool, Option<std::time::Instant>),
    sys_light_cache: (bool, Option<std::time::Instant>),
    appearance: Appearance,
    visibility_mode: VisibilityMode,
    shimmer_enabled: bool,
    shimmer_origin: std::time::Instant,
    force_redraw: bool,
    dock_revealed: bool,
    dock_reveal: f32,
    timer_fast: bool,
}

impl AppState {
    fn overlay_hwnd(&self) -> HWND {
        HWND(self.overlay_hwnd as *mut c_void)
    }

    fn current_palette(&mut self) -> MuellePalette {
        let need_poll = self
            .sys_light_cache
            .1
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(5))
            .unwrap_or(true);
        if need_poll {
            let light = read_system_light_mode();
            self.sys_light_cache = (light, Some(std::time::Instant::now()));
        }
        MuellePalette::resolve(self.appearance, self.sys_light_cache.0)
    }
}

static STATE: OnceLock<Mutex<AppState>> = OnceLock::new();

fn look_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("TaskbarRS").join("look.cfg"))
}

const LOOK_CONFIG_REV: &str = "2";

fn load_look_prefs() -> (Appearance, VisibilityMode, bool) {
    let mut appearance = Appearance::LiquidMist;
    let mut visibility = VisibilityMode::Intelligent;
    let mut shimmer = true;
    let mut current_rev = false;
    let mut had_file = false;
    if let Some(path) = look_config_path() {
        if let Ok(content) = std::fs::read_to_string(&path) {
            had_file = true;
            for line in content.lines() {
                if let Some(v) = line.strip_prefix("appearance=") {
                    let Ok(parsed) = v.trim().parse();
                    appearance = parsed;
                } else if let Some(v) = line.strip_prefix("visibility=") {
                    let Ok(parsed) = v.trim().parse();
                    visibility = parsed;
                } else if let Some(v) = line.strip_prefix("shimmer=") {
                    shimmer = !matches!(v.trim(), "0" | "false" | "off");
                } else if let Some(v) = line.strip_prefix("look_rev=") {
                    current_rev = v.trim() == LOOK_CONFIG_REV;
                }
            }
        }
    }
    if had_file && !current_rev {
        appearance = Appearance::LiquidMist;
        save_look_prefs(appearance, visibility, shimmer);
    }
    (appearance, visibility, shimmer)
}

fn save_look_prefs(appearance: Appearance, visibility: VisibilityMode, shimmer: bool) {
    if let Some(path) = look_config_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = format!(
            "look_rev={LOOK_CONFIG_REV}\nappearance={}\nvisibility={}\nshimmer={}\n",
            appearance.config_key(),
            visibility.config_key(),
            if shimmer { 1 } else { 0 }
        );
        let _ = std::fs::write(path, body);
    }
}

fn tray_apps_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("TaskbarRS").join("tray_apps.cfg"))
}

fn custom_app_label_from_path(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("App")
        .to_string()
}

fn save_custom_tray_apps(apps: &[CustomTrayApp]) {
    if let Some(path) = tray_apps_config_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = apps
            .iter()
            .map(|a| a.path.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let _ = std::fs::write(path, body);
    }
}

fn pinned_taskbar_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| {
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar")
    })
}

fn detect_notch_rs_exe() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let names = [
        "notch-rs.exe",
        "NotchRS.exe",
        "Notch-RS.exe",
        "notch_rs.exe",
    ];
    if let Ok(exe_dir) = std::env::current_exe().and_then(|p| {
        p.parent()
            .map(|d| d.to_path_buf())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no parent"))
    }) {
        for n in names {
            candidates.push(exe_dir.join(n));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        for n in names {
            candidates.push(base.join("Programs").join("notch-rs").join(n));
            candidates.push(base.join("notch-rs").join(n));
            candidates.push(base.join("NotchRS").join(n));
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let base = PathBuf::from(profile);
        for n in names {
            candidates.push(base.join("notch-rs").join(n));
            candidates.push(base.join("Downloads").join(n));
        }
    }
    for n in names {
        candidates.push(PathBuf::from("C:\\Apps").join(n));
        candidates.push(PathBuf::from("C:\\Program Files\\NotchRS").join(n));
    }
    // Prefer the most recently modified executable if multiple builds exist (e.g. Downloads).
    candidates
        .into_iter()
        .filter(|p| p.exists())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

fn load_custom_tray_apps(icon_cache: &mut HashMap<String, IconBitmap>) -> Vec<CustomTrayApp> {
    let mut apps: Vec<CustomTrayApp> = Vec::new();
    let push_unique = |list: &mut Vec<CustomTrayApp>,
                       cache: &mut HashMap<String, IconBitmap>,
                       label: String,
                       p: &str| {
        if p.is_empty()
            || list
                .iter()
                .any(|a| a.path.eq_ignore_ascii_case(p) || a.label.eq_ignore_ascii_case(&label))
        {
            return;
        }
        let cache_key = format!("custom-tray:{}", p.to_lowercase());
        let icon = cache.get(&cache_key).cloned().or_else(|| {
            let bmp = extract_icon_for_path(p);
            if let Some(ref b) = bmp {
                cache.insert(cache_key.clone(), b.clone());
            }
            bmp
        });
        let id = CUSTOM_TRAY_ID_BASE + list.len() as u64;
        list.push(CustomTrayApp {
            id,
            label,
            path: p.to_string(),
            icon,
        });
    };

    if let Some(path) = tray_apps_config_path() {
        if let Ok(content) = std::fs::read_to_string(path) {
            for line in content.lines() {
                let p = line.trim();
                if !p.is_empty() {
                    push_unique(&mut apps, icon_cache, custom_app_label_from_path(p), p);
                }
            }
        }
    }

    // Ensure latest Notch RS and Taskbar RS are always available in the tray icon grid.
    if let Some(notch_exe) = detect_notch_rs_exe() {
        let p = notch_exe.to_string_lossy().to_string();
        push_unique(&mut apps, icon_cache, "Notch RS".to_string(), &p);
    }
    if let Ok(self_exe) = std::env::current_exe() {
        let p = self_exe.to_string_lossy().to_string();
        push_unique(&mut apps, icon_cache, "Taskbar RS".to_string(), &p);
    }

    apps
}

/// Expand Windows 11 Known Folder GUIDs stored in `NotifyIconSettings\*\ExecutablePath`
/// (e.g. `{6D809377-...}\App\app.exe` -> `C:\Program Files\App\app.exe`).
fn expand_known_folder_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let env_or = |key: &str, fallback: &str| -> String {
        std::env::var(key)
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    };
    let mappings: [(&str, String); 9] = [
        (
            "{6D809377-6AF0-444B-8957-A3773F02200E}",
            env_or("ProgramW6432", &env_or("ProgramFiles", "C:\\Program Files")),
        ),
        (
            "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}",
            env_or("ProgramFiles(x86)", "C:\\Program Files (x86)"),
        ),
        (
            "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}",
            format!("{}\\System32", env_or("WINDIR", "C:\\Windows")),
        ),
        (
            "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}",
            format!("{}\\SysWOW64", env_or("WINDIR", "C:\\Windows")),
        ),
        (
            "{F38BF404-1D43-42F2-9305-67DE0B28FC23}",
            env_or("WINDIR", "C:\\Windows"),
        ),
        (
            "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}",
            env_or("LOCALAPPDATA", ""),
        ),
        (
            "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}",
            env_or("APPDATA", ""),
        ),
        (
            "{62AB5D82-FDC1-4DC3-A9DD-070D1D495D97}",
            env_or("ProgramData", "C:\\ProgramData"),
        ),
        (
            "{724EF170-A42D-4FEF-9F26-B60E846FBA4F}",
            format!(
                "{}\\Microsoft\\Windows\\Start Menu\\Programs\\Administrative Tools",
                env_or("ProgramData", "C:\\ProgramData")
            ),
        ),
    ];
    let upper = trimmed.to_ascii_uppercase();
    for (guid, target) in mappings {
        if let Some(rest) = upper.strip_prefix(guid) {
            let suffix = &trimmed[trimmed.len() - rest.len()..];
            return format!("{}{}", target.trim_end_matches('\\'), suffix);
        }
    }
    trimmed.to_string()
}

fn is_ignored_tray_exe(path: &str) -> bool {
    let fname = std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        fname.as_str(),
        "" | "explorer.exe"
            | "sihost.exe"
            | "searchhost.exe"
            | "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "systemsettings.exe"
            | "lockapp.exe"
            | "applicationframehost.exe"
            | "runtimebroker.exe"
            | "svchost.exe"
            | "rundll32.exe"
            | "dllhost.exe"
    )
}

unsafe fn reg_read_string(
    hkey: windows::Win32::System::Registry::HKEY,
    name: PCWSTR,
) -> Option<String> {
    use windows::Win32::System::Registry::RegQueryValueExW;
    let mut byte_len = 0u32;
    if unsafe { RegQueryValueExW(hkey, name, None, None, None, Some(&mut byte_len)) }.is_err()
        || !(2..=8192).contains(&byte_len)
    {
        return None;
    }
    let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    let mut actual_len = (buf.len() * 2) as u32;
    if unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual_len),
        )
    }
    .is_err()
    {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

unsafe fn reg_read_dword(
    hkey: windows::Win32::System::Registry::HKEY,
    name: PCWSTR,
) -> Option<u32> {
    use windows::Win32::System::Registry::RegQueryValueExW;
    let mut val = 0u32;
    let mut len = std::mem::size_of::<u32>() as u32;
    if unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            None,
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut len),
        )
    }
    .is_ok()
    {
        Some(val)
    } else {
        None
    }
}

unsafe fn reg_read_binary(
    hkey: windows::Win32::System::Registry::HKEY,
    name: PCWSTR,
) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::RegQueryValueExW;
    let mut byte_len = 0u32;
    if unsafe { RegQueryValueExW(hkey, name, None, None, None, Some(&mut byte_len)) }.is_err()
        || !(16..=512 * 1024).contains(&byte_len)
    {
        return None;
    }
    let mut buf = vec![0u8; byte_len as usize];
    let mut actual_len = byte_len;
    if unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut actual_len),
        )
    }
    .is_err()
    {
        return None;
    }
    buf.truncate(actual_len as usize);
    Some(buf)
}

/// Decodes a Windows 11 `NotifyIconSettings\*\IconSnapshot` PNG blob into a premultiplied
/// `0xAARRGGBB` `IconBitmap` matching `Canvas::blit_icon_bilinear`.
fn decode_png_to_icon_bitmap(bytes: &[u8]) -> Option<IconBitmap> {
    let pixmap = tiny_skia::Pixmap::decode_png(bytes).ok()?;
    let w = pixmap.width();
    let h = pixmap.height();
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let pixels: Vec<u32> = pixmap
        .pixels()
        .iter()
        .map(|px| {
            ((px.alpha() as u32) << 24)
                | ((px.red() as u32) << 16)
                | ((px.green() as u32) << 8)
                | (px.blue() as u32)
        })
        .collect();
    Some(IconBitmap {
        width: w,
        height: h,
        pixels,
    })
}

/// Returns the lowercased exe filename set of all currently running processes.
fn running_process_names() -> std::collections::HashSet<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut names = std::collections::HashSet::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return names;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                if end > 0 {
                    names.insert(
                        String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase(),
                    );
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    names
}

/// Reads the user's live Windows 11 system tray apps from `HKCU\Control Panel\NotifyIconSettings`:
/// includes every tray app that is currently running (whether shown directly on the taskbar or
/// inside the default `^` hidden-icons tray), plus promoted icons, with native icons.
fn load_windows_tray_apps(
    icon_cache: &mut HashMap<String, IconBitmap>,
    custom_apps: &[CustomTrayApp],
    entries: &[DockEntry],
) -> Vec<CustomTrayApp> {
    use windows::core::PWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    let mut found: Vec<(bool, String, String, Option<IconBitmap>)> = Vec::new();
    let mut seen_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let running = running_process_names();

    for a in custom_apps {
        seen_paths.insert(a.path.to_ascii_lowercase());
    }
    let _ = entries;

    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\NotifyIconSettings"),
            0,
            KEY_READ,
            &mut root,
        )
        .is_err()
        {
            return Vec::new();
        }

        let mut idx = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let status = RegEnumKeyExW(
                root,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            );
            idx += 1;
            if status.is_err() || idx > 512 {
                break;
            }
            let mut sub_wide = name_buf[..name_len as usize].to_vec();
            sub_wide.push(0);
            let mut subkey = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(sub_wide.as_ptr()), 0, KEY_READ, &mut subkey).is_err() {
                continue;
            }
            let raw_exe = reg_read_string(subkey, w!("ExecutablePath"));
            let tooltip = reg_read_string(subkey, w!("InitialTooltip"));
            let promoted = reg_read_dword(subkey, w!("IsPromoted")).unwrap_or(0) != 0;
            let snapshot_png = reg_read_binary(subkey, w!("IconSnapshot"));
            let _ = RegCloseKey(subkey);

            let Some(raw_exe) = raw_exe else {
                continue;
            };
            let exe = expand_known_folder_path(&raw_exe);
            if is_ignored_tray_exe(&exe) {
                continue;
            }
            let fname_lower = std::path::Path::new(&exe)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let snapshot = snapshot_png.as_deref().and_then(decode_png_to_icon_bitmap);
            if let Some(ref bmp) = snapshot {
                if !fname_lower.is_empty() {
                    icon_cache.insert(format!("tray-snap:{fname_lower}"), bmp.clone());
                }
            }
            let is_running = !fname_lower.is_empty() && running.contains(&fname_lower);
            // Match Windows 11's actual live tray: promoted apps OR any tray app running right now.
            if !promoted && !is_running {
                continue;
            }
            let key_lower = exe.to_ascii_lowercase();
            if seen_paths.contains(&key_lower) {
                continue;
            }
            // Keep apps even with virtual/UWP paths when Windows provides their IconSnapshot.
            if snapshot.is_none() && !std::path::Path::new(&exe).exists() {
                continue;
            }
            seen_paths.insert(key_lower);
            let label = tooltip
                .map(|t| t.lines().next().unwrap_or("").trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| custom_app_label_from_path(&exe));
            found.push((promoted, label, exe, snapshot));
        }

        let _ = RegCloseKey(root);
    }

    // Promoted apps first, then remaining live Windows 11 tray apps alphabetically.
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()))
    });
    found.truncate(24);

    found
        .into_iter()
        .enumerate()
        .map(|(i, (_promoted, label, path, snapshot))| {
            let cache_key = format!("win-tray:{}", path.to_ascii_lowercase());
            // Prefer exact Windows 11 tray IconSnapshot PNG so dynamic/custom/non-.ico tray apps
            // match the default system tray instead of showing generic white-window icons.
            let icon = if let Some(snap) = snapshot {
                icon_cache.insert(cache_key, snap.clone());
                Some(snap)
            } else {
                icon_cache.get(&cache_key).cloned().or_else(|| {
                    let bmp = extract_icon_for_path(&path);
                    if let Some(ref b) = bmp {
                        icon_cache.insert(cache_key.clone(), b.clone());
                    }
                    bmp
                })
            };
            CustomTrayApp {
                id: WINDOWS_TRAY_ID_BASE + i as u64,
                label,
                path,
                icon,
            }
        })
        .collect()
}

fn refresh_windows_tray(state: &mut AppState) {
    state.windows_tray_apps = load_windows_tray_apps(
        &mut state.icon_cache,
        &state.custom_tray_apps,
        &state.entries,
    );
    // Also apply exact Windows 11 tray IconSnapshot PNGs to any matching custom tray apps.
    for custom in &mut state.custom_tray_apps {
        let fname = std::path::Path::new(&custom.path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !fname.is_empty() {
            if let Some(snap) = state.icon_cache.get(&format!("tray-snap:{fname}")) {
                custom.icon = Some(snap.clone());
            }
        }
    }
    state.windows_tray_synced_at = Some(std::time::Instant::now());
}

/// Sends `WM_CLOSE` to all top-level windows belonging to `exe_path`.
fn close_windows_for_exe(exe_path: &str) {
    use windows::Win32::Foundation::BOOL;
    struct CloseCtx {
        target_lower: String,
    }
    unsafe extern "system" fn enum_close(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &*(lparam.0 as *const CloseCtx);
        if let Some(p) = process_exe_path(hwnd) {
            if p.eq_ignore_ascii_case(&ctx.target_lower) {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        BOOL(1)
    }
    let ctx = CloseCtx {
        target_lower: exe_path.to_ascii_lowercase(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_close), LPARAM(&ctx as *const CloseCtx as isize));
    }
}

/// Maps Windows 11 system tray helper executables to the exact Settings/app UI they open when clicked.
fn special_tray_uri_for_exe(exe_path: &str) -> Option<&'static str> {
    let fname = std::path::Path::new(exe_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match fname.as_str() {
        "securityhealthsystray.exe" | "securityhealthhost.exe" => Some("windowsdefender:"),
        "monotificationux.exe" | "musnotificationux.exe" | "musnotification.exe" => {
            Some("ms-settings:windowsupdate")
        }
        "fsquirt.exe" | "bthudtask.exe" => Some("ms-settings:bluetooth"),
        "copilot.exe" | "m365copilot.exe" => Some("ms-copilot:"),
        "sndvol.exe" | "audioendpointbuilder.exe" => Some("ms-settings:sound"),
        "igfxtray.exe" | "igfxem.exe" => Some("ms-settings:display"),
        "settingsynchost.exe" => Some("ms-settings:sync"),
        "systemsettings.exe" => Some("ms-settings:"),
        _ => None,
    }
}

/// Finds and brings forward an existing top-level window for `exe_path` (matching full path or filename).
fn focus_window_for_exe(exe_path: &str) -> bool {
    use windows::Win32::Foundation::BOOL;
    struct FocusCtx {
        target_path: String,
        target_name: String,
        found_visible: Option<HWND>,
        found_any: Option<HWND>,
    }
    unsafe extern "system" fn enum_focus(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FocusCtx);
        let Some(p) = process_exe_path(hwnd) else {
            return BOOL(1);
        };
        let p_lower = p.to_ascii_lowercase();
        let name_matches = !ctx.target_name.is_empty()
            && std::path::Path::new(&p_lower)
                .file_name()
                .and_then(|s| s.to_str())
                == Some(ctx.target_name.as_str());
        if p_lower != ctx.target_path && !name_matches {
            return BOOL(1);
        }
        let title = window_title(hwnd);
        if title.is_empty() {
            return BOOL(1);
        }
        if IsWindowVisible(hwnd).as_bool() {
            ctx.found_visible = Some(hwnd);
            return BOOL(0);
        }
        if ctx.found_any.is_none() {
            ctx.found_any = Some(hwnd);
        }
        BOOL(1)
    }

    let target_path = exe_path.to_ascii_lowercase();
    let target_name = std::path::Path::new(&target_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let mut ctx = FocusCtx {
        target_path,
        target_name,
        found_visible: None,
        found_any: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_focus), LPARAM(&mut ctx as *mut FocusCtx as isize));
        if let Some(target) = ctx.found_visible.or(ctx.found_any) {
            let _ = ShowWindow(target, SW_RESTORE);
            let _ = SetForegroundWindow(target);
            return true;
        }
    }
    false
}

/// Opens or restores a Windows 11 tray app reliably:
/// 1) Known system tray helpers -> their exact Windows 11 URI (`windowsdefender:`, `ms-settings:*`, etc.)
/// 2) Already-running app -> restore & focus its existing window
/// 3) Executable on disk -> launch via `ShellExecuteW`
/// 4) Fallback -> open the native Windows 11 tray overflow popup so nothing is ever a dead click.
fn open_or_focus_tray_app(exe_path: &str, overflow_anchor: (i32, i32)) {
    unsafe {
        if let Some(uri) = special_tray_uri_for_exe(exe_path) {
            let wuri = wide_null(uri);
            let res = ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wuri.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_RESTORE,
            );
            if res.0 as isize > 32 {
                return;
            }
        }
    }
    if focus_window_for_exe(exe_path) {
        return;
    }
    if std::path::Path::new(exe_path).exists() {
        let wpath = wide_null(exe_path);
        let res = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wpath.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_RESTORE,
            )
        };
        if res.0 as isize > 32 {
            return;
        }
    }
    toggle_system_tray_overflow(overflow_anchor.0, overflow_anchor.1);
}

fn add_custom_tray_app(state: &mut AppState, path: String) {
    let p = path.trim();
    if p.is_empty()
        || state
            .custom_tray_apps
            .iter()
            .any(|a| a.path.eq_ignore_ascii_case(p))
    {
        return;
    }
    let cache_key = format!("custom-tray:{}", p.to_lowercase());
    let icon = state.icon_cache.get(&cache_key).cloned().or_else(|| {
        let bmp = extract_icon_for_path(p);
        if let Some(ref b) = bmp {
            state.icon_cache.insert(cache_key.clone(), b.clone());
        }
        bmp
    });
    let next_id = state
        .custom_tray_apps
        .iter()
        .map(|a| a.id)
        .max()
        .map(|m| m + 1)
        .unwrap_or(CUSTOM_TRAY_ID_BASE);
    state.custom_tray_apps.push(CustomTrayApp {
        id: next_id,
        label: custom_app_label_from_path(p),
        path: p.to_string(),
        icon,
    });
    save_custom_tray_apps(&state.custom_tray_apps);
    state.tray_popup_open = true;
    state.force_redraw = true;
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: HWND,
    h_instance: HINSTANCE,
    lpstr_filter: PCWSTR,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: PCWSTR,
    lpstr_title: PCWSTR,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: PCWSTR,
    l_cust_data: LPARAM,
    lpfn_hook: *const c_void,
    lp_template_name: PCWSTR,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
}

/// Open the native Windows File Explorer picker to choose an `.exe`, `.lnk`, or script to add
/// to the Muelle tray icon grid. Must be called strictly outside the `STATE` mutex lock.
fn pick_app_from_file_explorer(owner: HWND) -> Option<String> {
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    let filter: Vec<u16> =
        "Apps & Shortcuts (*.exe;*.lnk;*.bat;*.cmd;*.msc)\0*.exe;*.lnk;*.bat;*.cmd;*.msc\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
    let title = wide_null("Add App to Tray");
    let mut file_buf = vec![0u16; 1024];

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner,
        h_instance: HINSTANCE::default(),
        lpstr_filter: PCWSTR(filter.as_ptr()),
        lpstr_custom_filter: std::ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: std::ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: PCWSTR::null(),
        lpstr_title: PCWSTR(title.as_ptr()),
        flags: OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: PCWSTR::null(),
        l_cust_data: LPARAM(0),
        lpfn_hook: std::ptr::null(),
        lp_template_name: PCWSTR::null(),
        pv_reserved: std::ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    unsafe {
        if GetOpenFileNameW(&mut ofn) != 0 {
            let len = file_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(file_buf.len());
            if len > 0 {
                return Some(String::from_utf16_lossy(&file_buf[..len]));
            }
        }
    }
    None
}

fn read_system_light_mode() -> bool {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
    };
    unsafe {
        let mut hkey = Default::default();
        let subkey = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut val = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!("SystemUsesLightTheme"),
            None,
            None,
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && val != 0
    }
}

#[repr(C)]
struct ShQueryRbInfo {
    cb_size: u32,
    size: i64,
    num_items: i64,
}

#[link(name = "shell32")]
extern "system" {
    fn SHQueryRecycleBinW(psz_root_path: PCWSTR, p_sh_query_rb_info: *mut ShQueryRbInfo) -> i32;
    fn SHEmptyRecycleBinW(hwnd: HWND, psz_root_path: PCWSTR, dw_flags: u32) -> i32;
}

fn is_recycle_bin_empty() -> bool {
    let mut info = ShQueryRbInfo {
        cb_size: std::mem::size_of::<ShQueryRbInfo>() as u32,
        size: 0,
        num_items: 0,
    };
    unsafe {
        if SHQueryRecycleBinW(PCWSTR::null(), &mut info) == 0 {
            info.num_items <= 0
        } else {
            true
        }
    }
}

fn empty_recycle_bin(hwnd: HWND) {
    unsafe {
        let _ = SHEmptyRecycleBinW(hwnd, PCWSTR::null(), 0);
    }
}

/// For Muelle Intelligent Auto-Hide: returns `true` when the active foreground window
/// overlaps the bottom dock band (ignoring desktop windows `Progman`/`WorkerW` and self).
fn is_foreground_overlapping_dock(self_hwnd: HWND, screen_h: i32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null()
            || fg == self_hwnd
            || !IsWindowVisible(fg).as_bool()
            || IsIconic(fg).as_bool()
        {
            return false;
        }
        if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            if fg == progman {
                return false;
            }
        }
        if let Ok(worker) = FindWindowW(w!("WorkerW"), PCWSTR::null()) {
            if fg == worker {
                return false;
            }
        }
        let title = window_title(fg);
        if title == "Program Manager" || title.is_empty() {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        let dock_top = screen_h - (PILL_BOTTOM_MARGIN + PILL_HEIGHT) as i32;
        r.bottom > dock_top
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn send_win_key_combo(key: Option<VIRTUAL_KEY>) {
    let mut inputs: Vec<INPUT> = Vec::new();
    let push_key = |vec: &mut Vec<INPUT>, vk: VIRTUAL_KEY, up: bool| {
        vec.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    };

    push_key(&mut inputs, VK_LWIN, false);
    if let Some(k) = key {
        push_key(&mut inputs, k, false);
        push_key(&mut inputs, k, true);
    }
    push_key(&mut inputs, VK_LWIN, true);

    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

static ORIGINAL_TASKBAR_STATE: OnceLock<usize> = OnceLock::new();
static ORIGINAL_WORK_AREA: OnceLock<(i32, i32, i32, i32)> = OnceLock::new();
static ORIGINAL_TASKBAR_RECT: OnceLock<(i32, i32, i32, i32)> = OnceLock::new();

fn set_taskbar_autohide_state(state: usize) {
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_SETSTATE, APPBARDATA};
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                lParam: LPARAM(state as isize),
                ..Default::default()
            };
            let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
        }
    }
}

fn save_original_taskbar_state() {
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, APPBARDATA};
    let _ = ORIGINAL_TASKBAR_STATE.get_or_init(|| unsafe {
        if let Ok(hwnd) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                ..Default::default()
            };
            SHAppBarMessage(ABM_GETSTATE, &mut abd)
        } else {
            0
        }
    });
}

fn save_original_taskbar_rect() {
    let _ = ORIGINAL_TASKBAR_RECT.get_or_init(|| unsafe {
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        if let Ok(hwnd) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok()
                && r.right > r.left
                && r.bottom > r.top
                && r.top < sh
                && r.bottom > 0
            {
                return (r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
        }
        (0, (sh - 48).max(0), sw, 48)
    });
}

fn save_original_work_area() {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let _ = ORIGINAL_WORK_AREA.get_or_init(|| unsafe {
        let mut rect = RECT::default();
        let ok = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        if ok && rect.right > rect.left && rect.bottom > rect.top {
            (rect.left, rect.top, rect.right, rect.bottom)
        } else {
            let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
            let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
            (0, 0, sw, sh)
        }
    });
}

fn set_work_area(left: i32, top: i32, right: i32, bottom: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPI_SETWORKAREA,
    };
    unsafe {
        let mut rect = RECT {
            left,
            top,
            right,
            bottom,
        };
        let _ = SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&mut rect as *mut _ as *mut c_void),
            SPIF_SENDCHANGE,
        );
    }
}

fn expand_work_area_to_full_screen() {
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        set_work_area(0, 0, sw, sh);
    }
}

/// Wait briefly at login/startup so Explorer finishes initializing `Progman` (desktop wallpaper)
/// and `Shell_TrayWnd` before Taskbar RS hides the native taskbar.
fn wait_for_shell_ready() {
    for _ in 0..20 {
        unsafe {
            let progman = FindWindowW(w!("Progman"), PCWSTR::null());
            let tray = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null());
            if progman.is_ok() && tray.is_ok() {
                return;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Ensure Windows 11's desktop host (`Progman` / wallpaper) stays visible and isn't stuck hidden.
fn ensure_desktop_wallpaper_visible() {
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            if !IsWindowVisible(progman).as_bool() {
                let _ = ShowWindow(progman, SW_SHOW);
            }
        }
    }
}

/// Read the current Windows wallpaper path and re-apply it so a blanked/black home screen
/// immediately reloads its wallpaper and desktop surface.
fn refresh_desktop_wallpaper() {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER,
        SPI_SETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    ensure_desktop_wallpaper_visible();
    unsafe {
        let mut buf = [0u16; 1024];
        let got = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        if got {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if len > 0 {
                let _ = SystemParametersInfoW(
                    SPI_SETDESKWALLPAPER,
                    0,
                    Some(buf.as_ptr() as *mut c_void),
                    SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
                );
            }
        }
    }
}

fn move_native_taskbar_offscreen(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_BOTTOM, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOSIZE,
    };
    unsafe {
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        let _ = SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            sh + 240,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_HIDEWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn restore_native_taskbar_rect(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    };
    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
    let (x, y, w, h) =
        ORIGINAL_TASKBAR_RECT
            .get()
            .copied()
            .unwrap_or((0, (sh - 48).max(0), sw, 48));
    unsafe {
        let _ = SetWindowPos(hwnd, HWND_TOP, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

fn set_native_taskbar_visible(visible: bool) {
    save_original_taskbar_state();
    save_original_taskbar_rect();
    save_original_work_area();
    if !visible {
        // ABS_AUTOHIDE (1) tells Windows NOT to reserve the bottom 48px AppBar strip,
        // so maximized Chrome and all apps expand 100% full-screen edge-to-edge.
        set_taskbar_autohide_state(1);
    }
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            if let Ok(hwnd) = FindWindowW(class, PCWSTR::null()) {
                if visible {
                    if class == w!("Shell_TrayWnd") {
                        restore_native_taskbar_rect(hwnd);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                } else {
                    move_native_taskbar_offscreen(hwnd);
                }
            }
        }
    }
    if visible {
        if let Some(&orig) = ORIGINAL_TASKBAR_STATE.get() {
            set_taskbar_autohide_state(orig);
        }
        if let Some(&(l, t, r, b)) = ORIGINAL_WORK_AREA.get() {
            if r > l && b > t {
                set_work_area(l, t, r, b);
            }
        }
        ensure_desktop_wallpaper_visible();
    } else {
        expand_work_area_to_full_screen();
        ensure_desktop_wallpaper_visible();
    }
}

/// Toggle the Windows 11 System Tray Overflow (`^` hidden icons popup) right above the tray pill.
/// Falls back to `Win+B` if the overflow window hasn't been created by Explorer yet.
fn toggle_system_tray_overflow(anchor_screen_x: i32, anchor_screen_y: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOSIZE, SWP_SHOWWINDOW,
    };
    unsafe {
        let classes = [
            w!("TopLevelWindowForOverflowXamlIsland"),
            w!("NotifyIconOverflowWindow"),
        ];
        for class in classes {
            if let Ok(ov) = FindWindowW(class, PCWSTR::null()) {
                let mut r = RECT::default();
                let has_rect = GetWindowRect(ov, &mut r).is_ok();
                let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
                let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
                let on_screen =
                    has_rect && r.bottom > 0 && r.top < sh && r.right > 0 && r.left < sw;
                if IsWindowVisible(ov).as_bool() && on_screen {
                    let _ = ShowWindow(ov, SW_HIDE);
                    return;
                }
                let (ow, oh) = if has_rect && r.right > r.left && r.bottom > r.top {
                    ((r.right - r.left).max(100), (r.bottom - r.top).max(60))
                } else {
                    (220, 140)
                };
                let x = (anchor_screen_x - ow / 2).clamp(8, (sw - ow - 8).max(8));
                let y = (anchor_screen_y - oh - 10).clamp(8, (sh - oh - 8).max(8));
                let _ = SetWindowPos(ov, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
                let _ = ShowWindow(ov, SW_SHOW);
                let _ = SetForegroundWindow(ov);
                return;
            }
        }
    }
    // Fallback: ask Windows to focus the notification area (`Win + B`).
    send_win_key_combo(Some(VIRTUAL_KEY(0x42)));
}

/// Fast guard: if Explorer ever tries to re-show the Windows 11 taskbar while Taskbar RS
/// owns the screen, hide and push it off-screen immediately before it can pop up.
fn ensure_native_taskbar_hidden() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            if IsWindowVisible(hwnd).as_bool() {
                set_taskbar_autohide_state(1);
                move_native_taskbar_offscreen(hwnd);
                expand_work_area_to_full_screen();
            }
        }
        if let Ok(hwnd) = FindWindowW(w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
            if IsWindowVisible(hwnd).as_bool() {
                move_native_taskbar_offscreen(hwnd);
            }
        }
    }
}

struct TaskbarRestorer;
impl Drop for TaskbarRestorer {
    fn drop(&mut self) {
        set_native_taskbar_visible(true);
    }
}

fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let written = GetWindowTextW(hwnd, &mut buf);
        if written <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..written as usize])
    }
}

fn process_exe_path(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; MAX_PATH as usize * 2];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

fn hicon_to_bitmap(hicon: HICON) -> Option<IconBitmap> {
    if hicon.0.is_null() {
        return None;
    }
    unsafe {
        let mut info = Default::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let mut bmp = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(info.hbmColor.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut c_void),
        );
        let result = if got > 0
            && bmp.bmWidth > 0
            && bmp.bmHeight > 0
            && bmp.bmWidth <= 512
            && bmp.bmHeight <= 512
        {
            let w = bmp.bmWidth;
            let h = bmp.bmHeight;
            let hdc = CreateCompatibleDC(None);
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u32; (w as usize) * (h as usize)];
            let lines = GetDIBits(
                hdc,
                info.hbmColor,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bi,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(hdc);

            if lines > 0 {
                // Ensure alpha channel isn't all zero (legacy icons).
                let has_alpha = pixels.iter().any(|&p| (p >> 24) != 0);
                if has_alpha {
                    // Premultiply RGB by alpha for UpdateLayeredWindow.
                    for p in &mut pixels {
                        let a = ((*p >> 24) & 0xFF) as f32 / 255.0;
                        let r = (((*p >> 16) & 0xFF) as f32 * a) as u32;
                        let g = (((*p >> 8) & 0xFF) as f32 * a) as u32;
                        let b = ((*p & 0xFF) as f32 * a) as u32;
                        *p = (*p & 0xFF00_0000) | (r << 16) | (g << 8) | b;
                    }
                } else {
                    for p in &mut pixels {
                        *p |= 0xFF00_0000;
                    }
                }
                Some(IconBitmap {
                    width: w as u32,
                    height: h as u32,
                    pixels,
                })
            } else {
                None
            }
        } else {
            None
        };

        if !info.hbmColor.0.is_null() {
            let _ = DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.0.is_null() {
            let _ = DeleteObject(info.hbmMask);
        }
        result
    }
}

fn hbitmap_to_bitmap(hbm: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<IconBitmap> {
    if hbm.0.is_null() {
        return None;
    }
    unsafe {
        let mut bmp = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(hbm.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut c_void),
        );
        if got <= 0
            || bmp.bmWidth <= 0
            || bmp.bmHeight <= 0
            || bmp.bmWidth > 512
            || bmp.bmHeight > 512
        {
            return None;
        }
        let w = bmp.bmWidth;
        let h = bmp.bmHeight;
        let hdc = CreateCompatibleDC(None);
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u32; (w as usize) * (h as usize)];
        let lines = GetDIBits(
            hdc,
            hbm,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        if lines <= 0 {
            return None;
        }
        let has_alpha = pixels.iter().any(|&p| (p >> 24) != 0);
        if has_alpha {
            for p in &mut pixels {
                let a = ((*p >> 24) & 0xFF) as f32 / 255.0;
                let r = (((*p >> 16) & 0xFF) as f32 * a) as u32;
                let g = (((*p >> 8) & 0xFF) as f32 * a) as u32;
                let b = ((*p & 0xFF) as f32 * a) as u32;
                *p = (*p & 0xFF00_0000) | (r << 16) | (g << 8) | b;
            }
        } else {
            for p in &mut pixels {
                *p |= 0xFF00_0000;
            }
        }
        Some(IconBitmap {
            width: w as u32,
            height: h as u32,
            pixels,
        })
    }
}

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> i32;
}

/// Capture a live snapshot of an open window's active page content using `PrintWindow`
/// (`PW_RENDERFULLCONTENT = 2`) and downscale cleanly via `HALFTONE` `StretchBlt`.
fn capture_window_preview(hwnd: HWND, max_w: i32, max_h: i32) -> Option<IconBitmap> {
    unsafe {
        if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool()
        {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let src_w = rect.right - rect.left;
        let src_h = rect.bottom - rect.top;
        if src_w < 60 || src_h < 60 {
            return None;
        }

        // Preserve window aspect ratio inside (max_w x max_h).
        let scale = (max_w as f32 / src_w as f32).min(max_h as f32 / src_h as f32);
        let dst_w = (src_w as f32 * scale).round().clamp(32.0, max_w as f32) as i32;
        let dst_h = (src_h as f32 * scale).round().clamp(24.0, max_h as f32) as i32;

        let hdc_screen = GetDC(None);
        if hdc_screen.0.is_null() {
            return None;
        }
        let hdc_src = CreateCompatibleDC(hdc_screen);
        let bmp_src = CreateCompatibleBitmap(hdc_screen, src_w, src_h);
        if hdc_src.0.is_null() || bmp_src.0.is_null() {
            if !bmp_src.0.is_null() {
                let _ = DeleteObject(bmp_src);
            }
            if !hdc_src.0.is_null() {
                let _ = DeleteDC(hdc_src);
            }
            let _ = ReleaseDC(None, hdc_screen);
            return None;
        }
        let old_src = SelectObject(hdc_src, bmp_src);
        let mut ok = PrintWindow(hwnd, hdc_src, 2 /* PW_RENDERFULLCONTENT */) != 0;
        if !ok {
            ok = PrintWindow(hwnd, hdc_src, 0) != 0;
        }

        let result = if ok {
            let hdc_dst = CreateCompatibleDC(hdc_screen);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dst_w,
                    biHeight: -dst_h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(hdc_dst, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
            let bmp = if let Some(dib_hbm) = dib {
                if !bits.is_null() {
                    let old_dst = SelectObject(hdc_dst, dib_hbm);
                    let _ = SetStretchBltMode(hdc_dst, HALFTONE);
                    let _ = StretchBlt(
                        hdc_dst, 0, 0, dst_w, dst_h, hdc_src, 0, 0, src_w, src_h, SRCCOPY,
                    );
                    let pixel_count = (dst_w > 0 && dst_h > 0)
                        .then(|| (dst_w as usize).checked_mul(dst_h as usize))
                        .flatten()
                        .unwrap_or(0);
                    let mut pixels = if pixel_count > 0 {
                        std::slice::from_raw_parts(bits as *const u32, pixel_count).to_vec()
                    } else {
                        Vec::new()
                    };
                    let _ = SelectObject(hdc_dst, old_dst);
                    let _ = DeleteObject(dib_hbm);
                    let non_black = pixels.iter().any(|&p| (p & 0x00FF_FFFF) != 0);
                    if non_black {
                        for p in &mut pixels {
                            *p |= 0xFF00_0000;
                        }
                        Some(IconBitmap {
                            width: dst_w as u32,
                            height: dst_h as u32,
                            pixels,
                        })
                    } else {
                        None
                    }
                } else {
                    let _ = DeleteObject(dib_hbm);
                    None
                }
            } else {
                None
            };
            let _ = DeleteDC(hdc_dst);
            bmp
        } else {
            None
        };

        let _ = SelectObject(hdc_src, old_src);
        let _ = DeleteObject(bmp_src);
        let _ = DeleteDC(hdc_src);
        let _ = ReleaseDC(None, hdc_screen);
        result
    }
}

fn extract_icon_for_path(path: &str) -> Option<IconBitmap> {
    let wpath = wide_null(path);
    unsafe {
        // Primary: IShellItemImageFactory returns exact high-res Windows 11 icons
        // (including UWP/Store apps via shell:AppsFolder\...).
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
            SIIGBF_ICONONLY,
        };
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Ok(factory) = SHCreateItemFromParsingName::<PCWSTR, _, IShellItemImageFactory>(
            PCWSTR(wpath.as_ptr()),
            None,
        ) {
            if let Ok(hbm) = factory.GetImage(
                SIZE { cx: 64, cy: 64 },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            ) {
                let bmp = hbitmap_to_bitmap(hbm);
                let _ = DeleteObject(hbm);
                if bmp.is_some() {
                    return bmp;
                }
            }
        }

        // Fallback: legacy SHGetFileInfoW.
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wpath.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res != 0 && !shfi.hIcon.0.is_null() {
            let bmp = hicon_to_bitmap(shfi.hIcon);
            let _ = DestroyIcon(shfi.hIcon);
            return bmp;
        }
    }
    None
}

fn extract_icon_for_window(hwnd: HWND, exe_path: Option<&str>) -> Option<IconBitmap> {
    unsafe {
        for kind in [ICON_BIG, ICON_SMALL2] {
            let mut result = 0usize;
            let ok = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                40,
                Some(&mut result),
            );
            if ok.0 != 0 && result != 0 {
                if let Some(bmp) = hicon_to_bitmap(HICON(result as *mut c_void)) {
                    return Some(bmp);
                }
            }
        }

        for idx in [GCLP_HICON, GCLP_HICONSM] {
            let ptr = GetClassLongPtrW(hwnd, idx);
            if ptr != 0 {
                if let Some(bmp) = hicon_to_bitmap(HICON(ptr as *mut c_void)) {
                    return Some(bmp);
                }
            }
        }
    }

    exe_path.and_then(extract_icon_for_path)
}

fn is_app_window(hwnd: HWND, self_hwnd: HWND) -> bool {
    unsafe {
        if hwnd == self_hwnd || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & 0x0000_0080) != 0 {
            // WS_EX_TOOLWINDOW
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        let title = window_title(hwnd);
        if title.is_empty() {
            return false;
        }
        if title == "Program Manager"
            || title == "PopupHost"
            || (title == "Settings" && (rect.right - rect.left) == 0)
        {
            return false;
        }
        true
    }
}

struct EnumData {
    self_hwnd: HWND,
    windows: Vec<HWND>,
}

extern "system" fn enum_windows_proc(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    unsafe {
        let data = &mut *(lparam.0 as *mut EnumData);
        if is_app_window(hwnd, data.self_hwnd) {
            data.windows.push(hwnd);
        }
        true.into()
    }
}

fn build_pinned_cache(icon_cache: &mut HashMap<String, IconBitmap>) -> Vec<CachedPinned> {
    let mut pinned: Vec<CachedPinned> = Vec::new();
    let mut seen_keys: Vec<String> = Vec::new();

    if let Ok(appdata) = std::env::var("APPDATA") {
        let pinned_dir = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar");
        if let Ok(read_dir) = std::fs::read_dir(pinned_dir) {
            let mut lnk_paths: Vec<PathBuf> = read_dir
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        == Some(true)
                })
                .collect();
            lnk_paths.sort_by(|a, b| {
                a.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(
                        &b.file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_lowercase(),
                    )
            });

            let mut next_id = 10u64;
            for path in lnk_paths {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("App")
                    .to_string();
                let lower_name = name.to_lowercase();
                let path_str = path.to_string_lossy().to_string();
                let cache_key = format!("lnk:{}", path_str.to_lowercase());
                let icon = if let Some(cached) = icon_cache.get(&cache_key) {
                    Some(cached.clone())
                } else {
                    let loaded = extract_icon_for_path(&path_str);
                    if let Some(ref bmp) = loaded {
                        icon_cache.insert(cache_key.clone(), bmp.clone());
                    }
                    loaded
                };
                seen_keys.push(lower_name);
                pinned.push(CachedPinned {
                    id: next_id,
                    label: name,
                    path: path_str,
                    icon,
                });
                next_id += 1;
            }
        }
    }

    // Ensure File Explorer is pinned right after Start if not already in User Pinned\TaskBar.
    if !seen_keys.iter().any(|k| k.contains("explorer")) {
        let explorer_path = "C:\\Windows\\explorer.exe";
        let cache_key = "app:file-explorer".to_string();
        let icon = icon_cache.get(&cache_key).cloned().or_else(|| {
            let loaded = extract_icon_for_path(explorer_path);
            if let Some(ref bmp) = loaded {
                icon_cache.insert(cache_key.clone(), bmp.clone());
            }
            loaded
        });
        pinned.insert(
            0,
            CachedPinned {
                id: 2,
                label: "File Explorer".to_string(),
                path: explorer_path.to_string(),
                icon,
            },
        );
    }

    // Ensure Microsoft Store is always pinned if not already in User Pinned\TaskBar.
    if !seen_keys.iter().any(|k| k.contains("store")) {
        let insert_at = pinned.len().min(1);
        let cache_key = "uri:ms-windows-store:".to_string();
        let icon = icon_cache.get(&cache_key).cloned().or_else(|| {
            let loaded =
                extract_icon_for_path("shell:AppsFolder\\Microsoft.WindowsStore_8wekyb3d8bbwe!App");
            if let Some(ref bmp) = loaded {
                icon_cache.insert(cache_key.clone(), bmp.clone());
            }
            loaded
        });
        pinned.insert(
            insert_at,
            CachedPinned {
                id: 3,
                label: "Microsoft Store".to_string(),
                path: "ms-windows-store:".to_string(),
                icon,
            },
        );
    }

    // Ensure Dell Update is always pinned right after Microsoft Store (uses real DellUpdate.exe icon
    // when installed there, otherwise our crisp blue-arrow-and-gear vector icon).
    if !seen_keys
        .iter()
        .any(|k| k.contains("dell update") || k.contains("dellupdate"))
    {
        let dell_uwp_candidates = [
            "shell:AppsFolder\\DellInc.DellUpdate_htrsf667h5kn2!App",
            "shell:AppsFolder\\DellInc.DellUpdateforWindowsUniversal_htrsf667h5kn2!App",
        ];
        let dell_exe_candidates = [
            "C:\\Program Files (x86)\\Dell\\Update\\DellUpdate.exe",
            "C:\\Program Files\\Dell\\Update\\DellUpdate.exe",
            "C:\\Program Files\\Dell\\DellUpdate\\DellUpdate.exe",
        ];
        let existing_exe = dell_exe_candidates
            .iter()
            .find(|p| std::path::Path::new(p).exists())
            .copied();
        let cache_key = "app:dell-update-exe".to_string();
        let icon = if let Some(exe_path) = existing_exe {
            icon_cache.get(&cache_key).cloned().or_else(|| {
                let bmp = extract_icon_for_path(exe_path);
                if let Some(ref b) = bmp {
                    icon_cache.insert(cache_key.clone(), b.clone());
                }
                bmp
            })
        } else {
            None
        };
        let launch_target = existing_exe.unwrap_or(dell_uwp_candidates[0]).to_string();
        let insert_at = pinned.len().min(2);
        pinned.insert(
            insert_at,
            CachedPinned {
                id: 4,
                label: "Dell Update".to_string(),
                path: launch_target,
                icon,
            },
        );
    }

    pinned
}

fn refresh_entries(state: &mut AppState) {
    let fg = unsafe { GetForegroundWindow() };
    let mut enum_data = EnumData {
        self_hwnd: state.overlay_hwnd(),
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut enum_data as *mut _ as isize),
        );
    }

    let cur_pinned_mtime = pinned_taskbar_dir()
        .and_then(|d| std::fs::metadata(d).ok())
        .and_then(|m| m.modified().ok());
    if state.pinned_cache.is_none() || cur_pinned_mtime != state.pinned_dir_mtime {
        let built = build_pinned_cache(&mut state.icon_cache);
        state.pinned_cache = Some(built);
        state.pinned_dir_mtime = cur_pinned_mtime;
    }

    let pinned_len = state.pinned_cache.as_ref().map(|p| p.len()).unwrap_or(0);
    let mut entries: Vec<DockEntry> = Vec::with_capacity(1 + pinned_len + enum_data.windows.len());
    let mut entry_exes: Vec<String> = Vec::with_capacity(1 + pinned_len + enum_data.windows.len());

    entries.push(DockEntry {
        id: 1,
        label: "Start".to_string(),
        action: EntryAction::StartMenu,
        windows: Vec::new(),
        icon: None,
        is_running: false,
        is_active: false,
        hit_rect: (0.0, 0.0, 0.0, 0.0),
    });
    entry_exes.push(String::new());

    if let Some(ref pinned_list) = state.pinned_cache {
        for p in pinned_list {
            entries.push(DockEntry {
                id: p.id,
                label: p.label.clone(),
                action: EntryAction::Shortcut {
                    path: p.path.clone(),
                },
                windows: Vec::new(),
                icon: p.icon.clone(),
                is_running: false,
                is_active: false,
                hit_rect: (0.0, 0.0, 0.0, 0.0),
            });
            entry_exes.push(String::new());
        }
    }

    // Add all running apps (with their exact live HWND icon), calling process_exe_path at most once per window.
    for hwnd in enum_data.windows {
        let win_id = hwnd.0 as usize as u64;
        let title = window_title(hwnd);
        let exe = process_exe_path(hwnd);
        let exe_key = exe.as_deref().unwrap_or(&title).to_lowercase();
        let icon = if let Some(cached) = state.icon_cache.get(&exe_key) {
            Some(cached.clone())
        } else {
            let loaded = extract_icon_for_window(hwnd, exe.as_deref());
            if let Some(ref bmp) = loaded {
                state.icon_cache.insert(exe_key.clone(), bmp.clone());
            }
            loaded
        };

        // Match running window to pinned shortcut safely:
        // Prevent browser tabs (e.g. Chrome tab containing "Dell Update") from hijacking
        // non-browser pinned entries and replacing their icons with a duplicate Chrome icon.
        let lower_title = title.to_lowercase();
        let lower_exe = exe.as_deref().unwrap_or("").to_lowercase();
        let exe_file = lower_exe.rsplit(['\\', '/']).next().unwrap_or(&lower_exe);
        let is_browser_exe = matches!(
            exe_file,
            "chrome.exe" | "msedge.exe" | "firefox.exe" | "brave.exe" | "opera.exe" | "vivaldi.exe"
        );
        if let Some(idx) = entries.iter().position(|e| {
            if !matches!(e.action, EntryAction::Shortcut { .. }) || e.label.is_empty() {
                return false;
            }
            let pl = e.label.to_lowercase();
            let pinned_is_browser = pl.contains("chrome")
                || pl.contains("edge")
                || pl.contains("firefox")
                || pl.contains("brave")
                || pl.contains("opera")
                || pl.contains("vivaldi");
            let exe_matches = !exe_file.is_empty() && lower_exe.contains(&pl);
            let title_matches = (!is_browser_exe || pinned_is_browser)
                && !pl.contains("dell update")
                && lower_title.contains(&pl);
            exe_matches
                || title_matches
                || (pl.contains("dell update") && exe_file.contains("dell"))
        }) {
            let pinned = &mut entries[idx];
            let raw_hwnd = hwnd.0 as isize;
            if !pinned.windows.contains(&raw_hwnd) {
                pinned.windows.push(raw_hwnd);
            }
            pinned.action = EntryAction::Window { hwnd: raw_hwnd };
            pinned.is_running = true;
            pinned.is_active = hwnd == fg;
            let keep_dell_icon = pinned.id == 4 && !exe_file.contains("dell");
            if !keep_dell_icon {
                pinned.label = title;
                if icon.is_some() {
                    pinned.icon = icon;
                }
            }
            entry_exes[idx] = lower_exe;
            continue;
        }

        // Group multiple windows for the same app together so hover previews show all of them.
        let is_uwp_host = lower_exe.ends_with("applicationframehost.exe");
        let dup_idx = entries.iter().enumerate().position(|(i, e)| {
            matches!(e.action, EntryAction::Window { .. })
                && if is_uwp_host {
                    e.label.eq_ignore_ascii_case(&title)
                } else {
                    !lower_exe.is_empty() && entry_exes[i] == lower_exe
                }
        });
        if let Some(i) = dup_idx {
            let raw_hwnd = hwnd.0 as isize;
            if !entries[i].windows.contains(&raw_hwnd) {
                entries[i].windows.push(raw_hwnd);
            }
            if hwnd == fg {
                entries[i].is_active = true;
                entries[i].action = EntryAction::Window { hwnd: raw_hwnd };
                entries[i].label = title;
            }
            continue;
        }

        entries.push(DockEntry {
            id: win_id,
            label: title,
            action: EntryAction::Window {
                hwnd: hwnd.0 as isize,
            },
            windows: vec![hwnd.0 as isize],
            icon,
            is_running: true,
            is_active: hwnd == fg,
            hit_rect: (0.0, 0.0, 0.0, 0.0),
        });
        entry_exes.push(lower_exe);
    }

    // Append live Recycle Bin on the right end of the dock (cached 5s to keep CPU near zero).
    let need_rb_poll = state
        .recycle_bin_cache
        .1
        .map(|t| t.elapsed() >= std::time::Duration::from_secs(5))
        .unwrap_or(true);
    if need_rb_poll {
        let empty = is_recycle_bin_empty();
        state.recycle_bin_cache = (empty, Some(std::time::Instant::now()));
    }
    let rb_empty = state.recycle_bin_cache.0;
    entries.push(DockEntry {
        id: RECYCLE_BIN_ID,
        label: if rb_empty {
            "Recycle Bin (Empty)".to_string()
        } else {
            "Recycle Bin".to_string()
        },
        action: EntryAction::RecycleBin { empty: rb_empty },
        windows: Vec::new(),
        icon: None,
        is_running: false,
        is_active: false,
        hit_rect: (0.0, 0.0, 0.0, 0.0),
    });

    state.entries = entries;
}

fn draw_text_cached(
    hdc: HDC,
    font_raw: isize,
    text: &str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color_rgb: u32,
    flags: u32,
) {
    if font_raw == 0 {
        return;
    }
    unsafe {
        let old = SelectObject(hdc, HFONT(font_raw as *mut c_void));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(color_rgb));
        let mut rect = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let mut wide = wide_null(text);
        let len = wide.len().saturating_sub(1);
        DrawTextW(
            hdc,
            &mut wide[..len],
            &mut rect,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(flags),
        );
        let _ = SelectObject(hdc, old);
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn fix_alpha_rect(
    dst: &mut [u32],
    src: &[u32],
    stride: i32,
    height: i32,
    rx: i32,
    ry: i32,
    rw: i32,
    rh: i32,
) {
    let x0 = rx.max(0);
    let y0 = ry.max(0);
    let x1 = (rx + rw).min(stride);
    let y1 = (ry + rh).min(height);
    let max_len = dst.len().min(src.len());
    for y in y0..y1 {
        let row = (y as usize) * (stride as usize);
        for x in x0..x1 {
            let idx = row + (x as usize);
            if idx < max_len && dst[idx] != src[idx] {
                dst[idx] |= 0xFF00_0000;
            }
        }
    }
}

fn update_frame_timer(state: &mut AppState, want_fast: bool) {
    if state.timer_fast != want_fast {
        state.timer_fast = want_fast;
        let interval = if want_fast {
            TIMER_FAST_MS
        } else {
            TIMER_IDLE_MS
        };
        unsafe {
            let _ = SetTimer(state.overlay_hwnd(), TIMER_FRAME, interval, None);
        }
    }
}

fn render_and_present(state: &mut AppState) {
    let w = state.screen_w.max(1);
    let h = OVERLAY_HEIGHT;

    let mut cursor = POINT::default();
    let _ = unsafe { GetCursorPos(&mut cursor) };
    if state.native_taskbar_hidden && cursor.y >= state.screen_h - 40 {
        ensure_native_taskbar_hidden();
    }
    let local_x = cursor.x as f32;
    let local_y = (cursor.y - (state.screen_h - h)) as f32;

    let st_now = unsafe { GetLocalTime() };
    let cursor_moved = (cursor.x, cursor.y) != state.last_cursor;
    let minute_changed = st_now.wMinute != state.last_minute;
    let panel_open = crate::windows_panel::is_panel_open();

    // Visibility mode:
    // - AlwaysVisible: always shown.
    // - AutoHide: hidden until cursor touches bottom edge.
    // - Intelligent (Muelle default): shown on desktop / non-overlapping windows, hidden only when
    //   the foreground window overlaps the dock (woken by bottom-edge hover).
    let should_reveal = match state.visibility_mode {
        VisibilityMode::AlwaysVisible => true,
        VisibilityMode::AutoHide => {
            panel_open
                || state.tray_popup_open
                || cursor.y >= state.screen_h - 6
                || (state.dock_revealed
                    && local_y >= (h as f32 - PILL_BOTTOM_MARGIN - PILL_HEIGHT - 28.0))
        }
        VisibilityMode::Intelligent => {
            panel_open
                || state.tray_popup_open
                || cursor.y >= state.screen_h - 6
                || (state.dock_revealed
                    && local_y >= (h as f32 - PILL_BOTTOM_MARGIN - PILL_HEIGHT - 28.0))
                || !is_foreground_overlapping_dock(state.overlay_hwnd(), state.screen_h)
        }
    };
    state.dock_revealed = should_reveal;

    let target_reveal = if should_reveal { 1.0 } else { 0.0 };
    let prev_reveal = state.dock_reveal;
    if (state.dock_reveal - target_reveal).abs() > 0.005 {
        let rate = if should_reveal { 0.28 } else { 0.16 };
        state.dock_reveal += (target_reveal - state.dock_reveal) * rate;
        if (state.dock_reveal - target_reveal).abs() <= 0.005 {
            state.dock_reveal = target_reveal;
        }
    } else {
        state.dock_reveal = target_reveal;
    }
    let reveal_animating = (state.dock_reveal - prev_reveal).abs() > 0.0005;

    let preview_waiting = state.hover_app_id.is_some()
        && state
            .hover_started_at
            .map(|t| t.elapsed() < std::time::Duration::from_secs(2))
            .unwrap_or(false);
    let preview_just_ready = state.hover_app_id.is_some()
        && state.hovered_previews.is_empty()
        && state
            .hover_started_at
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(2))
            .unwrap_or(false);
    let over_preview = !state.hovered_previews.is_empty()
        && state.preview_rects.iter().any(|&(rx, ry, rw, rh, _)| {
            local_x >= rx - 8.0
                && local_x <= rx + rw + 8.0
                && local_y >= ry - 8.0
                && local_y <= ry + rh + 24.0
        });

    let animating = !state.apps_anim.is_idle() || !state.tray_anim.is_idle() || reveal_animating;
    let near_bottom = state.tray_popup_open
        || over_preview
        || local_y >= (h as f32 - PILL_BOTTOM_MARGIN - PILL_HEIGHT - 28.0);
    let shimmer_phase = if state.shimmer_enabled && state.dock_reveal > 0.5 {
        Some((state.shimmer_origin.elapsed().as_secs_f32() % 4.8) / 4.8)
    } else {
        None
    };

    // Adaptive timer: 60 FPS while hovering/animating, ~5 Hz low-power mode when idle/hidden.
    update_frame_timer(
        state,
        animating || preview_waiting || (near_bottom && state.dock_revealed),
    );

    if !state.force_redraw
        && !minute_changed
        && !animating
        && !preview_just_ready
        && shimmer_phase.is_none()
        && (!cursor_moved || !near_bottom)
    {
        state.last_cursor = (cursor.x, cursor.y);
        return;
    }
    state.last_cursor = (cursor.x, cursor.y);
    state.last_minute = st_now.wMinute;
    state.force_redraw = false;

    if state.dock_reveal <= 0.001 && !reveal_animating {
        return;
    }

    state.canvas.resize(w as u32, h as u32);
    state.canvas.clear();

    let pill_bottom = h as f32 - PILL_BOTTOM_MARGIN;
    let pill_top = pill_bottom - PILL_HEIGHT;

    let count = state.entries.len();
    let pad_x = 12.0f32;
    let apps_base_w = (count as f32 * BASE_ITEM_SLOT) + pad_x * 2.0;
    let apps_base_x = (w as f32 - apps_base_w) * 0.5;

    // Update animation items in-place when layout matches to avoid per-frame Vec allocations.
    let same_ids = state.apps_anim.items.len() == count
        && state
            .apps_anim
            .items
            .iter()
            .zip(state.entries.iter())
            .all(|(a, b)| a.id == b.id);
    if same_ids {
        for (i, item) in state.apps_anim.items.iter_mut().enumerate() {
            item.original_anchor = (apps_base_x + pad_x + (i as f32 + 0.5) * BASE_ITEM_SLOT) as f64;
            item.size = BASE_ITEM_SLOT as f64;
        }
    } else {
        let mut new_items = Vec::with_capacity(count);
        for (i, entry) in state.entries.iter().enumerate() {
            let anchor = (apps_base_x + pad_x + (i as f32 + 0.5) * BASE_ITEM_SLOT) as f64;
            let mut item = TaskbarItem::new(
                entry.id,
                ButtonKind::App,
                anchor,
                BASE_ITEM_SLOT as f64,
                true,
            );
            if let Some(prev) = state.apps_anim.items.iter().find(|p| p.id == entry.id) {
                item.wave_scale = prev.wave_scale;
                item.wave_translate_main = prev.wave_translate_main;
            }
            new_items.push(item);
        }
        state.apps_anim.items = new_items;
    }

    let over_apps = local_y >= pill_top - 22.0
        && local_y <= h as f32
        && local_x >= state.apps_pill_rect.0 - 16.0
        && local_x <= state.apps_pill_rect.0 + state.apps_pill_rect.2 + 16.0;
    if over_apps {
        state.apps_anim.on_pointer_moved(local_x as f64);
    } else {
        state.apps_anim.on_pointer_exited();
    }
    state.apps_anim.tick(&state.settings, 16.6, false);

    let expand = state.apps_anim.last_total_expansion as f32;
    let apps_x = apps_base_x - expand * 0.5;
    let apps_w = apps_base_w + expand;
    state.apps_pill_rect = (apps_x, pill_top, apps_w, PILL_HEIGHT);

    // 2. Draw Apps Dock Pill using the active Muelle glass material & optional shimmer sweep.
    let palette = state.current_palette();
    let apps_radius = if palette.lens {
        PILL_HEIGHT * 0.5
    } else {
        18.0
    };
    state.canvas.draw_muelle_glass_pill(
        apps_x,
        pill_top,
        apps_w,
        PILL_HEIGHT,
        apps_radius,
        &palette,
        over_apps,
        shimmer_phase,
    );

    // 3. Draw every app icon with exact Windows 11 native bitmap & macOS lift!
    state.hovered_tooltip = None;
    // Keep existing previews alive while the cursor moves up from the dock icon onto the cards.
    let kept_previews = if over_preview && (!over_apps || state.apps_anim.closest_index.is_none()) {
        std::mem::take(&mut state.hovered_previews)
    } else {
        Vec::new()
    };
    state.hovered_previews.clear();
    let fg_now = unsafe { GetForegroundWindow() }.0 as isize;
    let entry_count = state.entries.len();
    for (i, entry) in state.entries.iter_mut().enumerate() {
        let tr = state.apps_anim.items[i].transform;
        let scale = (tr.wave_scale * tr.bounce_scale) as f32;
        let size = BASE_ICON_SIZE * scale;
        let base_cx = apps_base_x + pad_x + (i as f32 + 0.5) * BASE_ITEM_SLOT;
        let cx = base_cx + tr.wave_translate_x as f32;
        let lift = (scale - 1.0) * 18.0;
        let bottom_y = pill_bottom - 9.0 - lift + tr.bounce_translate_y as f32;
        let draw_x = cx - size * 0.5;
        let draw_y = bottom_y - size;

        // Crisp 1px Muelle vertical glass separator before Recycle Bin.
        if i > 0 && i == entry_count - 1 && matches!(entry.action, EntryAction::RecycleBin { .. }) {
            state.canvas.draw_separator(
                cx - BASE_ITEM_SLOT * 0.5,
                pill_top + 14.0,
                PILL_HEIGHT - 28.0,
                palette.separator,
            );
        }

        entry.hit_rect = (
            cx - BASE_ITEM_SLOT * 0.5,
            pill_top,
            BASE_ITEM_SLOT,
            PILL_HEIGHT,
        );

        // Soft hover spotlight directly behind the hovered icon inside the bar.
        if over_apps && state.apps_anim.closest_index == Some(i) {
            let spot = if palette.light {
                (0, 0, 0, 22)
            } else {
                (255, 255, 255, 32)
            };
            state.canvas.draw_rounded_rect(
                cx - 22.0,
                pill_top + 6.0,
                44.0,
                PILL_HEIGHT - 12.0,
                11.0,
                spot,
            );
        }

        if matches!(entry.action, EntryAction::StartMenu) {
            state
                .canvas
                .draw_start_logo(draw_x + size * 0.10, draw_y + size * 0.10, size * 0.80);
        } else if let EntryAction::RecycleBin { empty } = entry.action {
            state.canvas.draw_recycle_bin_icon(
                draw_x + 2.0,
                draw_y + 2.0,
                size - 4.0,
                empty,
                palette.light,
            );
        } else if let Some(ref bmp) = entry.icon {
            state
                .canvas
                .blit_icon_bilinear(bmp, draw_x, draw_y, size, size);
        } else if entry.label.eq_ignore_ascii_case("Dell Update") {
            state.canvas.draw_dell_update_icon(
                draw_x + size * 0.08,
                draw_y + size * 0.08,
                size * 0.84,
            );
        } else {
            state.canvas.draw_rounded_rect(
                draw_x + 4.0,
                draw_y + 4.0,
                size - 8.0,
                size - 8.0,
                8.0,
                (96, 165, 250, 220),
            );
        }

        // Running / focused Muelle pill indicator beneath icon inside the pill.
        if entry.is_running {
            let ind_w = if entry.is_active { 16.0 } else { 5.0 };
            let ind_color = if entry.is_active {
                palette.indicator
            } else {
                (
                    palette.indicator.0,
                    palette.indicator.1,
                    palette.indicator.2,
                    ((palette.indicator.3 as u16 * 165) / 255) as u8,
                )
            };
            state.canvas.draw_rounded_rect(
                cx - ind_w * 0.5,
                pill_bottom - 5.0,
                ind_w,
                3.0,
                1.5,
                ind_color,
            );
        }

        if over_apps && state.apps_anim.closest_index == Some(i) {
            let label = if entry.label.chars().count() > 26 {
                let s: String = entry.label.chars().take(25).collect();
                format!("{s}…")
            } else {
                entry.label.clone()
            };
            if matches!(entry.action, EntryAction::Window { .. }) && !entry.windows.is_empty() {
                if state.hover_app_id != Some(entry.id) {
                    state.hover_app_id = Some(entry.id);
                    state.hover_started_at = Some(std::time::Instant::now());
                }
                let paused_2s = state
                    .hover_started_at
                    .map(|t| t.elapsed() >= std::time::Duration::from_secs(2))
                    .unwrap_or(false);
                if paused_2s {
                    state.preview_anchor = (cx, pill_top - 14.0);
                    for &wh in entry.windows.iter().take(6) {
                        let need_capture = match state.preview_cache.get(&wh) {
                            Some((at, _)) => at.elapsed() >= std::time::Duration::from_secs(2),
                            None => true,
                        };
                        if need_capture {
                            if let Some(bmp) =
                                capture_window_preview(HWND(wh as *mut c_void), 248, 110)
                            {
                                state
                                    .preview_cache
                                    .insert(wh, (std::time::Instant::now(), bmp));
                            } else {
                                state.preview_cache.remove(&wh);
                            }
                        }
                        let raw_title = window_title(HWND(wh as *mut c_void));
                        let short_title = if raw_title.is_empty() {
                            label.clone()
                        } else if raw_title.chars().count() > 24 {
                            let s: String = raw_title.chars().take(23).collect();
                            format!("{s}…")
                        } else {
                            raw_title
                        };
                        let win_active = wh == fg_now;
                        let snapshot = state.preview_cache.get(&wh).map(|(_, b)| b.clone());
                        state.hovered_previews.push(PreviewCard {
                            hwnd: wh,
                            title: short_title,
                            subtitle: if win_active {
                                "Active • Click to minimize"
                            } else {
                                "Click • Middle-click close"
                            },
                            is_active: win_active,
                            icon: entry.icon.clone(),
                            snapshot,
                        });
                    }
                } else {
                    state.hovered_tooltip = Some((label, cx, draw_y - 12.0));
                }
            } else {
                state.hover_app_id = None;
                state.hover_started_at = None;
                state.hovered_tooltip = Some((label, cx, draw_y - 12.0));
            }
        }
    }
    if !over_apps || state.apps_anim.closest_index.is_none() {
        if over_preview && !kept_previews.is_empty() {
            state.hovered_previews = kept_previews;
        } else {
            state.hover_app_id = None;
            state.hover_started_at = None;
            state.preview_rects.clear();
            state.preview_close_rects.clear();
            state
                .preview_cache
                .retain(|_, (at, _)| at.elapsed() < std::time::Duration::from_secs(10));
        }
    }

    // 4. Bottom-right System Tray Overflow (^), Control Center & Notification Center Pill.
    let ov_w = 34.0f32;
    let cc_w = 116.0f32;
    let nc_w = 180.0f32;
    let tray_gap = if state.settings.tray_pill.unified_pill {
        1.0
    } else {
        8.0
    };
    let right_margin = 12.0f32;
    let nc_base_x = w as f32 - right_margin - nc_w - 8.0;
    let cc_base_x = nc_base_x - tray_gap - cc_w;
    let ov_base_x = cc_base_x - tray_gap - ov_w;
    let tray_base_x = ov_base_x - 8.0;
    let tray_base_w = (nc_base_x + nc_w + 8.0) - tray_base_x;

    if state.tray_anim.items.len() == 3 {
        state.tray_anim.items[0].original_anchor = (ov_base_x + ov_w * 0.5) as f64;
        state.tray_anim.items[0].size = ov_w as f64;
        state.tray_anim.items[1].original_anchor = (cc_base_x + cc_w * 0.5) as f64;
        state.tray_anim.items[1].size = cc_w as f64;
        state.tray_anim.items[2].original_anchor = (nc_base_x + nc_w * 0.5) as f64;
        state.tray_anim.items[2].size = nc_w as f64;
    } else {
        state.tray_anim.items = vec![
            TaskbarItem::new(
                9000,
                ButtonKind::ControlCenter,
                (ov_base_x + ov_w * 0.5) as f64,
                ov_w as f64,
                true,
            ),
            TaskbarItem::new(
                9001,
                ButtonKind::ControlCenter,
                (cc_base_x + cc_w * 0.5) as f64,
                cc_w as f64,
                true,
            ),
            TaskbarItem::new(
                9002,
                ButtonKind::NotificationCenter,
                (nc_base_x + nc_w * 0.5) as f64,
                nc_w as f64,
                true,
            ),
        ];
    }
    let over_tray = local_y >= pill_top - 16.0
        && local_y <= h as f32
        && local_x >= tray_base_x - 10.0
        && local_x <= w as f32;
    if over_tray {
        state.tray_anim.on_pointer_moved(local_x as f64);
    } else {
        state.tray_anim.on_pointer_exited();
    }
    state.tray_anim.tick(&state.settings, 16.6, true);

    let tray_expand = state.tray_anim.last_total_expansion as f32;
    let ov_scale = state.tray_anim.items[0].transform.wave_scale as f32;
    let cc_scale = state.tray_anim.items[1].transform.wave_scale as f32;
    let nc_scale = state.tray_anim.items[2].transform.wave_scale as f32;

    state.overflow_rect = (ov_base_x, pill_top, ov_w, PILL_HEIGHT);
    state.cc_rect = (cc_base_x, pill_top, cc_w, PILL_HEIGHT);
    state.nc_rect = (nc_base_x, pill_top, nc_w, PILL_HEIGHT);

    let tray_hover_spot = if palette.light {
        (0, 0, 0, 20)
    } else if palette.lens {
        (255, 255, 255, 38)
    } else {
        (255, 255, 255, 26)
    };
    let tray_radius = if palette.lens {
        PILL_HEIGHT * 0.5
    } else {
        16.0
    };
    let spot_radius = if palette.lens {
        (PILL_HEIGHT - 12.0) * 0.5
    } else {
        11.0
    };

    if state.settings.tray_pill.unified_pill {
        let tx = tray_base_x - tray_expand * 0.5;
        let tw = tray_base_w + tray_expand;
        state.canvas.draw_muelle_glass_pill(
            tx,
            pill_top,
            tw,
            PILL_HEIGHT,
            tray_radius,
            &palette,
            over_tray,
            shimmer_phase,
        );
        // Subtle vertical dividers between Overflow (^), Control Center & Notification Center.
        state.canvas.draw_separator(
            cc_base_x - 1.0,
            pill_top + 14.0,
            PILL_HEIGHT - 28.0,
            palette.separator,
        );
        state.canvas.draw_separator(
            nc_base_x - 1.0,
            pill_top + 14.0,
            PILL_HEIGHT - 28.0,
            palette.separator,
        );
    } else {
        let cc_group_x = ov_base_x - 6.0;
        let cc_group_w = (cc_base_x + cc_w + 6.0) - cc_group_x;
        state.canvas.draw_muelle_glass_pill(
            cc_group_x,
            pill_top,
            cc_group_w,
            PILL_HEIGHT,
            tray_radius,
            &palette,
            over_tray,
            shimmer_phase,
        );
        state.canvas.draw_muelle_glass_pill(
            nc_base_x - 6.0,
            pill_top,
            nc_w + 12.0,
            PILL_HEIGHT,
            tray_radius,
            &palette,
            over_tray,
            shimmer_phase,
        );
    }

    let panel_open = crate::windows_panel::is_panel_open();

    // Hover highlight inside System Tray Overflow (^) / Control Center / Notification Center.
    if over_tray && local_x >= ov_base_x && local_x <= ov_base_x + ov_w {
        state.canvas.draw_rounded_rect(
            ov_base_x + 4.0,
            pill_top + 6.0,
            ov_w - 8.0,
            PILL_HEIGHT - 12.0,
            spot_radius,
            tray_hover_spot,
        );
        if !panel_open {
            state.hovered_tooltip = Some((
                "Tray Apps & Hidden Icons (Right-click for full list)".to_string(),
                ov_base_x + ov_w * 0.5,
                pill_top - 10.0,
            ));
        }
    } else if over_tray && local_x >= cc_base_x && local_x <= cc_base_x + cc_w {
        state.canvas.draw_rounded_rect(
            cc_base_x + 4.0,
            pill_top + 6.0,
            cc_w - 8.0,
            PILL_HEIGHT - 12.0,
            spot_radius,
            tray_hover_spot,
        );
        if !panel_open {
            state.hovered_tooltip = Some((
                "Control Center (Quick Settings)".to_string(),
                cc_base_x + cc_w * 0.5,
                pill_top - 10.0,
            ));
        }
    } else if over_tray && local_x >= nc_base_x && local_x <= nc_base_x + nc_w {
        state.canvas.draw_rounded_rect(
            nc_base_x + 4.0,
            pill_top + 6.0,
            nc_w - 8.0,
            PILL_HEIGHT - 12.0,
            spot_radius,
            tray_hover_spot,
        );
        if !panel_open {
            state.hovered_tooltip = Some((
                "Notification Center".to_string(),
                nc_base_x + nc_w * 0.5,
                pill_top - 10.0,
            ));
        }
    }

    // Draw System Tray Overflow chevron (`^`) glyph.
    let ov_lift = (ov_scale - 1.0) * 10.0;
    let ov_cy = pill_top + PILL_HEIGHT * 0.5 - ov_lift;
    let white = palette.text;
    state
        .canvas
        .draw_chevron_up_icon(ov_base_x + ov_w * 0.5, ov_cy, 18.0, white);

    // Draw Control Center glyphs (Wi-Fi + Volume + Battery; cached 5s to save syscalls during 60 FPS hover).
    let needs_battery_poll = state
        .battery_cache
        .2
        .map(|t| t.elapsed() >= std::time::Duration::from_secs(5))
        .unwrap_or(true);
    if needs_battery_poll {
        let mut power = SYSTEM_POWER_STATUS::default();
        let _ = unsafe { GetSystemPowerStatus(&mut power) };
        let pct = if power.BatteryLifePercent <= 100 {
            power.BatteryLifePercent
        } else {
            100
        };
        let is_charging = power.ACLineStatus == 1;
        state.battery_cache = (pct, is_charging, Some(std::time::Instant::now()));
    }
    let (bat_pct, charging, _) = state.battery_cache;
    let cc_lift = (cc_scale - 1.0) * 10.0;
    let cc_cy = pill_top + PILL_HEIGHT * 0.5 - cc_lift;
    state
        .canvas
        .draw_wifi_icon(cc_base_x + 24.0, cc_cy, 19.0, white);
    state
        .canvas
        .draw_volume_icon(cc_base_x + 46.0, cc_cy - 9.0, 18.0, white);
    state
        .canvas
        .draw_battery_icon(cc_base_x + 73.0, cc_cy - 7.5, 26.0, 15.0, bat_pct, charging);

    // Draw Bell icon for Notification Center.
    let nc_lift = (nc_scale - 1.0) * 10.0;
    let nc_cy = pill_top + PILL_HEIGHT * 0.5 - nc_lift;
    state
        .canvas
        .draw_bell_icon(nc_base_x + nc_w - 20.0, nc_cy, 18.0, white);

    // Draw Muelle Liquid Glass preview strip showing ALL open windows for the hovered app.
    state.preview_rects.clear();
    state.preview_close_rects.clear();
    let mut preview_boxes: Vec<(String, &'static str, i32, i32, i32, i32)> = Vec::new();
    if !state.hovered_previews.is_empty() {
        let count = state.hovered_previews.len();
        let gap = 10.0f32;
        let max_total_w = (w as f32 - 24.0).max(200.0);
        let pw = ((max_total_w - (count.saturating_sub(1) as f32) * gap) / count as f32)
            .clamp(168.0, 264.0);
        let ph = 158.0f32;
        let total_w = count as f32 * pw + (count.saturating_sub(1) as f32) * gap;
        let (anchor_cx, bottom_y) = state.preview_anchor;
        let start_x = (anchor_cx - total_w * 0.5).clamp(8.0, (w as f32 - total_w - 8.0).max(8.0));
        let py = (bottom_y - ph).max(6.0);

        for (idx, card) in state.hovered_previews.iter().enumerate() {
            let px = start_x + idx as f32 * (pw + gap);
            let card_hov =
                local_x >= px && local_x <= px + pw && local_y >= py && local_y <= py + ph;
            state.preview_rects.push((px, py, pw, ph, card.hwnd));

            let card_pal = if palette.light {
                palette
            } else {
                MuellePalette {
                    tint: palette.panel_tint,
                    ..palette
                }
            };
            state.canvas.draw_muelle_glass_pill(
                px,
                py,
                pw,
                ph,
                14.0,
                &card_pal,
                card_hov || card.is_active,
                None,
            );
            // Header mini icon, active status dot, and clickable close (×) button.
            if let Some(ref bmp) = card.icon {
                state
                    .canvas
                    .blit_icon_bilinear(bmp, px + 11.0, py + 8.0, 18.0, 18.0);
            }
            let close_sz = 20.0f32;
            let close_x = px + pw - close_sz - 7.0;
            let close_y = py + 7.0;
            let close_hov = local_x >= close_x
                && local_x <= close_x + close_sz
                && local_y >= close_y
                && local_y <= close_y + close_sz;
            state
                .preview_close_rects
                .push((close_x, close_y, close_sz, close_sz, card.hwnd));

            let dot_col = if card.is_active {
                (96, 205, 255, 255)
            } else {
                (148, 163, 184, 190)
            };
            state
                .canvas
                .draw_rounded_rect(close_x - 12.0, py + 13.5, 6.0, 6.0, 3.0, dot_col);

            let close_bg = if close_hov {
                (239, 68, 68, 225)
            } else if card_hov {
                if palette.light {
                    (0, 0, 0, 26)
                } else {
                    (255, 255, 255, 34)
                }
            } else {
                if palette.light {
                    (0, 0, 0, 14)
                } else {
                    (255, 255, 255, 20)
                }
            };
            state
                .canvas
                .draw_rounded_rect(close_x, close_y, close_sz, close_sz, 6.0, close_bg);
            let x_col = if close_hov {
                (255, 255, 255, 255)
            } else {
                palette.text
            };
            state.canvas.draw_close_icon(
                close_x + close_sz * 0.5,
                close_y + close_sz * 0.5,
                11.0,
                x_col,
            );
            // Inner live preview frame.
            let ix = px + 9.0;
            let iy = py + 33.0;
            let iw = pw - 18.0;
            let ih = ph - 64.0;
            let inner_bg = if palette.light {
                (226, 232, 240, 220)
            } else {
                (14, 18, 28, 232)
            };
            state
                .canvas
                .draw_glass_pill(ix, iy, iw, ih, 10.0, inner_bg, palette.separator);
            if let Some(ref snap) = card.snapshot {
                let max_sw = iw - 6.0;
                let max_sh = ih - 6.0;
                let sc =
                    (max_sw / snap.width.max(1) as f32).min(max_sh / snap.height.max(1) as f32);
                let dw = snap.width as f32 * sc;
                let dh = snap.height as f32 * sc;
                let dx = ix + (iw - dw) * 0.5;
                let dy = iy + (ih - dh) * 0.5;
                state.canvas.blit_icon_bilinear(snap, dx, dy, dw, dh);
            } else if let Some(ref bmp) = card.icon {
                state.canvas.blit_icon_bilinear(
                    bmp,
                    ix + iw * 0.5 - 22.0,
                    iy + (ih - 44.0) * 0.5,
                    44.0,
                    44.0,
                );
            }
            preview_boxes.push((
                card.title.clone(),
                card.subtitle,
                px as i32,
                py as i32,
                pw as i32,
                ph as i32,
            ));
        }
    }

    // Muelle Liquid Glass tray icon-grid popup (only icons; name appears as tooltip on hover).
    state.tray_popup_items.clear();
    state.tray_popup_rect = (0.0, 0.0, 0.0, 0.0);
    if state.tray_popup_open {
        let cell = 44.0f32;
        let gap = 6.0f32;
        let pad = 10.0f32;
        let win_len = state.windows_tray_apps.len();
        let custom_len = state.custom_tray_apps.len();
        let total_cells = win_len + custom_len + 2; // +1 for Add App (+), +1 for Hidden Icons (^)
        let cols = if total_cells <= 4 {
            total_cells.max(1)
        } else if total_cells <= 8 {
            4
        } else if total_cells <= 15 {
            5
        } else {
            6
        };
        let rows = total_cells.div_ceil(cols);
        let pop_w = cols as f32 * cell + (cols - 1) as f32 * gap + pad * 2.0;
        let pop_h = rows as f32 * cell + (rows - 1) as f32 * gap + pad * 2.0;
        let pop_x =
            (ov_base_x + ov_w * 0.5 - pop_w * 0.5).clamp(8.0, (w as f32 - pop_w - 8.0).max(8.0));
        let pop_y = (pill_top - pop_h - 10.0).max(8.0);
        state.tray_popup_rect = (pop_x, pop_y, pop_w, pop_h);

        state.canvas.draw_muelle_glass_pill(
            pop_x,
            pop_y,
            pop_w,
            pop_h,
            if palette.lens { 22.0 } else { 16.0 },
            &palette,
            false,
            shimmer_phase,
        );

        let cell_hover_spot = if palette.light {
            (0, 0, 0, 22)
        } else {
            (255, 255, 255, 32)
        };
        for slot_i in 0..total_cells {
            let col = slot_i % cols;
            let row = slot_i / cols;
            let cx0 = pop_x + pad + col as f32 * (cell + gap);
            let cy0 = pop_y + pad + row as f32 * (cell + gap);
            let is_hov =
                local_x >= cx0 && local_x <= cx0 + cell && local_y >= cy0 && local_y <= cy0 + cell;
            if is_hov {
                state
                    .canvas
                    .draw_rounded_rect(cx0, cy0, cell, cell, 10.0, cell_hover_spot);
            }
            let icon_s = if is_hov { 30.0 } else { 24.0 };
            let ix = (cx0 + (cell - icon_s) * 0.5).round();
            let iy = (cy0 + (cell - icon_s) * 0.5 - if is_hov { 1.5 } else { 0.0 }).round();

            if slot_i < win_len {
                let wapp = &state.windows_tray_apps[slot_i];
                if let Some(ref bmp) = wapp.icon {
                    state.canvas.blit_icon_bilinear(bmp, ix, iy, icon_s, icon_s);
                } else {
                    state.canvas.draw_rounded_rect(
                        ix + 2.0,
                        iy + 2.0,
                        icon_s - 4.0,
                        icon_s - 4.0,
                        7.0,
                        (96, 165, 250, 225),
                    );
                }
                if is_hov {
                    let lbl = if wapp.label.chars().count() > 28 {
                        let s: String = wapp.label.chars().take(27).collect();
                        format!("{s}…")
                    } else {
                        wapp.label.clone()
                    };
                    state.hovered_tooltip = Some((lbl, cx0 + cell * 0.5, cy0 - 6.0));
                }
                state.tray_popup_items.push((cx0, cy0, cell, cell, wapp.id));
            } else if slot_i < win_len + custom_len {
                let c_idx = slot_i - win_len;
                let custom = &state.custom_tray_apps[c_idx];
                let custom_fname = std::path::Path::new(&custom.path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let has_snap = !custom_fname.is_empty()
                    && state
                        .icon_cache
                        .contains_key(&format!("tray-snap:{custom_fname}"));
                if !has_snap && custom.label.eq_ignore_ascii_case("Notch RS") {
                    state.canvas.draw_notch_rs_icon(ix, iy, icon_s);
                } else if !has_snap && custom.label.eq_ignore_ascii_case("Taskbar RS") {
                    state.canvas.draw_taskbar_rs_icon(ix, iy, icon_s);
                } else if let Some(ref bmp) = custom.icon {
                    state.canvas.blit_icon_bilinear(bmp, ix, iy, icon_s, icon_s);
                } else {
                    state.canvas.draw_rounded_rect(
                        ix + 2.0,
                        iy + 2.0,
                        icon_s - 4.0,
                        icon_s - 4.0,
                        7.0,
                        (125, 211, 252, 225),
                    );
                }
                if is_hov {
                    let lbl = if custom.label.chars().count() > 28 {
                        let s: String = custom.label.chars().take(27).collect();
                        format!("{s}…")
                    } else {
                        custom.label.clone()
                    };
                    state.hovered_tooltip = Some((lbl, cx0 + cell * 0.5, cy0 - 6.0));
                }
                state
                    .tray_popup_items
                    .push((cx0, cy0, cell, cell, custom.id));
            } else if slot_i == win_len + custom_len {
                // "+" tile: browse File Explorer to add an app to the tray.
                state
                    .canvas
                    .draw_plus_icon(cx0 + cell * 0.5, cy0 + cell * 0.5, 18.0, palette.text);
                if is_hov {
                    state.hovered_tooltip = Some((
                        "Add App from File Explorer…".to_string(),
                        cx0 + cell * 0.5,
                        cy0 - 6.0,
                    ));
                }
                state
                    .tray_popup_items
                    .push((cx0, cy0, cell, cell, TRAY_CELL_ADD_APP));
            } else {
                // Native Windows hidden tray icons overflow trigger inside the grid.
                state.canvas.draw_chevron_up_icon(
                    cx0 + cell * 0.5,
                    cy0 + cell * 0.5,
                    18.0,
                    palette.text,
                );
                if is_hov {
                    state.hovered_tooltip = Some((
                        "Windows Hidden Icons".to_string(),
                        cx0 + cell * 0.5,
                        cy0 - 6.0,
                    ));
                }
                state
                    .tray_popup_items
                    .push((cx0, cy0, cell, cell, TRAY_CELL_HIDDEN_ICONS));
            }
        }
    }

    // Draw tooltip background pill (for pinned non-running apps, Start, Recycle Bin, tray popup, and tray pills).
    let tooltip_box = if preview_boxes.is_empty() {
        state.hovered_tooltip.as_ref().map(|(label, cx, top_y)| {
            let tw = (label.chars().count() as f32 * 9.6 + 30.0).clamp(88.0, 380.0);
            let th = 36.0f32;
            let tx = (cx - tw * 0.5).clamp(6.0, w as f32 - tw - 6.0);
            let ty = (top_y - th).max(4.0);
            let border = if palette.light {
                (0, 0, 0, 38)
            } else {
                (180, 224, 255, 96)
            };
            state.canvas.draw_pill_shadow(tx, ty, tw, th, 10.0, 6.0);
            state
                .canvas
                .draw_glass_pill(tx, ty, tw, th, 10.0, palette.panel_tint, border);
            (label.clone(), tx as i32, ty as i32, tw as i32, th as i32)
        })
    } else {
        None
    };

    // 5. Reuse persistent 32-bit DIBSection + cached fonts, fix alpha only on text rects, and present.
    if w <= 0 || h <= 0 || !state.dib.ensure_size(w, h) || state.dib.bits == 0 {
        return;
    }
    let to_colorref =
        |c: (u8, u8, u8, u8)| -> u32 { ((c.2 as u32) << 16) | ((c.1 as u32) << 8) | (c.0 as u32) };
    let time_col = to_colorref(palette.text);
    let date_col = to_colorref(palette.text_dim);
    unsafe {
        let hdc_mem = HDC(state.dib.hdc as *mut c_void);
        let dst = std::slice::from_raw_parts_mut(state.dib.bits as *mut u32, (w * h) as usize);
        let copy_len = dst.len().min(state.canvas.pixels.len());
        dst[..copy_len].copy_from_slice(&state.canvas.pixels[..copy_len]);

        // Live Windows 11 time & date in Notification Center pill.
        let st = GetLocalTime();
        let time_str = format!("{:02}:{:02}", st.wHour, st.wMinute);
        let date_str = format!("{:02}-{:02}-{:04}", st.wDay, st.wMonth, st.wYear);
        let text_x = nc_base_x as i32 + 4;
        let text_w = nc_w as i32 - 44;
        let text_y = (nc_cy - 27.0) as i32;
        draw_text_cached(
            hdc_mem,
            state.dib.font_time,
            &time_str,
            text_x,
            text_y,
            text_w,
            29,
            time_col,
            (DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOCLIP).0,
        );
        draw_text_cached(
            hdc_mem,
            state.dib.font_date,
            &date_str,
            text_x,
            text_y + 28,
            text_w,
            24,
            date_col,
            (DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOCLIP).0,
        );

        // Fix alpha strictly inside the clock/date bounding box.
        fix_alpha_rect(
            dst,
            &state.canvas.pixels,
            w,
            h,
            text_x - 4,
            text_y - 2,
            text_w + 10,
            58,
        );

        // Draw title + subtitle for every open-window preview card.
        for (title, subtitle, px, py, pw, ph) in preview_boxes {
            draw_text_cached(
                hdc_mem,
                state.dib.font_tooltip,
                &title,
                px + 34,
                py + 5,
                pw - 78,
                25,
                time_col,
                (DT_SINGLELINE | DT_VCENTER).0,
            );
            draw_text_cached(
                hdc_mem,
                state.dib.font_preview_sub,
                subtitle,
                px + 10,
                py + ph - 31,
                pw - 20,
                19,
                date_col,
                (DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOCLIP).0,
            );
            fix_alpha_rect(
                dst,
                &state.canvas.pixels,
                w,
                h,
                px - 2,
                py - 2,
                pw + 4,
                ph + 4,
            );
        }

        // Draw tooltip label centered and fix alpha only inside tooltip rect.
        if let Some((label, tx, ty, tw, th)) = tooltip_box {
            draw_text_cached(
                hdc_mem,
                state.dib.font_tooltip,
                &label,
                tx,
                ty,
                tw,
                th,
                0x00F8FAFC,
                (DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOCLIP).0,
            );
            fix_alpha_rect(
                dst,
                &state.canvas.pixels,
                w,
                h,
                tx - 2,
                ty - 2,
                tw + 4,
                th + 4,
            );
        }

        let pt_src = POINT { x: 0, y: 0 };
        let slide_offset = ((1.0 - state.dock_reveal) * 68.0).round() as i32;
        let pt_dst = POINT {
            x: 0,
            y: state.screen_h - h + slide_offset,
        };
        let size = SIZE { cx: w, cy: h };
        let alpha = (state.dock_reveal.clamp(0.0, 1.0) * 255.0).round() as u8;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            state.overlay_hwnd(),
            None,
            Some(&pt_dst),
            Some(&size),
            hdc_mem,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

fn handle_click(state: &mut AppState, x: f32, y: f32, middle: bool) {
    // 1. Control Center pill -> open integrated Control Panel RS (Controls view).
    let (cx, cy, cw, ch) = state.cc_rect;
    if !middle && x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
        crate::windows_panel::toggle_panel(crate::control_panel::state::View::Controls);
        return;
    }

    // 2. Notification Center pill -> open integrated Control Panel RS (Notifications view).
    let (nx, ny, nw, nh) = state.nc_rect;
    if !middle && x >= nx && x <= nx + nw && y >= ny && y <= ny + nh {
        crate::windows_panel::toggle_panel(crate::control_panel::state::View::Notifications);
        return;
    }

    // 3. Apps Dock Pill icons.
    let fg = unsafe { GetForegroundWindow() };
    for entry in &state.entries {
        let (ex, ey, ew, eh) = entry.hit_rect;
        if x >= ex && x <= ex + ew && y >= ey && y <= ey + eh {
            match &entry.action {
                EntryAction::StartMenu => {
                    if !middle {
                        send_win_key_combo(None);
                    }
                }
                EntryAction::Window { hwnd } => {
                    let target = HWND(*hwnd as *mut c_void);
                    unsafe {
                        if IsWindow(target).as_bool() {
                            if middle {
                                let _ = PostMessageW(target, WM_CLOSE, WPARAM(0), LPARAM(0));
                            } else if target == fg && !IsIconic(target).as_bool() {
                                let _ = ShowWindow(target, SW_MINIMIZE);
                            } else {
                                let _ = ShowWindow(target, SW_RESTORE);
                                let _ = SetForegroundWindow(target);
                            }
                        }
                    }
                }
                EntryAction::Shortcut { path } => {
                    if !middle {
                        let wpath = wide_null(path);
                        unsafe {
                            let _ = ShellExecuteW(
                                None,
                                w!("open"),
                                PCWSTR(wpath.as_ptr()),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_RESTORE,
                            );
                        }
                    }
                }
                EntryAction::RecycleBin { .. } => {
                    if !middle {
                        unsafe {
                            let _ = ShellExecuteW(
                                None,
                                w!("open"),
                                w!("shell:RecycleBinFolder"),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_RESTORE,
                            );
                        }
                    }
                }
            }
            break;
        }
    }
}

fn show_app_context_menu(
    hwnd: HWND,
    anchor_x: i32,
    anchor_y: i32,
    label: &str,
    action: &EntryAction,
) {
    const CMD_PRIMARY: usize = 6001;
    const CMD_CLOSE: usize = 6002;
    const CMD_DOCK_MENU: usize = 6003;
    const CMD_EMPTY_RB: usize = 6004;

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        match action {
            EntryAction::Window { hwnd: raw } => {
                let target = HWND(*raw as *mut c_void);
                let fg = GetForegroundWindow();
                let is_fg = target == fg && !IsIconic(target).as_bool();
                let primary_text = if is_fg {
                    format!("Minimize {label}")
                } else {
                    format!("Focus / Restore {label}")
                };
                let wprimary = wide_null(&primary_text);
                let _ = AppendMenuW(menu, MF_STRING, CMD_PRIMARY, PCWSTR(wprimary.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, CMD_CLOSE, w!("Close Window"));
            }
            EntryAction::Shortcut { .. } => {
                let open_text = format!("Open {label}");
                let wopen = wide_null(&open_text);
                let _ = AppendMenuW(menu, MF_STRING, CMD_PRIMARY, PCWSTR(wopen.as_ptr()));
            }
            EntryAction::StartMenu => {
                let _ = AppendMenuW(menu, MF_STRING, CMD_PRIMARY, w!("Open Start Menu"));
            }
            EntryAction::RecycleBin { empty } => {
                let _ = AppendMenuW(menu, MF_STRING, CMD_PRIMARY, w!("Open Recycle Bin"));
                if !*empty {
                    let _ = AppendMenuW(menu, MF_STRING, CMD_EMPTY_RB, w!("Empty Recycle Bin…"));
                }
            }
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_SHOW_TRAY_OVERFLOW,
            w!("Show Hidden Tray Icons (^)"),
        );
        let _ = AppendMenuW(menu, MF_STRING, CMD_DOCK_MENU, w!("Taskbar RS Options…"));

        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            anchor_x,
            anchor_y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            CMD_PRIMARY => match action {
                EntryAction::Window { hwnd: raw } => {
                    let target = HWND(*raw as *mut c_void);
                    let fg = GetForegroundWindow();
                    if IsWindow(target).as_bool() {
                        if target == fg && !IsIconic(target).as_bool() {
                            let _ = ShowWindow(target, SW_MINIMIZE);
                        } else {
                            let _ = ShowWindow(target, SW_RESTORE);
                            let _ = SetForegroundWindow(target);
                        }
                    }
                }
                EntryAction::Shortcut { path } => {
                    let wpath = wide_null(path);
                    let _ = ShellExecuteW(
                        None,
                        w!("open"),
                        PCWSTR(wpath.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_RESTORE,
                    );
                }
                EntryAction::StartMenu => send_win_key_combo(None),
                EntryAction::RecycleBin { .. } => {
                    let _ = ShellExecuteW(
                        None,
                        w!("open"),
                        w!("shell:RecycleBinFolder"),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_RESTORE,
                    );
                }
            },
            CMD_EMPTY_RB => {
                empty_recycle_bin(hwnd);
                if let Some(m) = STATE.get() {
                    if let Ok(mut s) = m.try_lock() {
                        s.recycle_bin_cache =
                            (is_recycle_bin_empty(), Some(std::time::Instant::now()));
                        refresh_entries(&mut s);
                        s.force_redraw = true;
                    }
                }
            }
            CMD_CLOSE => {
                if let EntryAction::Window { hwnd: raw } = action {
                    let target = HWND(*raw as *mut c_void);
                    if IsWindow(target).as_bool() {
                        let _ = PostMessageW(target, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            MENU_SHOW_TRAY_OVERFLOW => {
                toggle_system_tray_overflow(anchor_x, anchor_y);
            }
            CMD_DOCK_MENU => {
                show_context_menu(hwnd);
            }
            _ => {}
        }
    }
}

fn show_context_menu(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{MF_CHECKED, MF_POPUP};
    let (cur_appearance, cur_visibility, cur_shimmer) = STATE
        .get()
        .and_then(|m| m.try_lock().ok())
        .map(|s| (s.appearance, s.visibility_mode, s.shimmer_enabled))
        .unwrap_or((Appearance::LiquidGlass, VisibilityMode::Intelligent, true));

    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        // Appearance submenu (all 6 Muelle themes).
        if let Ok(app_menu) = CreatePopupMenu() {
            for (idx, choice) in Appearance::ALL.iter().enumerate() {
                let flags = if *choice == cur_appearance {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let wlbl = wide_null(choice.label());
                let _ = AppendMenuW(app_menu, flags, MENU_APP_BASE + idx, PCWSTR(wlbl.as_ptr()));
            }
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                app_menu.0 as usize,
                w!("Appearance (Muelle Theme)"),
            );
        }
        // Visibility submenu (Intelligent / Auto-Hide / Always Visible).
        if let Ok(vis_menu) = CreatePopupMenu() {
            for (idx, mode) in VisibilityMode::ALL.iter().enumerate() {
                let flags = if *mode == cur_visibility {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let wlbl = wide_null(mode.label());
                let _ = AppendMenuW(vis_menu, flags, MENU_VIS_BASE + idx, PCWSTR(wlbl.as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_POPUP, vis_menu.0 as usize, w!("Visibility Mode"));
        }
        let shimmer_label = if cur_shimmer {
            w!("Glass Shimmer Sweep: ON")
        } else {
            w!("Glass Shimmer Sweep: OFF")
        };
        let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_SHIMMER, shimmer_label);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let startup_label = if crate::win_startup::is_startup_enabled() {
            w!("Run at Startup: ON")
        } else {
            w!("Run at Startup: OFF")
        };
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_ADD_TRAY_APP,
            w!("Add App from File Explorer to Tray…"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_SHOW_TRAY_OVERFLOW,
            w!("Show Hidden Tray Icons (^)"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_RESTORE_WALLPAPER,
            w!("Refresh Wallpaper & Desktop"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_TOGGLE_TASKBAR,
            w!("Show / Hide Native Taskbar"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_TOGGLE_UNIFIED,
            w!("Toggle Unified / Split Tray Pill"),
        );
        let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_STARTUP, startup_label);
        let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, w!("Refresh Apps"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            MENU_EXIT,
            w!("Exit Taskbar RS (Ctrl+Alt+Q)"),
        );

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);

        let code = cmd.0 as usize;
        if (MENU_APP_BASE..MENU_APP_BASE + Appearance::ALL.len()).contains(&code) {
            let next = Appearance::ALL[code - MENU_APP_BASE];
            let mut sync_panel = None;
            if let Some(m) = STATE.get() {
                if let Ok(mut s) = m.lock() {
                    s.appearance = next;
                    save_look_prefs(s.appearance, s.visibility_mode, s.shimmer_enabled);
                    sync_panel = Some((next, s.sys_light_cache.0));
                    s.force_redraw = true;
                }
            }
            if let Some((app, sys_light)) = sync_panel {
                crate::windows_panel::sync_muelle_appearance(app, sys_light);
            }
            return;
        }
        if (MENU_VIS_BASE..MENU_VIS_BASE + VisibilityMode::ALL.len()).contains(&code) {
            let next = VisibilityMode::ALL[code - MENU_VIS_BASE];
            if let Some(m) = STATE.get() {
                if let Ok(mut s) = m.lock() {
                    s.visibility_mode = next;
                    if next == VisibilityMode::AlwaysVisible {
                        s.dock_revealed = true;
                    }
                    save_look_prefs(s.appearance, s.visibility_mode, s.shimmer_enabled);
                    s.force_redraw = true;
                }
            }
            return;
        }

        match code {
            MENU_TOGGLE_SHIMMER => {
                if let Some(m) = STATE.get() {
                    if let Ok(mut s) = m.lock() {
                        s.shimmer_enabled = !s.shimmer_enabled;
                        save_look_prefs(s.appearance, s.visibility_mode, s.shimmer_enabled);
                        s.force_redraw = true;
                    }
                }
            }
            MENU_ADD_TRAY_APP => {
                if let Some(picked) = pick_app_from_file_explorer(hwnd) {
                    if let Some(m) = STATE.get() {
                        if let Ok(mut s) = m.lock() {
                            add_custom_tray_app(&mut s, picked);
                        }
                    }
                }
            }
            MENU_SHOW_TRAY_OVERFLOW => {
                toggle_system_tray_overflow(pt.x, pt.y);
            }
            MENU_RESTORE_WALLPAPER => {
                refresh_desktop_wallpaper();
            }
            MENU_TOGGLE_TASKBAR => {
                if let Some(m) = STATE.get() {
                    if let Ok(mut s) = m.lock() {
                        s.native_taskbar_hidden = !s.native_taskbar_hidden;
                        set_native_taskbar_visible(!s.native_taskbar_hidden);
                    }
                }
            }
            MENU_TOGGLE_UNIFIED => {
                if let Some(m) = STATE.get() {
                    if let Ok(mut s) = m.lock() {
                        s.settings.tray_pill.unified_pill = !s.settings.tray_pill.unified_pill;
                        s.force_redraw = true;
                    }
                }
            }
            MENU_TOGGLE_STARTUP => {
                let next = !crate::win_startup::is_startup_enabled();
                let _ = crate::win_startup::set_startup_enabled(next);
            }
            MENU_REFRESH => {
                if let Some(m) = STATE.get() {
                    if let Ok(mut s) = m.lock() {
                        s.pinned_cache = None;
                        refresh_entries(&mut s);
                        s.force_redraw = true;
                    }
                }
            }
            MENU_EXIT => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            if let Some(m) = STATE.get() {
                if let Ok(mut state) = m.try_lock() {
                    if wparam.0 == TIMER_REFRESH_APPS {
                        if state.visibility_mode == VisibilityMode::AlwaysVisible
                            || state.dock_revealed
                        {
                            refresh_entries(&mut state);
                            state.force_redraw = true;
                        }
                    } else if wparam.0 == TIMER_FRAME {
                        render_and_present(&mut state);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let middle = msg == WM_MBUTTONDOWN;
            let mut panel_view: Option<crate::control_panel::state::View> = None;
            let mut overflow_anchor: Option<(i32, i32)> = None;
            let mut open_picker = false;
            let mut launch_custom_path: Option<String> = None;
            if let Some(m) = STATE.get() {
                if let Ok(mut state) = m.try_lock() {
                    let (ox, oy, ow, oh) = state.overflow_rect;
                    let (cx, cy, cw, ch) = state.cc_rect;
                    let (nx, ny, nw, nh) = state.nc_rect;
                    let (px, py, pw, ph) = state.tray_popup_rect;
                    let in_popup = state.tray_popup_open
                        && pw > 0.0
                        && x >= px
                        && x <= px + pw
                        && y >= py
                        && y <= py + ph;
                    let clicked_close = if !middle {
                        state
                            .preview_close_rects
                            .iter()
                            .find(|&&(rx, ry, rw, rh, _)| {
                                x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
                            })
                            .map(|&(_, _, _, _, wh)| wh)
                    } else {
                        None
                    };
                    let clicked_preview = state
                        .preview_rects
                        .iter()
                        .find(|&&(rx, ry, rw, rh, _)| {
                            x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
                        })
                        .map(|&(_, _, _, _, wh)| wh);

                    if let Some(wh) = clicked_close {
                        let target = HWND(wh as *mut c_void);
                        unsafe {
                            if IsWindow(target).as_bool() {
                                let _ = PostMessageW(target, WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                        }
                        state.hovered_previews.retain(|c| c.hwnd != wh);
                        state.preview_cache.remove(&wh);
                        state.preview_rects.clear();
                        state.preview_close_rects.clear();
                        if state.hovered_previews.is_empty() {
                            state.hover_app_id = None;
                            state.hover_started_at = None;
                        }
                        refresh_entries(&mut state);
                        state.force_redraw = true;
                    } else if let Some(wh) = clicked_preview {
                        let target = HWND(wh as *mut c_void);
                        unsafe {
                            if IsWindow(target).as_bool() {
                                if middle {
                                    let _ = PostMessageW(target, WM_CLOSE, WPARAM(0), LPARAM(0));
                                } else {
                                    let fg = GetForegroundWindow();
                                    if target == fg && !IsIconic(target).as_bool() {
                                        let _ = ShowWindow(target, SW_MINIMIZE);
                                    } else {
                                        let _ = ShowWindow(target, SW_RESTORE);
                                        let _ = SetForegroundWindow(target);
                                    }
                                }
                            }
                        }
                        state.hovered_previews.clear();
                        state.preview_rects.clear();
                        state.preview_close_rects.clear();
                        state.hover_app_id = None;
                        state.hover_started_at = None;
                        state.force_redraw = true;
                    } else if !middle && in_popup {
                        if let Some(&(_, _, _, _, id)) = state
                            .tray_popup_items
                            .iter()
                            .find(|&&(ix, iy, iw, ih, _)| {
                                x >= ix && x <= ix + iw && y >= iy && y <= iy + ih
                            })
                        {
                            state.tray_popup_open = false;
                            if id == TRAY_CELL_HIDDEN_ICONS {
                                let screen_x = (ox + ow * 0.5) as i32;
                                let screen_y = state.screen_h - OVERLAY_HEIGHT + oy as i32;
                                overflow_anchor = Some((screen_x, screen_y));
                            } else if id == TRAY_CELL_ADD_APP {
                                open_picker = true;
                            } else if let Some(wapp) =
                                state.windows_tray_apps.iter().find(|a| a.id == id)
                            {
                                let screen_x = (ox + ow * 0.5) as i32;
                                let screen_y = state.screen_h - OVERLAY_HEIGHT + oy as i32;
                                overflow_anchor = Some((screen_x, screen_y));
                                launch_custom_path = Some(wapp.path.clone());
                            } else if let Some(custom) =
                                state.custom_tray_apps.iter().find(|a| a.id == id)
                            {
                                let screen_x = (ox + ow * 0.5) as i32;
                                let screen_y = state.screen_h - OVERLAY_HEIGHT + oy as i32;
                                overflow_anchor = Some((screen_x, screen_y));
                                launch_custom_path = Some(custom.path.clone());
                            } else if let Some((rx, ry, _, _)) =
                                state.entries.iter().find(|e| e.id == id).map(|e| e.hit_rect)
                            {
                                handle_click(&mut state, rx + 2.0, ry + 2.0, false);
                            }
                            state.force_redraw = true;
                        }
                    } else if !middle && x >= ox && x <= ox + ow && y >= oy && y <= oy + oh {
                        state.tray_popup_open = !state.tray_popup_open;
                        if state.tray_popup_open
                            && state
                                .windows_tray_synced_at
                                .map(|t| t.elapsed() >= std::time::Duration::from_secs(10))
                                .unwrap_or(true)
                        {
                            refresh_windows_tray(&mut state);
                        }
                        state.force_redraw = true;
                    } else if !middle && x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                        state.tray_popup_open = false;
                        panel_view = Some(crate::control_panel::state::View::Controls);
                        state.force_redraw = true;
                    } else if !middle && x >= nx && x <= nx + nw && y >= ny && y <= ny + nh {
                        state.tray_popup_open = false;
                        panel_view = Some(crate::control_panel::state::View::Notifications);
                        state.force_redraw = true;
                    } else {
                        state.tray_popup_open = false;
                        handle_click(&mut state, x, y, middle);
                        state.force_redraw = true;
                    }
                }
            }
            // Open File Explorer picker, smart-open tray app, native tray overflow, or Control Panel RS
            // strictly outside the STATE mutex lock!
            if open_picker {
                if let Some(picked) = pick_app_from_file_explorer(hwnd) {
                    if let Some(m) = STATE.get() {
                        if let Ok(mut s) = m.lock() {
                            add_custom_tray_app(&mut s, picked);
                        }
                    }
                }
            } else if let Some(path) = launch_custom_path {
                let anchor = overflow_anchor.unwrap_or((960, 1000));
                open_or_focus_tray_app(&path, anchor);
            } else if let Some((ax, ay)) = overflow_anchor {
                toggle_system_tray_overflow(ax, ay);
            } else if let Some(view) = panel_view {
                crate::windows_panel::toggle_panel(view);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut toggled_tray = false;
            let mut native_overflow: Option<(i32, i32)> = None;
            let mut tray_menu: Option<(i32, i32, u64, String, String, bool)> = None;
            let mut app_menu: Option<(i32, i32, String, EntryAction)> = None;
            if let Some(m) = STATE.get() {
                if let Ok(mut state) = m.try_lock() {
                    let (ox, oy, ow, oh) = state.overflow_rect;
                    let (px, py, pw, ph) = state.tray_popup_rect;
                    let in_popup = state.tray_popup_open
                        && pw > 0.0
                        && x >= px
                        && x <= px + pw
                        && y >= py
                        && y <= py + ph;
                    if in_popup {
                        if let Some(&(ix, iy, iw, _, id)) = state
                            .tray_popup_items
                            .iter()
                            .find(|&&(ix, iy, iw, ih, _)| {
                                x >= ix && x <= ix + iw && y >= iy && y <= iy + ih
                            })
                        {
                            if let Some(wapp) =
                                state.windows_tray_apps.iter().find(|a| a.id == id)
                            {
                                tray_menu = Some((
                                    (ix + iw * 0.5) as i32,
                                    state.screen_h - OVERLAY_HEIGHT + iy as i32,
                                    wapp.id,
                                    wapp.label.clone(),
                                    wapp.path.clone(),
                                    false,
                                ));
                                toggled_tray = true;
                            } else if let Some(custom) =
                                state.custom_tray_apps.iter().find(|a| a.id == id)
                            {
                                tray_menu = Some((
                                    (ix + iw * 0.5) as i32,
                                    state.screen_h - OVERLAY_HEIGHT + iy as i32,
                                    custom.id,
                                    custom.label.clone(),
                                    custom.path.clone(),
                                    true,
                                ));
                                toggled_tray = true;
                            }
                        }
                    } else if x >= ox && x <= ox + ow && y >= oy && y <= oy + oh {
                        state.tray_popup_open = false;
                        state.force_redraw = true;
                        let screen_x = (ox + ow * 0.5) as i32;
                        let screen_y = state.screen_h - OVERLAY_HEIGHT + oy as i32;
                        native_overflow = Some((screen_x, screen_y));
                        toggled_tray = true;
                    } else {
                        state.tray_popup_open = false;
                        state.force_redraw = true;
                        if let Some(entry) = state.entries.iter().find(|e| {
                            let (rx, ry, rw, rh) = e.hit_rect;
                            rw > 0.0 && x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
                        }) {
                            let (rx, ry, rw, _) = entry.hit_rect;
                            app_menu = Some((
                                (rx + rw * 0.5) as i32,
                                state.screen_h - OVERLAY_HEIGHT + ry as i32,
                                entry.label.clone(),
                                entry.action.clone(),
                            ));
                        }
                    }
                }
            }
            if let Some((ax, ay)) = native_overflow {
                toggle_system_tray_overflow(ax, ay);
            } else if let Some((ax, ay, cid, label, path, is_custom)) = tray_menu {
                const CMD_OPEN: usize = 7001;
                const CMD_NATIVE_TRAY: usize = 7008;
                const CMD_RUNAS: usize = 7002;
                const CMD_LOCATION: usize = 7003;
                const CMD_SETTINGS: usize = 7004;
                const CMD_TASKMGR: usize = 7005;
                const CMD_QUIT: usize = 7006;
                const CMD_REMOVE: usize = 7007;
                unsafe {
                    if let Ok(menu) = CreatePopupMenu() {
                        let open_txt = wide_null(&format!("Open {label}"));
                        let quit_txt = wide_null(&format!("Quit {label}"));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, PCWSTR(open_txt.as_ptr()));
                        let _ = AppendMenuW(
                            menu,
                            MF_STRING,
                            CMD_NATIVE_TRAY,
                            w!("Native Windows Tray Menu…"),
                        );
                        let _ =
                            AppendMenuW(menu, MF_STRING, CMD_RUNAS, w!("Run as administrator"));
                        let _ =
                            AppendMenuW(menu, MF_STRING, CMD_LOCATION, w!("Open file location"));
                        let _ = AppendMenuW(
                            menu,
                            MF_STRING,
                            CMD_SETTINGS,
                            w!("Taskbar tray settings…"),
                        );
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(menu, MF_STRING, CMD_TASKMGR, w!("Task Manager"));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_txt.as_ptr()));
                        if is_custom {
                            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                            let _ =
                                AppendMenuW(menu, MF_STRING, CMD_REMOVE, w!("Remove from Tray"));
                        }
                        let _ = SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                            ax,
                            ay,
                            0,
                            hwnd,
                            None,
                        );
                        let _ = DestroyMenu(menu);
                        match cmd.0 as usize {
                            CMD_OPEN => {
                                open_or_focus_tray_app(&path, (ax, ay));
                            }
                            CMD_NATIVE_TRAY => {
                                toggle_system_tray_overflow(ax, ay);
                            }
                            CMD_RUNAS => {
                                let wpath = wide_null(&path);
                                let _ = ShellExecuteW(
                                    None,
                                    w!("runas"),
                                    PCWSTR(wpath.as_ptr()),
                                    PCWSTR::null(),
                                    PCWSTR::null(),
                                    SW_RESTORE,
                                );
                            }
                            CMD_LOCATION => {
                                let args = wide_null(&format!("/select,\"{path}\""));
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    w!("explorer.exe"),
                                    PCWSTR(args.as_ptr()),
                                    PCWSTR::null(),
                                    SW_RESTORE,
                                );
                            }
                            CMD_SETTINGS => {
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    w!("ms-settings:taskbar"),
                                    PCWSTR::null(),
                                    PCWSTR::null(),
                                    SW_RESTORE,
                                );
                            }
                            CMD_TASKMGR => {
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    w!("taskmgr.exe"),
                                    PCWSTR::null(),
                                    PCWSTR::null(),
                                    SW_RESTORE,
                                );
                            }
                            CMD_QUIT => {
                                close_windows_for_exe(&path);
                            }
                            CMD_REMOVE if is_custom => {
                                if let Some(m) = STATE.get() {
                                    if let Ok(mut s) = m.lock() {
                                        s.custom_tray_apps.retain(|a| a.id != cid);
                                        save_custom_tray_apps(&s.custom_tray_apps);
                                        s.force_redraw = true;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            } else if !toggled_tray {
                if let Some((ax, ay, label, action)) = app_menu {
                    show_app_context_menu(hwnd, ax, ay, &label, &action);
                } else {
                    show_context_menu(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_QUIT as usize {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        0x007E /* WM_DISPLAYCHANGE */ => {
            if let Some(m) = STATE.get() {
                if let Ok(mut state) = m.try_lock() {
                    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
                    let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);
                    state.screen_w = sw;
                    state.screen_h = sh;
                    state.preview_cache.clear();
                    state.force_redraw = true;
                    if state.native_taskbar_hidden {
                        expand_work_area_to_full_screen();
                    }
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE,
                    };
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            sh - OVERLAY_HEIGHT,
                            sw,
                            OVERLAY_HEIGHT,
                            SWP_NOACTIVATE,
                        );
                    }
                    render_and_present(&mut state);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            set_native_taskbar_visible(true);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        0x0016 /* WM_ENDSESSION */ => {
            set_native_taskbar_visible(true);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let _ = UnregisterHotKey(hwnd, HOTKEY_QUIT);
                PostQuitMessage(0);
            }
            set_native_taskbar_visible(true);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Launch the full live Windows 11 macOS-style Taskbar RS overlay.
pub fn run_windows_dock() -> Result<(), String> {
    // Always restore native taskbar on panic.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        set_native_taskbar_visible(true);
        prev_hook(info);
    }));
    let _restorer = TaskbarRestorer;

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(800);
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(600);

    let class_name = w!("TaskbarRS_OverlayClass");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wnd_proc),
        hInstance: HINSTANCE::default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("Taskbar RS"),
            WS_POPUP,
            0,
            screen_h - OVERLAY_HEIGHT,
            screen_w,
            OVERLAY_HEIGHT,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

    let (appearance, visibility_mode, shimmer_enabled) = load_look_prefs();
    let sys_light = read_system_light_mode();
    let mut initial_state = AppState {
        settings: DockSettings::default(),
        screen_w,
        screen_h,
        overlay_hwnd: hwnd.0 as isize,
        native_taskbar_hidden: true,
        entries: Vec::new(),
        pinned_cache: None,
        pinned_dir_mtime: None,
        icon_cache: HashMap::new(),
        apps_anim: DockAnimationState::new(TaskbarEdge::Bottom),
        tray_anim: DockAnimationState::new(TaskbarEdge::Bottom),
        apps_pill_rect: (0.0, 0.0, 0.0, 0.0),
        overflow_rect: (0.0, 0.0, 0.0, 0.0),
        cc_rect: (0.0, 0.0, 0.0, 0.0),
        nc_rect: (0.0, 0.0, 0.0, 0.0),
        tray_popup_open: false,
        tray_popup_rect: (0.0, 0.0, 0.0, 0.0),
        tray_popup_items: Vec::new(),
        custom_tray_apps: Vec::new(),
        windows_tray_apps: Vec::new(),
        windows_tray_synced_at: None,
        canvas: Canvas::new(screen_w as u32, OVERLAY_HEIGHT as u32),
        dib: DockDib::new(),
        hovered_tooltip: None,
        hovered_previews: Vec::new(),
        preview_anchor: (0.0, 0.0),
        preview_rects: Vec::new(),
        preview_close_rects: Vec::new(),
        hover_app_id: None,
        hover_started_at: None,
        preview_cache: HashMap::new(),
        last_cursor: (-1, -1),
        last_minute: 99,
        battery_cache: (100, false, None),
        recycle_bin_cache: (true, None),
        sys_light_cache: (sys_light, Some(std::time::Instant::now())),
        appearance,
        visibility_mode,
        shimmer_enabled,
        shimmer_origin: std::time::Instant::now(),
        force_redraw: true,
        dock_revealed: true,
        dock_reveal: 1.0,
        timer_fast: false,
    };

    initial_state.custom_tray_apps = load_custom_tray_apps(&mut initial_state.icon_cache);
    refresh_entries(&mut initial_state);
    refresh_windows_tray(&mut initial_state);
    render_and_present(&mut initial_state);

    let _ = STATE.set(Mutex::new(initial_state));

    // Auto-register TaskbarRS.exe to run at Windows startup (toggleable from right-click menu).
    let _ = crate::win_startup::set_startup_enabled(true);

    // Prepare the integrated Control Panel RS popup (hidden until Control/Notification pill is clicked).
    crate::windows_panel::init_panel(screen_w, screen_h);
    crate::windows_panel::sync_muelle_appearance(appearance, sys_light);

    // Wait briefly at login so Explorer finishes painting the desktop wallpaper before hiding.
    wait_for_shell_ready();

    // Hide native taskbar while Taskbar RS runs (restored automatically on exit).
    set_native_taskbar_visible(false);

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetTimer(hwnd, TIMER_FRAME, TIMER_IDLE_MS, None);
        let _ = SetTimer(hwnd, TIMER_REFRESH_APPS, TIMER_REFRESH_MS, None);
        let _ = RegisterHotKey(hwnd, HOTKEY_QUIT, MOD_CONTROL | MOD_ALT, b'Q' as u32);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    Ok(())
}
