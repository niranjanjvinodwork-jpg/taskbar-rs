# Taskbar RS

A single-file Windows 11 macOS-style dock rebuilt in Rust from **Windhawk's Taskbar Dock Animation Plus (v2.0.1)**.

## Features
- **Single standalone file**: `TaskbarRS.exe` — no extra `.dll`, no `.toml` required, no Windhawk setup needed.
- **Exact Windows 11 app icons**: enumerates all running windows (`EnumWindows`) and pinned taskbar shortcuts (`.lnk`), extracting each app's real native `HICON` directly from Windows (`WM_GETICON` / `GCLP_HICON` / `SHGetFileInfoW`).
- **60 FPS macOS-style hover magnification**: Cosine falloff wave (`155%` max scale, `130px` radius, `65%` neighbor spacing), smooth upward lift, dynamic glass pill expansion, idle breathing bounce, and floating app tooltip.
- **Apps Dock Pill**: floating translucent rounded glass pill at bottom center with active/running app indicator dots.
- **Bottom-Right Control Center & Notification Center Pill**: live Wi-Fi / Volume / Battery (`Win + A` opens real Windows 11 Quick Settings) and live Clock / Date / Bell (`Win + N` opens real Windows 11 Notification Center), switchable between unified and split pills.
- **Safe native taskbar handling**: hides the stock taskbar while running and automatically restores it on exit, right-click → **Exit Taskbar RS**, `Ctrl + Alt + Q`, or crash/panic.

## Controls
- **Left-click app**: launch (if pinned & closed), focus/restore, or minimize (if already active).
- **Middle-click app**: close window.
- **Left-click Control Center** (Wi-Fi / Volume / Battery): opens Windows 11 Quick Settings (`Win + A`).
- **Left-click Notification Center** (Clock / Date / Bell): opens Windows 11 Notification Center (`Win + N`).
- **Right-click dock**: menu to show/hide native taskbar, toggle unified/split tray pill, refresh apps, or exit.
- **Keyboard shortcut**: `Ctrl + Alt + Q` exits and restores the native taskbar.

## Build (Windows only)
```powershell
cargo build --release --bin TaskbarRS
```
Outputs `target\release\TaskbarRS.exe`. Prebuilt Windows artifacts are produced automatically in **GitHub Actions** under `TaskbarRS-windows-x64`.
