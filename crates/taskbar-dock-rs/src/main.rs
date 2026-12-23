use dock_anim_core::{DockSettings, TaskbarEdge};
use std::env;
use std::path::PathBuf;
use taskbar_dock_rs::{
    config::{load_settings_from_path, write_default_settings},
    TaskbarDockEngine, XAML_APPS_HOST_SELECTORS, XAML_CONTROL_CENTER_SELECTOR,
    XAML_NOTIFICATION_CENTER_SELECTOR, XAML_TRAY_STACK_SELECTOR,
};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("simulate");

    match cmd {
        "init-config" => {
            let path = PathBuf::from(args.get(1).map(String::as_str).unwrap_or("config.toml"));
            if let Err(err) = write_default_settings(&path) {
                eprintln!("error: {err}");
                std::process::exit(1);
            }
            println!("Wrote default config to {}", path.display());
        }
        "validate" => {
            let path = PathBuf::from(args.get(1).map(String::as_str).unwrap_or("config.toml"));
            match load_settings_from_path(&path) {
                Ok(s) => {
                    println!("Config OK: {:?}", s.animation_type);
                    println!("  max_scale_pct: {}", s.max_scale_pct);
                    println!("  effect_radius: {} px", s.effect_radius);
                    println!("  preserve_native_icons: {}", s.preserve_native_icons);
                    println!("  apps_pill.enabled: {}", s.apps_pill.enabled);
                    println!(
                        "  tray_pill.enabled: {} (unified={})",
                        s.tray_pill.pill.enabled, s.tray_pill.unified_pill
                    );
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    std::process::exit(1);
                }
            }
        }
        "targets" => {
            println!("Windows 11 XAML Targets (native icons preserved verbatim):");
            for selector in XAML_APPS_HOST_SELECTORS {
                println!("  [apps pill] {selector}");
            }
            println!("  [tray host] {XAML_TRAY_STACK_SELECTOR}");
            println!("  [control center] {XAML_CONTROL_CENTER_SELECTOR}");
            println!("  [notification center] {XAML_NOTIFICATION_CENTER_SELECTOR}");
        }
        "simulate" => {
            let settings = DockSettings::default();
            let mut engine = TaskbarDockEngine::new(settings.clone());
            let ctx = engine.monitor_mut(0, TaskbarEdge::Bottom);

            let apps = [
                ("Start", "StartButton", 420.0),
                ("Search", "SearchButton", 468.0),
                ("File Explorer", "Appid:Microsoft.Windows.Explorer", 516.0),
                ("Browser", "Appid:Browser", 564.0),
                ("VS Code", "Appid:Microsoft.VisualStudioCode", 612.0),
                ("Terminal", "Appid:Microsoft.WindowsTerminal", 660.0),
            ];
            for (i, (name, aid, x)) in apps.iter().enumerate() {
                ctx.upsert_native_item(
                    &settings,
                    (i + 1) as u64,
                    "Taskbar.TaskListButton",
                    name,
                    aid,
                    *x,
                    44.0,
                );
            }

            ctx.upsert_native_item(
                &settings,
                100,
                "SystemTray.OmniButton",
                "Quick Settings",
                "ControlCenterButton",
                1750.0,
                78.0,
            );
            ctx.upsert_native_item(
                &settings,
                101,
                "SystemTray.OmniButton",
                "Notifications & Clock",
                "NotificationCenterButton",
                1845.0,
                96.0,
            );

            ctx.apps_state.on_pointer_moved(564.0);
            ctx.tray_state.on_pointer_moved(1750.0);
            for _ in 0..12 {
                ctx.tick(&settings, 16.6);
            }

            let frame = ctx.compute_pill_frame(
                &settings,
                (398.0, 8.0, 284.0, 40.0),
                (1711.0, 8.0, 78.0, 40.0),
                (1797.0, 8.0, 96.0, 40.0),
            );

            println!("Simulated hover at Browser (x=564) and Control Center (x=1750):");
            for item in &ctx.apps_state.items {
                println!(
                    "  app#{:<2} scale={:.3}x tx={:+.2}px",
                    item.id, item.transform.wave_scale, item.transform.wave_translate_x
                );
            }
            for item in &ctx.tray_state.items {
                println!(
                    "  tray#{} scale={:.3}x tx={:+.2}px",
                    item.id, item.transform.wave_scale, item.transform.wave_translate_x
                );
            }
            if let Some(p) = frame.apps_pill {
                println!(
                    "  apps_pill: x={:.1} w={:.1} h={:.1} r={:.1} (+{:.1}px expanded)",
                    p.x, p.width, p.height, p.corner_radius, p.expansion
                );
            }
            if let Some(p) = frame.tray_pill {
                println!(
                    "  tray_pill (Control+Notification): x={:.1} w={:.1} h={:.1} r={:.1} (+{:.1}px expanded)",
                    p.x, p.width, p.height, p.corner_radius, p.expansion
                );
            }
        }
        other => {
            eprintln!("Unknown command: {other}");
            eprintln!("Usage: taskbar-dock [simulate|targets|init-config [path]|validate [path]]");
            std::process::exit(1);
        }
    }
}
