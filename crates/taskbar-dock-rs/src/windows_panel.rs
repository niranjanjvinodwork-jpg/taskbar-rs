//! Integrated Glassline Horizon **Control Panel RS** popup window for Windows 11.
//!
//! Renders the full `Control-Panel-RS` (`Renderer` + `AppState` + all 4 skins + 6 themes +
//! real-time Windows audio/brightness/CPU/RAM/GPU/battery telemetry) directly inside
//! `TaskbarRS.exe` with:
//! - **Zero deadlocks**: mutex is never held across `ShowWindow` / `SetForegroundWindow`.
//! - **Cached DIB surface**: reuses one `CreateDIBSection` across frames (no per-frame GDI churn).
//! - **Smooth 60 FPS blend-in / blend-out animation**: cubic ease-out fade (`SourceConstantAlpha`)
//!   plus subtle vertical slide-up on open and slide-down on close, updating `UpdateLayeredWindow`
//!   without re-rasterizing the `tiny-skia` scene during pure fade frames.
//! - **Crisp hover response** with `TrackMouseEvent` (`TME_LEAVE`) cleanup.

use crate::control_panel::render::{RectF, Renderer};
use crate::control_panel::state::{AppState, HoverId, PowerMode, View};
use crate::control_panel::system;
use crate::control_panel::theme::{GlassTheme, Skin, PANEL_H_CONTROLS, PANEL_W};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, KillTimer, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetTimer, ShowWindow, UpdateLayeredWindow, IDC_ARROW, SW_HIDE, SW_SHOW, ULW_ALPHA, WM_ACTIVATE,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_PANEL_TICK: usize = 201;
const WA_INACTIVE: usize = 0;

const OPEN_ANIM_MS: f32 = 220.0;
const CLOSE_ANIM_MS: f32 = 150.0;
const SLIDE_OPEN_PX: f32 = 22.0;
const SLIDE_CLOSE_PX: f32 = 14.0;
const PANEL_TIMER_FAST_MS: u32 = 16; // 60 FPS during transitions & hover glides
const PANEL_TIMER_IDLE_MS: u32 = 250; // 4 Hz ultra-low-power sync while open & idle

#[inline]
fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(5)
}

/// Reusable 32-bit premultiplied BGRA DIB section so frames never allocate GDI objects.
struct CachedDib {
    hdc: isize,
    dib: isize,
    old_obj: isize,
    bits: usize,
    width: u32,
    height: u32,
}

impl CachedDib {
    fn new() -> Self {
        Self {
            hdc: 0,
            dib: 0,
            old_obj: 0,
            bits: 0,
            width: 0,
            height: 0,
        }
    }

