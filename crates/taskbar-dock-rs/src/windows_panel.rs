//! Integrated Glassline Horizon **Control Panel RS** popup window for Windows 11.
//!
//! Renders the full `Control-Panel-RS` (`Renderer` + `AppState` + all 4 skins + 6 themes +
//! real-time Windows audio/brightness/CPU/RAM/GPU/battery telemetry) directly inside
//! `TaskbarRS.exe` as a frameless rounded popup anchored right above the bottom-right
//! Control Center & Notification Center pill.

use crate::control_panel::render::{RectF, Renderer};
use crate::control_panel::state::{AppState, HoverId, PowerMode, View};
use crate::control_panel::system;
use crate::control_panel::theme::{GlassTheme, Skin, PANEL_H_CONTROLS, PANEL_RADIUS, PANEL_W};
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetTimer, ShowWindow, UpdateLayeredWindow, IDC_ARROW, SW_HIDE, SW_SHOW,
    ULW_ALPHA, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_PANEL_TICK: usize = 201;
const WA_INACTIVE: usize = 0;

struct PanelHost {
    hwnd: isize,
    visible: bool,
    scale: f32,
    pixmap: Option<Pixmap>,
    renderer: Renderer,
    state: AppState,
    last_telemetry_at: Instant,
}

impl PanelHost {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut c_void)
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
                    if let Some(n) = self.state.wifi_networks.get(idx).cloned() {
                        self.state.wifi_on = true;
                        self.state.wifi_name = n;
                        self.state.anim_wifi.set_target(1.0);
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
                _ => {}
            },
            HoverId::None => {}
        }
    }

    fn render_and_present(&mut self, screen_w: i32, screen_h: i32) {
        let pw = (PANEL_W * self.scale).round().max(1.0) as u32;
        let ph = (PANEL_H_CONTROLS * self.scale).round().max(1.0) as u32;

        let need_new = self
            .pixmap
            .as_ref()
            .map(|p| p.width() != pw || p.height() != ph)
            .unwrap_or(true);
        if need_new {
            self.pixmap = Pixmap::new(pw, ph);
        }

        let now = Instant::now();
        let _ = self.state.tick_animations(now);

        let Some(pixmap) = self.pixmap.as_mut() else {
            return;
        };
        self.renderer.render(pixmap, &self.state, self.scale, now);

        let src = pixmap.data();
        let dst_x = (screen_w - pw as i32 - 12).max(0);
        let dst_y = (screen_h - ph as i32 - 72).max(0);

        unsafe {
            let hdc_mem = CreateCompatibleDC(None);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: pw as i32,
                    biHeight: -(ph as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(hdc_mem, &bi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(hdc_mem);
                return;
            };
            if !bits.is_null() {
                let dst = std::slice::from_raw_parts_mut(bits as *mut u32, (pw * ph) as usize);
                // Convert tiny-skia premultiplied RGBA -> Windows premultiplied BGRA.
                for (out, chunk) in dst.iter_mut().zip(src.chunks_exact(4)) {
                    let r = chunk[0] as u32;
                    let g = chunk[1] as u32;
                    let b = chunk[2] as u32;
                    let a = chunk[3] as u32;
                    *out = (a << 24) | (r << 16) | (g << 8) | b;
                }

                let old = SelectObject(hdc_mem, dib);
                let pt_src = POINT { x: 0, y: 0 };
                let pt_dst = POINT { x: dst_x, y: dst_y };
                let size = SIZE {
                    cx: pw as i32,
                    cy: ph as i32,
                };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd(),
                    None,
                    Some(&pt_dst),
                    Some(&size),
                    hdc_mem,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                let _ = SelectObject(hdc_mem, old);
            }
            let _ = DeleteObject(dib);
            let _ = DeleteDC(hdc_mem);
        }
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
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.lock() {
                    let lx = px / host.scale;
                    let ly = py / host.scale;
                    host.state.mouse_x = lx;
                    host.state.mouse_y = ly;
                    if host.state.dragging_brightness
                        || host.state.dragging_volume
                        || host.state.dragging_dial
                        || host.state.dragging_mic
                        || host.state.dragging_app1
                        || host.state.dragging_app2
                    {
                        host.update_drag(lx, ly);
                        let (sw, sh) = screen_size();
                        host.render_and_present(sw, sh);
                    } else {
                        let next_hover = host.renderer.hit_test(lx, ly);
                        if next_hover != host.state.hovered {
                            host.state.hovered = next_hover;
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let px = (lparam.0 & 0xFFFF) as i16 as f32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.lock() {
                    let lx = px / host.scale;
                    let ly = py / host.scale;
                    host.handle_click(lx, ly);
                    let (sw, sh) = screen_size();
                    host.render_and_present(sw, sh);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(m) = PANEL.get() {
                if let Ok(mut host) = m.lock() {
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
                if let Ok(mut host) = m.lock() {
                    match vk {
                        0x1B => {
                            // Escape
                            if host.state.view != View::Controls {
                                host.state.set_view(View::Controls);
                                let (sw, sh) = screen_size();
                                host.render_and_present(sw, sh);
                            } else {
                                host.visible = false;
                                unsafe {
                                    let _ = ShowWindow(hwnd, SW_HIDE);
                                }
                            }
                        }
                        0x44 => {
                            // D = Dark mode
                            host.state.toggle_quick(1);
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
                        }
                        0x54 => {
                            // T = Cycle skin
                            let next = host.state.skin.next();
                            host.state.set_skin(next);
                            host.state.set_view(View::Controls);
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
                        }
                        0x31 => {
                            host.state.set_skin(Skin::Horizon);
                            host.state.set_view(View::Controls);
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
                        }
                        0x32 => {
                            host.state.set_skin(Skin::Classic);
                            host.state.set_view(View::Controls);
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
                        }
                        0x33 => {
                            host.state.set_skin(Skin::Aurora);
                            host.state.set_view(View::Controls);
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
                        }
                        0x34 => {
                            host.state.set_skin(Skin::Deck);
                            host.state.set_view(View::Controls);
                            let (sw, sh) = screen_size();
                            host.render_and_present(sw, sh);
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
                    if let Ok(mut host) = m.lock() {
                        if host.visible {
                            host.visible = false;
                            unsafe {
                                let _ = ShowWindow(hwnd, SW_HIDE);
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_PANEL_TICK {
                if let Some(m) = PANEL.get() {
                    if let Ok(mut host) = m.lock() {
                        if host.visible {
                            let now = Instant::now();
                            let mut redraw = host.state.sync_audio_if_due(now);
                            redraw |= host.state.poll_background_sync(now);
                            if now.duration_since(host.last_telemetry_at) >= Duration::from_secs(2)
                            {
                                host.state.refresh_telemetry();
                                host.last_telemetry_at = now;
                                redraw = true;
                            }
                            if host.state.tick_animations(now) || redraw {
                                let (sw, sh) = screen_size();
                                host.render_and_present(sw, sh);
                            }
                        }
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
    let radius = (PANEL_RADIUS * scale).round() as i32;
    system::configure_windows_panel(
        hwnd.0 as isize,
        (PANEL_W * scale).round() as i32,
        (PANEL_H_CONTROLS * scale).round() as i32,
        radius,
    );

    let host = PanelHost {
        hwnd: hwnd.0 as isize,
        visible: false,
        scale,
        pixmap: None,
        renderer: Renderer::new(),
        state: AppState::new(Some(true)),
        last_telemetry_at: Instant::now(),
    };

    unsafe {
        let _ = SetTimer(hwnd, TIMER_PANEL_TICK, 33, None);
    }

    let _ = PANEL.set(Mutex::new(host));
}

/// Toggle the integrated Control Panel RS popup directly on the requested view
/// (`View::Controls` for Control Center, `View::Notifications` for Notification Center).
pub fn toggle_panel(view: View) {
    let Some(m) = PANEL.get() else {
        return;
    };
    let Ok(mut host) = m.lock() else {
        return;
    };

    if host.visible && host.state.view == view {
        host.visible = false;
        unsafe {
            let _ = ShowWindow(host.hwnd(), SW_HIDE);
        }
        return;
    }

    host.state.set_view(view);
    host.state.refresh_telemetry();
    let (sw, sh) = screen_size();
    host.render_and_present(sw, sh);
    host.visible = true;
    unsafe {
        let _ = ShowWindow(host.hwnd(), SW_SHOW);
        let _ = SetForegroundWindow(host.hwnd());
    }
}
