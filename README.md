# Taskbar RS

A Rust rebuild of **Windhawk's Taskbar Dock Animation Plus (v2.0.1)** (`ramensoftware/windhawk-mods/mods/taskbar-dock-animation-plus.wh.cpp`), featuring:

- **Every app & system button supported**: `exclude_system_buttons_mode = "AnimateAll"` by default.
- **Exact native icons preserved**: never replaces or redraws icons; applies the 4-stage `TransformGroup` (`waveScale`, `waveTranslate`, `bounceScale`, `bounceTranslate`) directly to the native elements.
- **Apps Dock Pill**: floating translucent glass pill wrapping the taskbar apps area that expands dynamically as icons magnify on hover.
- **Bottom-Right Control Center & Notification Center Pill**: wraps `SystemTray.OmniButton#ControlCenterButton` and `SystemTray.OmniButton#NotificationCenterButton` (unified or split pill) with hover magnification.
- **All 4 taskbar placements**: Bottom, Top, Left, and Right, with multi-monitor support.

## Workspace layout

- `crates/dock-anim-core`: Pure Rust animation engine (Cosine/Linear/Exponential curves, spacing displacement, exponential lerp, smooth idle breathing wave, FNV-1a dirty check, button classifier, and dynamic pill geometry).
- `crates/taskbar-dock-rs`: Multi-monitor engine, TOML config loader, Windows 11 integration layer (`#[cfg(windows)]`), `cdylib` exports, and `taskbar-dock` CLI.

## Commands

```bash
# Run unit tests
cargo test

# Simulate a hover frame and see computed scales + dock pill expansion
cargo run -- simulate

# List Windows 11 XAML targets
cargo run -- targets

# Build the Windows DLL (on Windows, or with the MSVC target installed)
cargo build --release --target x86_64-pc-windows-msvc -p taskbar-dock-rs
```

## Notes

Because this project was generated and verified on Linux (`x86_64-unknown-linux-gnu`), `dock-anim-core`, the multi-monitor engine, and the `taskbar-dock` CLI compile and pass all tests locally. The `#[cfg(windows)]` `cdylib` module uses the `windows` crate for `Shell_TrayWnd` / `Shell_SecondaryTrayWnd` discovery and edge detection; injecting into `explorer.exe` / `Taskbar.View.dll` requires building on Windows 11 (or cross-compiling with an MSVC/MinGW Windows toolchain).
