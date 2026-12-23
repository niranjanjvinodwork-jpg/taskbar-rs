//! Windows 11 `explorer.exe` / `Taskbar.View.dll` integration layer.
//!
//! This module mirrors `taskbar-dock-animation-plus.wh.cpp`'s tray discovery,
//! multi-monitor thread safety, and edge detection using the `windows` crate.
//! It keeps all native OS icons intact by applying only `RenderTransform`
//! (`waveScale`, `waveTranslate`, `bounceScale`, `bounceTranslate`) and wrapping
//! the apps host plus bottom-right Control Center & Notification Center in
//! translucent pill containers.

use crate::TaskbarDockEngine;
use dock_anim_core::{DockSettings, TaskbarEdge};
use std::sync::{Mutex, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowRect, GetWindowThreadProcessId,
};

static ENGINE: OnceLock<Mutex<TaskbarDockEngine>> = OnceLock::new();

fn engine() -> &'static Mutex<TaskbarDockEngine> {
    ENGINE.get_or_init(|| Mutex::new(TaskbarDockEngine::new(DockSettings::default())))
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Port of `GetCurrentThreadTrayWindow` supporting primary and secondary monitors.
pub fn find_tray_window_for_thread(current_thread_id: u32) -> Option<HWND> {
    let primary_cls = wide_null("Shell_TrayWnd");
    let primary = unsafe { FindWindowW(PCWSTR(primary_cls.as_ptr()), PCWSTR::null()) }.ok();
    if let Some(hwnd) = primary {
        let tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
        if tid == current_thread_id {
            return Some(hwnd);
        }
    }

    let sec_cls = wide_null("Shell_SecondaryTrayWnd");
    let mut prev = HWND::default();
    while let Ok(sec) =
        unsafe { FindWindowExW(HWND::default(), prev, PCWSTR(sec_cls.as_ptr()), PCWSTR::null()) }
    {
        if sec.0.is_null() {
            break;
        }
        let tid = unsafe { GetWindowThreadProcessId(sec, None) };
        if tid == current_thread_id {
            return Some(sec);
        }
        prev = sec;
    }

    primary
}

/// Port of `UpdateTaskbarEdge` for Bottom, Top, Left, and Right placements.
pub fn detect_taskbar_edge(hwnd: HWND) -> TaskbarEdge {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return TaskbarEdge::Bottom;
    }

    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };

    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        if width < height {
            let mid_x = mi.rcMonitor.left + (mi.rcMonitor.right - mi.rcMonitor.left) / 2;
            if rect.left <= mid_x {
                TaskbarEdge::Left
            } else {
                TaskbarEdge::Right
            }
        } else {
            let mid_y = mi.rcMonitor.top + (mi.rcMonitor.bottom - mi.rcMonitor.top) / 2;
            if rect.top <= mid_y {
                TaskbarEdge::Top
            } else {
                TaskbarEdge::Bottom
            }
        }
    } else if width < height {
        TaskbarEdge::Left
    } else {
        TaskbarEdge::Bottom
    }
}

/// C ABI entry point called when the Rust DLL is loaded into the taskbar host / Windhawk bridge.
#[no_mangle]
pub extern "C" fn taskbar_dock_init() -> bool {
    let _ = engine();
    true
}

/// C ABI entry point to push updated settings without restarting `explorer.exe`.
#[no_mangle]
pub extern "C" fn taskbar_dock_reset() {
    if let Ok(mut guard) = engine().lock() {
        for ctx in guard.monitors.values_mut() {
            for item in &mut ctx.apps_state.items {
                item.reset();
            }
            for item in &mut ctx.tray_state.items {
                item.reset();
            }
        }
    }
}
