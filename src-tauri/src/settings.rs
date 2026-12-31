use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn default_host_port() -> u16 {
    39137
}

fn default_bind_address() -> String {
    "0.0.0.0".to_owned()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub start_with_windows: bool,
    pub start_in_tray: bool,
    pub close_to_tray: bool,
    pub reduce_activity_when_idle: bool,
    pub portable_settings: bool,
    pub auto_update: bool,
    pub theme: String,
    #[serde(default = "default_host_port")]
    pub host_port: u16,
    #[serde(default = "default_bind_address")]
    pub bind_address: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            start_with_windows: true,
            start_in_tray: true,
            close_to_tray: true,
            reduce_activity_when_idle: true,
            portable_settings: false,
            auto_update: true,
            theme: "light".to_owned(),
            host_port: default_host_port(),
            bind_address: default_bind_address(),
        }
    }
}

pub fn portable_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("controlon-data")))
}

pub fn active_data_dir(app_data_dir: &Path) -> PathBuf {
    if let Some(portable) = portable_dir() {
        if portable.join("controlon-portable.flag").exists() {
            return portable;
        }
    }
    app_data_dir.to_path_buf()
}

pub fn load(app_data_dir: &Path) -> AppSettings {
    let dir = active_data_dir(app_data_dir);
    let path = dir.join("settings.json");
    let mut settings = fs::read_to_string(&path)
        .ok()
        .and_then(|json| serde_json::from_str::<AppSettings>(&json).ok())
        .unwrap_or_default();
    if let Some(portable) = portable_dir() {
        settings.portable_settings = portable.join("controlon-portable.flag").exists();
    }
    settings
}

pub fn save(app_data_dir: &Path, settings: &AppSettings) -> Result<PathBuf, String> {
    let target_dir = if settings.portable_settings {
        let portable =
            portable_dir().ok_or_else(|| "Portable folder could not be resolved.".to_owned())?;
        fs::create_dir_all(&portable).map_err(|error| {
            format!("Portable folder next to ControlON is not writable: {error}")
        })?;
        fs::write(portable.join("controlon-portable.flag"), b"1")
            .map_err(|error| format!("Could not enable portable settings: {error}"))?;
        migrate_files(app_data_dir, &portable);
        portable
    } else {
        if let Some(portable) = portable_dir() {
            let flag = portable.join("controlon-portable.flag");
            if flag.exists() {
                migrate_files(&portable, app_data_dir);
                let _ = fs::remove_file(flag);
            }
        }
        fs::create_dir_all(app_data_dir)
            .map_err(|error| format!("Could not create app data folder: {error}"))?;
        app_data_dir.to_path_buf()
    };

    let json = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    let tmp = target_dir.join("settings.tmp");
    fs::write(&tmp, json).map_err(|error| format!("Could not save settings: {error}"))?;
    fs::rename(&tmp, target_dir.join("settings.json"))
        .map_err(|error| format!("Could not replace settings file: {error}"))?;
    Ok(target_dir)
}

fn migrate_files(from_dir: &Path, to_dir: &Path) {
    if from_dir == to_dir {
        return;
    }
    let _ = fs::create_dir_all(to_dir);
    for name in ["pairings.json", "paired-phones.dpapi", "settings.json"] {
        let src = from_dir.join(name);
        let dst = to_dir.join(name);
        if src.exists() && !dst.exists() {
            let _ = fs::copy(&src, &dst);
        }
    }
}
