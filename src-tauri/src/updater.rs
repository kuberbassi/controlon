//! Signed GitHub Releases auto-updater coordinator built on `tauri-plugin-updater`.

use crate::{host::HostService, AppState};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

const RELEASES_PAGE: &str = "https://github.com/kuberbassi/controlon/releases/latest";

static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
static TRAY_STATUS_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub notes: String,
    pub release_url: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub status: String,
    pub message: String,
    pub info: Option<UpdateInfo>,
}

struct UpdateBusyGuard;

impl UpdateBusyGuard {
    fn try_acquire() -> Option<Self> {
        UPDATE_BUSY
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for UpdateBusyGuard {
    fn drop(&mut self) {
        UPDATE_BUSY.store(false, Ordering::SeqCst);
    }
}

fn idle_tray_label(cached: Option<&UpdateInfo>) -> String {
    match cached {
        Some(info) if info.update_available => {
            format!("Install Update (v{})", info.latest_version)
        }
        _ => "Check for Updates".to_owned(),
    }
}

fn update_tray_label(app: &AppHandle, text: &str, enabled: bool) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(guard) = state.tray_check_update_item.lock() {
            if let Some(item) = guard.as_ref() {
                let item = item.clone();
                let text = text.to_owned();
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = item.set_text(text);
                    let _ = item.set_enabled(enabled);
                });
            }
        }
    }
}

fn schedule_tray_reset(app: AppHandle) {
    let gen = TRAY_STATUS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        if TRAY_STATUS_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let cached = app
            .try_state::<AppState>()
            .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()));
        let label = idle_tray_label(cached.as_ref());
        update_tray_label(&app, &label, true);
    });
}

fn build_updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    let before_exit_app = app.clone();
    app.updater_builder()
        .on_before_exit(move || {
            if let Some(state) = before_exit_app.try_state::<AppState>() {
                state.quit.store(true, Ordering::Release);
            }
            if let Some(host) = before_exit_app.try_state::<HostService>() {
                host.shutdown();
            }
            before_exit_app.cleanup_before_exit();
        })
        .build()
        .map_err(|error| format!("Updater is not configured: {error}"))
}

async fn download_and_install_update(
    app: &AppHandle,
    update: tauri_plugin_updater::Update,
) -> Result<(), String> {
    let version = update.version.clone();
    TRAY_STATUS_GEN.fetch_add(1, Ordering::SeqCst);
    let _ = app.emit("update-installing", true);
    update_tray_label(app, &format!("Downloading v{version}… 0%"), false);
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: "downloading".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            percent: 0,
        },
    );

    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut last_tray_bucket: i16 = -1;
    let app_chunk = app.clone();
    let app_finish = app.clone();
    let version_chunk = version.clone();
    let version_finish = version.clone();

    let bytes = match update
        .download(
            move |chunk_len, content_len| {
                downloaded = downloaded.saturating_add(chunk_len as u64);
                let total = content_len.unwrap_or(0);
                if last_emit.elapsed() >= Duration::from_millis(100) {
                    last_emit = Instant::now();
                    let pct = if total > 0 {
                        ((downloaded as f64 / total as f64) * 96.0).min(96.0) as u8
                    } else {
                        0
                    };
                    let bucket = (pct / 10) as i16;
                    if bucket > last_tray_bucket {
                        last_tray_bucket = bucket;
                        update_tray_label(
                            &app_chunk,
                            &format!("Downloading v{version_chunk}… {pct}%"),
                            false,
                        );
                    }
                    let _ = app_chunk.emit(
                        "update-progress",
                        UpdateProgress {
                            stage: "downloading".into(),
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                            percent: pct,
                        },
                    );
                }
            },
            move || {
                update_tray_label(&app_finish, &format!("Verifying v{version_finish}…"), false);
                let _ = app_finish.emit(
                    "update-progress",
                    UpdateProgress {
                        stage: "verifying".into(),
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        percent: 98,
                    },
                );
            },
        )
        .await
    {
        Ok(bytes) => bytes,
        Err(error) => {
            let msg = format!("Update v{version} download failed: {error}");
            let _ = app.emit("update-installing", false);
            let _ = app.emit("update-error", msg.clone());
            let cached = app
                .try_state::<AppState>()
                .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()));
            update_tray_label(app, &idle_tray_label(cached.as_ref()), true);
            return Err(msg);
        }
    };

    update_tray_label(app, &format!("Installing v{version}…"), false);
    let _ = app.emit(
        "update-progress",
        UpdateProgress {
            stage: "installing".into(),
            downloaded_bytes: bytes.len() as u64,
            total_bytes: bytes.len() as u64,
            percent: 100,
        },
    );

    if let Err(error) = update.install(bytes) {
        let msg = format!("Update v{version} installation failed: {error}");
        let _ = app.emit("update-installing", false);
        let _ = app.emit("update-error", msg.clone());
        let cached = app
            .try_state::<AppState>()
            .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()));
        update_tray_label(app, &idle_tray_label(cached.as_ref()), true);
        return Err(msg);
    }

    Ok(())
}

