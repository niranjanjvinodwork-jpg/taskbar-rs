#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    if let Err(err) = taskbar_dock_rs::windows::run_windows_dock() {
        eprintln!("Taskbar RS error: {err}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    use dock_anim_core::{DockSettings, TaskbarEdge};
    use taskbar_dock_rs::TaskbarDockEngine;

    let settings = DockSettings::default();
    let mut engine = TaskbarDockEngine::new(settings.clone());
    let ctx = engine.monitor_mut(0, TaskbarEdge::Bottom);
    ctx.upsert_native_item(
        &settings,
        1,
        "Taskbar.TaskListButton",
        "Browser",
        "Appid:Browser",
        564.0,
        44.0,
    );
    ctx.apps_state.on_pointer_moved(564.0);
    ctx.tick(&settings, 160.0);
    println!("Taskbar RS targets Windows 11 (TaskbarRS.exe).");
    println!(
        "Simulated peak hover scale: {:.3}x",
        ctx.apps_state.items[0].transform.wave_scale
    );
}
