use dock_anim_core::DockSettings;
use std::fs;
use std::path::Path;

pub fn load_settings_from_path(path: &Path) -> Result<DockSettings, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read config '{}': {e}", path.display()))?;
    let parsed: DockSettings = toml::from_str(&raw)
        .map_err(|e| format!("failed to parse TOML '{}': {e}", path.display()))?;
    Ok(parsed.sanitized())
}

pub fn write_default_settings(path: &Path) -> Result<(), String> {
    let defaults = DockSettings::default();
    let toml_text = toml::to_string_pretty(&defaults)
        .map_err(|e| format!("failed to serialize default settings: {e}"))?;
    fs::write(path, toml_text)
        .map_err(|e| format!("failed to write config '{}': {e}", path.display()))
}