pub async fn run_check_or_install(
    app: &AppHandle,
    install: bool,
    surface_errors: bool,
) -> Result<UpdateCheckResult, String> {
    let _guard = UpdateBusyGuard::try_acquire()
        .ok_or_else(|| "An update check or installation is already running.".to_owned())?;

    let current_version = app.package_info().version.to_string();
    TRAY_STATUS_GEN.fetch_add(1, Ordering::SeqCst);
    let _ = app.emit("update-checking", true);
    update_tray_label(app, "Checking for Updates…", false);

    let updater = match build_updater(app) {
        Ok(u) => u,
        Err(err) => {
            let _ = app.emit("update-checking", false);
            if surface_errors {
                let _ = app.emit("update-error", err.clone());
                update_tray_label(app, "Update Check Failed", true);
                schedule_tray_reset(app.clone());
            } else {
                let cached = app
                    .try_state::<AppState>()
                    .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()));
                update_tray_label(app, &idle_tray_label(cached.as_ref()), true);
            }
            return Err(err);
        }
    };

    let check_res = updater
        .check()
        .await
        .map_err(|error| format!("Could not check GitHub Releases: {error}"));
    let _ = app.emit("update-checking", false);

    let maybe_update = match check_res {
        Ok(u) => u,
        Err(err) => {
            if surface_errors {
                let _ = app.emit("update-error", err.clone());
                update_tray_label(app, "Update Check Failed", true);
                schedule_tray_reset(app.clone());
            } else {
                let cached = app
                    .try_state::<AppState>()
                    .and_then(|st| st.latest_update.lock().ok().and_then(|g| g.clone()));
                update_tray_label(app, &idle_tray_label(cached.as_ref()), true);
            }
            return Err(err);
        }
    };

    let Some(update) = maybe_update else {
        if let Some(state) = app.try_state::<AppState>() {
            if let Ok(mut guard) = state.latest_update.lock() {
                *guard = None;
            }
        }
        let _ = app.emit("update-checked", Option::<UpdateInfo>::None);
        if surface_errors {
            update_tray_label(app, &format!("Up to date (v{current_version})"), true);
            schedule_tray_reset(app.clone());
        } else {
            update_tray_label(app, "Check for Updates", true);
        }
        return Ok(UpdateCheckResult {
            status: "up-to-date".into(),
            message: "You are on the latest version.".into(),
            info: None,
        });
    };

    let info = UpdateInfo {
        current_version,
        latest_version: update.version.clone(),
        update_available: true,
        notes: update.body.clone().unwrap_or_default(),
        release_url: RELEASES_PAGE.to_owned(),
    };
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut guard) = state.latest_update.lock() {
            *guard = Some(info.clone());
        }
    }
    let _ = app.emit("update-checked", Some(info.clone()));
    let _ = app.emit("update-available", info.clone());

    if !install {
        update_tray_label(app, &idle_tray_label(Some(&info)), true);
        return Ok(UpdateCheckResult {
            status: "available".into(),
            message: format!(
                "Update v{} is available on GitHub Releases.",
                info.latest_version
            ),
            info: Some(info),
        });
    }

    download_and_install_update(app, update).await?;
    Ok(UpdateCheckResult {
        status: "installing".into(),
        message: format!("Installing update v{}…", info.latest_version),
        info: Some(info),
    })
}

pub fn spawn_background_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        loop {
            let (auto_check, auto_install) = app
                .try_state::<AppState>()
                .and_then(|st| {
                    st.settings
                        .lock()
                        .ok()
                        .map(|s| (s.auto_check_updates, s.install_updates_on_restart))
                })
                .unwrap_or((false, false));
            if auto_check {
                let is_idle = app
                    .try_state::<HostService>()
                    .map(|h| h.connected_count() == 0)
                    .unwrap_or(true);
                let should_install = auto_install && is_idle;
                let _ = run_check_or_install(&app, should_install, false).await;
            }
            tokio::time::sleep(Duration::from_secs(6 * 60 * 60)).await;
        }
    });
}