    fn ensure_size(&mut self, w: u32, h: u32) -> bool {
        if self.hdc != 0 && self.dib != 0 && self.width == w && self.height == h {
            return true;
        }
        self.release();
        unsafe {
            let hdc_mem = CreateCompatibleDC(None);
            if hdc_mem.0.is_null() {
                return false;
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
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
            true
        }
    }

    fn release(&mut self) {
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

    fn upload_rgba(&mut self, rgba: &[u8]) {
        if self.bits == 0 {
            return;
        }
        let len = (self.width as usize) * (self.height as usize);
        let dst = unsafe { std::slice::from_raw_parts_mut(self.bits as *mut u32, len) };
        for (out, chunk) in dst.iter_mut().zip(rgba.chunks_exact(4)) {
            let r = chunk[0] as u32;
            let g = chunk[1] as u32;
            let b = chunk[2] as u32;
            let a = chunk[3] as u32;
            *out = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }

    fn present(&self, hwnd: HWND, dst_x: i32, dst_y: i32, alpha: u8) {
        if self.hdc == 0 {
            return;
        }
        unsafe {
            let pt_src = POINT { x: 0, y: 0 };
            let pt_dst = POINT { x: dst_x, y: dst_y };
            let size = SIZE {
                cx: self.width as i32,
                cy: self.height as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                HDC(self.hdc as *mut c_void),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for CachedDib {
    fn drop(&mut self) {
        self.release();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FadePhase {
    Hidden,
    Opening,
    Open,
    Closing,
}

struct PanelHost {
    hwnd: isize,
    phase: FadePhase,
    phase_start: Instant,
    progress: f32,
    scale: f32,
    tracking_mouse: bool,
    dirty_content: bool,
    pending_telemetry: bool,
    pixmap: Option<Pixmap>,
    dib: CachedDib,
    renderer: Renderer,
    state: AppState,
    last_telemetry_at: Instant,
    last_open_at: Instant,
    timer_fast: bool,
}

impl PanelHost {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut c_void)
    }

    fn set_timer_fast(&mut self, fast: bool) {
        if self.timer_fast != fast {
            self.timer_fast = fast;
            let ms = if fast {
                PANEL_TIMER_FAST_MS
            } else {
                PANEL_TIMER_IDLE_MS
            };
            unsafe {
                let _ = SetTimer(self.hwnd(), TIMER_PANEL_TICK, ms, None);
            }
        }
    }

    fn is_dragging(&self) -> bool {
        self.state.dragging_brightness
            || self.state.dragging_volume
            || self.state.dragging_dial
            || self.state.dragging_mic
            || self.state.dragging_app1
            || self.state.dragging_app2
    }

    fn slider_val_from_x(rect: RectF, px: f32) -> f32 {
        (((px - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0) * 100.0).round()
    }

    fn slider_val_from_y(rect: RectF, py: f32) -> f32 {
        ((1.0 - (py - rect.y) / rect.h.max(1.0)).clamp(0.0, 1.0) * 100.0).round()
    }

    fn update_drag(&mut self, px: f32, py: f32) {
        if self.state.dragging_brightness {
            let v = Self::slider_val_from_x(self.renderer.brightness_slider_rect, px);
            self.state.set_brightness(v);
        }
        if self.state.dragging_volume {
            let v = if self.state.view == View::Controls && self.state.skin == Skin::Deck {
                Self::slider_val_from_y(self.renderer.volume_slider_rect, py)
            } else {
                Self::slider_val_from_x(self.renderer.volume_slider_rect, px)
            };
            self.state.set_volume(v);
        }
        if self.state.dragging_mic {
            self.state.mic_volume = Self::slider_val_from_x(self.renderer.mic_slider_rect, px);
        }
        if self.state.dragging_app1 {
            self.state.app_vol_media = Self::slider_val_from_x(self.renderer.app1_slider_rect, px);
        }
        if self.state.dragging_app2 {
            self.state.app_vol_sys = Self::slider_val_from_x(self.renderer.app2_slider_rect, px);
        }
        if self.state.dragging_dial {
            let (cx, cy, _) = self.renderer.dial_center;
            let dx = px - cx;
            let dy = py - cy;
            let mut deg = dy.atan2(dx).to_degrees();
            if deg < 0.0 {
                deg += 360.0;
            }
            let rel = (deg - 135.0 + 360.0) % 360.0;
            let pct = if rel <= 270.0 {
                (rel / 270.0) * 100.0
            } else if rel > 315.0 {
                0.0
            } else {
                100.0
            };
            self.state.set_brightness(pct);
        }
        self.dirty_content = true;
    }

    fn handle_click(&mut self, px: f32, py: f32) {
        let hit = self.renderer.hit_test(px, py);

        if self.state.view == View::Display {
            let (cx, cy, r) = self.renderer.dial_center;
            let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            if dist <= r + 10.0 && dist >= 10.0 {
                self.state.dragging_dial = true;
                self.update_drag(px, py);
                return;
            }
        }

        if self.state.view == View::Sound {
            if self.renderer.mic_slider_rect.contains(px, py) {
                self.state.dragging_mic = true;
                self.update_drag(px, py);
                return;
            }
            if self.renderer.app1_slider_rect.contains(px, py) {
                self.state.dragging_app1 = true;
                self.update_drag(px, py);
                return;
            }
            if self.renderer.app2_slider_rect.contains(px, py) {
                self.state.dragging_app2 = true;
                self.update_drag(px, py);
                return;
            }
        }

        match hit {
            HoverId::Tab(v) => self.state.set_view(v),
            HoverId::BackBtn => self.state.set_view(View::Controls),
            HoverId::WifiSwitch => self.state.toggle_wifi(),
            HoverId::BtSwitch => self.state.toggle_bt(),
            HoverId::WifiRow => self.state.set_view(View::Wifi),
            HoverId::BtRow => self.state.set_view(View::Bluetooth),
            HoverId::BrightnessRow => self.state.set_view(View::Display),
            HoverId::SoundRow => self.state.set_view(View::Sound),
            HoverId::VolumeMute => self.state.toggle_mute(),
            HoverId::BrightnessSlider => {
                self.state.dragging_brightness = true;
                self.update_drag(px, py);
            }
            HoverId::VolumeSlider => {
                self.state.dragging_volume = true;
                self.update_drag(px, py);
            }
            HoverId::Quick(idx) => self.state.toggle_quick(idx),
            HoverId::ReadingBattery => self.state.set_view(View::Battery),
            HoverId::ReadingCpu | HoverId::ReadingMem | HoverId::ReadingGpu => {
                self.state.set_view(View::Hardware);
            }
            HoverId::DevicesRow => self.state.set_view(View::Devices),
            HoverId::NotifBtn => self.state.set_view(View::Notifications),
            HoverId::SettingsBtn => system::SystemBackend::open_system_settings(),
            HoverId::MediaPrev => system::SystemBackend::media_prev(),
            HoverId::MediaPlayPause => system::SystemBackend::media_play_pause(),
            HoverId::MediaNext => system::SystemBackend::media_next(),
            HoverId::ProjectBtn => system::SystemBackend::open_project(),
            HoverId::AccessibilityBtn => system::SystemBackend::open_accessibility(),
            HoverId::PhoneBtn => {
                system::SystemBackend::open_phone_link();
                self.state
                    .notifications
                    .insert(0, ("Phone Link".into(), "Launched Phone Link".into()));
            }
            HoverId::SkinChoice(idx) => {
                if let Some(skin) = Skin::ALL.get(idx) {
                    self.state.set_skin(*skin);
                }
            }
            HoverId::ThemeChoice(idx) => {
                if let Some(theme) = GlassTheme::ALL.get(idx) {
                    self.state.set_theme(*theme);
                }
            }
            HoverId::SubItem(idx) => match self.state.view {
                View::Wifi => {
                    if idx == 98 {
                        system::SystemBackend::disconnect_wifi();
                        self.state.wifi_name = "Not connected".into();
                        self.state.trigger_background_sync();
                    } else if idx == 97 {
                        self.state.trigger_background_sync();
                    } else if let Some(n) = self.state.wifi_networks.get(idx).cloned() {
                        self.state.wifi_on = true;
                        self.state.wifi_name = n.clone();
                        self.state.anim_wifi.set_target(1.0);
                        system::SystemBackend::connect_wifi(&n);
                        self.state.trigger_background_sync();
                    }
                }
                View::Sound => {
                    if idx < 2 {
                        self.state.output_idx = idx;
                    }
                }
                View::Battery => {
                    self.state.power_mode = match idx {
                        0 => PowerMode::Efficiency,
                        1 => PowerMode::Balanced,
                        _ => PowerMode::Performance,
                    };
                }
                View::Notifications if idx == 99 => {
                    self.state.notifications.clear();
                }
                View::GlassLive if (100..108).contains(&idx) => {
                    self.state.toggle_quick_slot(idx - 100);
                }
                _ => {}
            },
            HoverId::None => {}
        }
        self.dirty_content = true;
    }

    /// Render the `tiny-skia` scene only when dirty, then present with current fade alpha & slide offset.
    fn present(&mut self, screen_w: i32, screen_h: i32) {
        let pw = (PANEL_W * self.scale).round().max(1.0) as u32;
        let ph = (PANEL_H_CONTROLS * self.scale).round().max(1.0) as u32;

        if self.dirty_content
            || self.pixmap.is_none()
            || self.dib.width != pw
            || self.dib.height != ph
        {
            let need_new = self
                .pixmap
                .as_ref()
                .map(|p| p.width() != pw || p.height() != ph)
                .unwrap_or(true);
            if need_new {
                self.pixmap = Pixmap::new(pw, ph);
            }
            if !self.dib.ensure_size(pw, ph) {
                return;
            }
            if let Some(pixmap) = self.pixmap.as_mut() {
                let now = Instant::now();
                let _ = self.state.tick_animations(now);
                self.renderer.render(pixmap, &self.state, self.scale, now);
                self.dib.upload_rgba(pixmap.data());
            }
            self.dirty_content = false;
        }

        let slide_y = match self.phase {
            FadePhase::Opening => (1.0 - self.progress) * SLIDE_OPEN_PX * self.scale,
            FadePhase::Closing => (1.0 - self.progress) * SLIDE_CLOSE_PX * self.scale,
            FadePhase::Open => 0.0,
            FadePhase::Hidden => SLIDE_OPEN_PX * self.scale,
        };
        let alpha = (self.progress.clamp(0.0, 1.0) * 255.0).round() as u8;
        let dst_x = (screen_w - pw as i32 - 12).max(0);
        let dst_y = (screen_h - ph as i32 - 72 + slide_y.round() as i32).max(0);
        self.dib.present(self.hwnd(), dst_x, dst_y, alpha);
    }

    fn begin_close(&mut self) {
        if matches!(self.phase, FadePhase::Hidden | FadePhase::Closing) {
            return;
        }
        self.phase = FadePhase::Closing;
        self.phase_start = Instant::now();
        self.state.hovered = HoverId::None;
        self.set_timer_fast(true);
    }
}

static PANEL: OnceLock<Mutex<PanelHost>> = OnceLock::new();
static SCREEN_SIZE: OnceLock<(i32, i32)> = OnceLock::new();

fn screen_size() -> (i32, i32) {
    SCREEN_SIZE.get().copied().unwrap_or((1920, 1080))
}

extern "system" fn panel_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let px = (lparam.0 & 0xFFFF) as i16 as f32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut need_track = false;
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.try_lock() {
                    if !host.tracking_mouse {
                        host.tracking_mouse = true;
                        need_track = true;
                    }
                    let lx = px / host.scale;
                    let ly = py / host.scale;
                    host.state.mouse_x = lx;
                    host.state.mouse_y = ly;
                    if host.is_dragging() {
                        host.update_drag(lx, ly);
                        let (sw, sh) = screen_size();
                        host.present(sw, sh);
                    } else {
                        let next_hover = host.renderer.hit_test(lx, ly);
                        if next_hover != host.state.hovered {
                            host.state.hovered = next_hover;
                            host.dirty_content = true;
                            host.set_timer_fast(true);
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                    }
                }
            }
            if need_track {
                unsafe {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.try_lock() {
                    host.tracking_mouse = false;
                    if host.state.hovered != HoverId::None {
                        host.state.hovered = HoverId::None;
                        host.dirty_content = true;
                        host.set_timer_fast(true);
                        let (sw, sh) = screen_size();
                        host.present(sw, sh);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let px = (lparam.0 & 0xFFFF) as i16 as f32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.try_lock() {
                    let lx = px / host.scale;
                    let ly = py / host.scale;
                    host.handle_click(lx, ly);
                    host.set_timer_fast(true);
                    let (sw, sh) = screen_size();
                    host.present(sw, sh);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.try_lock() {
                    if host.state.dragging_brightness || host.state.dragging_dial {
                        host.state.flush_brightness();
                    }
                    host.state.dragging_brightness = false;
                    host.state.dragging_volume = false;
                    host.state.dragging_dial = false;
                    host.state.dragging_mic = false;
                    host.state.dragging_app1 = false;
                    host.state.dragging_app2 = false;
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.try_lock() {
                    match vk {
                        0x1B => {
                            if host.state.view != View::Controls {
                                host.state.set_view(View::Controls);
                                host.dirty_content = true;
                                let (sw, sh) = screen_size();
                                host.present(sw, sh);
                            } else {
                                host.begin_close();
                            }
                        }
                        0x44 => {
                            host.state.toggle_quick(1);
                            host.dirty_content = true;
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                        0x54 => {
                            let next = host.state.skin.next();
                            host.state.set_skin(next);
                            host.state.set_view(View::Controls);
                            host.dirty_content = true;
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                        0x31 => {
                            host.state.set_skin(Skin::Horizon);
                            host.state.set_view(View::Controls);
                            host.dirty_content = true;
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                        0x32 => {
                            host.state.set_skin(Skin::Classic);
                            host.state.set_view(View::Controls);
                            host.dirty_content = true;
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                        0x33 => {
                            host.state.set_skin(Skin::Aurora);
                            host.state.set_view(View::Controls);
                            host.dirty_content = true;
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                        0x34 => {
                            host.state.set_skin(Skin::Deck);
                            host.state.set_view(View::Controls);
                            host.dirty_content = true;
                            let (sw, sh) = screen_size();
                            host.present(sw, sh);
                        }
                        0x53 => {
                            system::SystemBackend::open_system_settings();
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE {
                if let Some(m) = PANEL.get() {
                    if let Ok(mut host) = m.try_lock() {
                        // Ignore spurious deactivate right as the panel opens.
                        if host.last_open_at.elapsed() > Duration::from_millis(120) {
                            host.begin_close();
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_PANEL_TICK {
                let mut hide_hwnd: Option<HWND> = None;
                if let Some(m) = PANEL.get() {
                    if let Ok(mut host) = m.try_lock() {
                        let now = Instant::now();
                        match host.phase {
                            FadePhase::Hidden => {}
                            FadePhase::Opening => {
                                let t = now.duration_since(host.phase_start).as_secs_f32() * 1000.0
                                    / OPEN_ANIM_MS;
                                host.progress = ease_out_quint(t);
                                if t >= 1.0 {
                                    host.progress = 1.0;
                                    host.phase = FadePhase::Open;
                                }
                                if host.pending_telemetry && t >= 0.45 {
                                    host.pending_telemetry = false;
                                    host.state.refresh_telemetry();
                                    host.last_telemetry_at = now;
                                    host.dirty_content = true;
                                }
                                let (sw, sh) = screen_size();
                                host.present(sw, sh);
                            }
                            FadePhase::Closing => {
                                let t = now.duration_since(host.phase_start).as_secs_f32() * 1000.0
                                    / CLOSE_ANIM_MS;
                                host.progress = 1.0 - ease_out_quint(t);
                                if t >= 1.0 {
                                    host.progress = 0.0;
                                    host.phase = FadePhase::Hidden;
                                    host.timer_fast = false;
                                    // Free duplicate RGBA buffer while hidden to minimize idle RAM.
                                    host.pixmap = None;
                                    hide_hwnd = Some(host.hwnd());
                                } else {
                                    let (sw, sh) = screen_size();
                                    host.present(sw, sh);
                                }
                            }
                            FadePhase::Open => {
                                let mut redraw = host.state.sync_audio_if_due(now);
                                redraw |= host.state.sync_brightness_if_due(now);
                                redraw |= host.state.poll_background_sync(now);
                                if now.duration_since(host.last_telemetry_at)
                                    >= Duration::from_secs(2)
                                {
                                    host.state.refresh_telemetry();
                                    host.last_telemetry_at = now;
                                    redraw = true;
                                }
                                let anim_active = host.state.tick_animations(now);
                                let want_fast = anim_active || host.is_dragging();
                                // Adaptive cadence: 60 FPS only during fluid transitions, ~6 Hz when settled.
                                host.set_timer_fast(want_fast);
                                if anim_active || redraw {
                                    host.dirty_content = true;
                                    let (sw, sh) = screen_size();
                                    host.present(sw, sh);
                                }
                            }
                        }
                    }
                }
                // Always call ShowWindow / KillTimer outside the mutex lock!
                if let Some(h) = hide_hwnd {
                    unsafe {
                        let _ = KillTimer(h, TIMER_PANEL_TICK);
                        let _ = ShowWindow(h, SW_HIDE);
                    }
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Initialize the integrated Control Panel RS popup window (hidden until clicked).
pub fn init_panel(screen_w: i32, screen_h: i32) {
    let _ = SCREEN_SIZE.set((screen_w, screen_h));
    if PANEL.get().is_some() {
        return;
    }

    let class_name = w!("TaskbarRS_ControlPanelClass");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(panel_wnd_proc),
        hInstance: HINSTANCE::default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name,
            w!("Control Panel RS"),
            WS_POPUP,
            screen_w - PANEL_W as i32 - 12,
            screen_h - PANEL_H_CONTROLS as i32 - 72,
            PANEL_W as i32,
            PANEL_H_CONTROLS as i32,
            None,
            None,
            None,
            None,
        )
    }) else {
        return;
    };

    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };

    let host = PanelHost {
        hwnd: hwnd.0 as isize,
        phase: FadePhase::Hidden,
        phase_start: Instant::now(),
        progress: 0.0,
        scale,
        tracking_mouse: false,
        dirty_content: true,
        pending_telemetry: false,
        pixmap: None,
        dib: CachedDib::new(),
        renderer: Renderer::new(),
        state: AppState::new(Some(true)),
        last_telemetry_at: Instant::now(),
        last_open_at: Instant::now(),
        timer_fast: false,
    };
    // Lazy-allocate pixmap/DIB and start the 60 Hz timer only when the panel is opened (0% idle CPU & minimal RAM).
    let _ = PANEL.set(Mutex::new(host));
}

/// Toggle the integrated Control Panel RS popup directly on the requested view
/// (`View::Controls` for Control Center, `View::Notifications` for Notification Center).
/// Never holds the mutex lock across `ShowWindow` / `SetForegroundWindow`.
pub fn toggle_panel(view: View) {
    let Some(m) = PANEL.get() else {
        return;
    };

    let show_hwnd: HWND;
    {
        let Ok(mut host) = m.try_lock() else {
            return;
        };

        if matches!(host.phase, FadePhase::Open | FadePhase::Opening) && host.state.view == view {
            host.begin_close();
            return;
        }

        let now = Instant::now();
        host.state.set_view(view);
        host.state.hovered = HoverId::None;
        host.state.open_at = now;
        host.dirty_content = true;
        host.pending_telemetry = true;
        host.state.trigger_background_sync();
        host.phase = FadePhase::Opening;
        host.phase_start = now;
        host.last_open_at = now;
        host.progress = 0.0;
        host.timer_fast = true;
        let (sw, sh) = screen_size();
        host.present(sw, sh);
        show_hwnd = host.hwnd();
    }

    // IMPORTANT: mutex lock is dropped here so WM_ACTIVATE can never deadlock!
    unsafe {
        let _ = SetTimer(show_hwnd, TIMER_PANEL_TICK, PANEL_TIMER_FAST_MS, None);
        let _ = ShowWindow(show_hwnd, SW_SHOW);
        let _ = SetForegroundWindow(show_hwnd);
    }
}

/// Returns true while the integrated Control Panel RS popup is open or fading.
pub fn is_panel_open() -> bool {
    PANEL
        .get()
        .and_then(|m| m.try_lock().ok())
        .map(|h| !matches!(h.phase, FadePhase::Hidden))
        .unwrap_or(false)
}

/// Sync Control Panel RS's glass material theme whenever the user switches Muelle appearance.
pub fn sync_muelle_appearance(appearance: dock_anim_core::Appearance, sys_light: bool) {
    use crate::control_panel::theme::GlassTheme;
    let Some(m) = PANEL.get() else {
        return;
    };
    let target = match appearance {
        dock_anim_core::Appearance::LiquidGlass => GlassTheme::OriginDew,
        dock_anim_core::Appearance::LiquidMist => GlassTheme::OriginMist,
        dock_anim_core::Appearance::Frosted => {
            if sys_light {
                GlassTheme::Laekjavik
            } else {
                GlassTheme::AlaskanAurora
            }
        }
        dock_anim_core::Appearance::Clear => GlassTheme::RainPane,
        dock_anim_core::Appearance::Dark => GlassTheme::Midnight,
        dock_anim_core::Appearance::Light => GlassTheme::Daylight,
        dock_anim_core::Appearance::Auto => {
            if sys_light {
                GlassTheme::OriginDew
            } else {
                GlassTheme::OriginMist
            }
        }
    };
    if let Ok(mut host) = m.try_lock() {
        host.state.theme = target;
        host.state.dark_mode = target.is_dark();
        host.dirty_content = true;
        if !matches!(host.phase, FadePhase::Hidden) {
            let (sw, sh) = screen_size();
            host.present(sw, sh);
        }
    }
}
