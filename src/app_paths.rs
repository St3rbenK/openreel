//! Local configuration paths: autosave and recent projects.
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("OpenReel");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("OpenReel");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("openreel");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("openreel");
    }
    std::env::temp_dir().join("openreel")
}

pub fn autosave_path() -> PathBuf {
    config_dir().join("autosave.openreel.json")
}

pub fn recent_path() -> PathBuf {
    config_dir().join("recent.json")
}

pub fn load_recent() -> Vec<PathBuf> {
    let path = recent_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let list: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    list.into_iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect()
}

pub fn save_recent(paths: &[PathBuf]) {
    let dir = config_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let list: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    if let Ok(text) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(recent_path(), text);
    }
}
