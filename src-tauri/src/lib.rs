mod host;
mod secret_store;
mod settings;
mod startup;
mod updater;
mod webview_opt;

use host::{HostService, HostStatus, PairingInfo};
use serde::Serialize;
use settings::AppSettings;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder, WindowEvent,
};

static MAIN_MINIMIZED: AtomicBool = AtomicBool::new(false);
static MAIN_SPAWNING: AtomicBool = AtomicBool::new(false);
static OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);
static APP_READY: AtomicBool = AtomicBool::new(false);

pub struct AppState {
    pub quit: AtomicBool,
    pub close_to_tray: AtomicBool,
    pub settings: Mutex<AppSettings>,
    pub app_data_dir: std::path::PathBuf,
    pub latest_update: Mutex<Option<updater::UpdateInfo>>,
    pub tray_check_update_item: Mutex<Option<MenuItem<tauri::Wry>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupDiagnostics {
    has_duplicate_machine_entry: bool,
}

fn configure_webview2_memory_args() {
    let extra =
        "--disk-cache-size=41943040 --media-cache-size=41943040 --disable-features=BackForwardCache";
    let merged = match std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS") {
        Ok(existing) if !existing.trim().is_empty() => format!("{existing} {extra}"),
        _ => extra.to_owned(),
    };
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", merged);
}

fn exit_app_cleanly(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.quit.store(true, Ordering::Release);
    }
    if let Some(host) = app.try_state::<HostService>() {
        host.shutdown();
    }
    app.exit(0);
}

#[tauri::command]
fn get_host_status(host: State<'_, HostService>) -> HostStatus {
    host.status()
}

#[tauri::command]
fn start_pairing(host: State<'_, HostService>) -> Result<PairingInfo, String> {
    host.start_pairing()
}

#[tauri::command]
fn cancel_pairing(host: State<'_, HostService>, code: String) {
    host.cancel_pairing(&code);
}

#[tauri::command]
fn enable_driver(host: State<'_, HostService>) -> Result<(), String> {
    host.enable_driver()
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    let is_http = trimmed.starts_with("https://") || trimmed.starts_with("http://");
    let is_mailto = trimmed.starts_with("mailto:")
        && !trimmed.chars().any(|c| c.is_whitespace() || c.is_control());
    if !(is_http || is_mailto) {
        return Err("Unsupported URL scheme.".into());
    }
    #[cfg(windows)]
    {
        use std::iter;
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let verb: Vec<u16> = "open".encode_utf16().chain(iter::once(0)).collect();
        let target: Vec<u16> = trimmed.encode_utf16().chain(iter::once(0)).collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as isize) <= 32 {
            return Err("Could not open browser.".into());
        }
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
    Ok(())
}

#[tauri::command]
fn disconnect_slot(host: State<'_, HostService>, slot: usize) -> Result<(), String> {
    host.disconnect_slot(slot)
}

#[tauri::command]
fn forget_phone(host: State<'_, HostService>, slot: usize) -> Result<(), String> {
    host.forget_phone(slot)
}

#[tauri::command]
fn test_rumble(host: State<'_, HostService>, slot: usize) -> Result<(), String> {
    host.test_rumble(slot)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let mut current = state.settings.lock().unwrap();
    current.start_with_windows = startup::is_enabled()?;
    Ok(current.clone())
}

#[tauri::command]
fn get_startup_diagnostics() -> StartupDiagnostics {
    StartupDiagnostics {
        has_duplicate_machine_entry: startup::has_machine_run_entry(),
    }
}

#[tauri::command]
fn fix_duplicate_startup() -> Result<(), String> {
    startup::remove_machine_entries_elevated()
}

#[tauri::command]
fn get_app_version(app: AppHandle) -> String {
    format!("v{}", app.package_info().version)
}

#[tauri::command]
fn update_settings(
    state: State<'_, AppState>,
    host: State<'_, HostService>,
    next: AppSettings,
) -> Result<AppSettings, String> {
    let mut current = state.settings.lock().unwrap();
    let startup_changed = current.start_with_windows != next.start_with_windows;
    if startup_changed {
        startup::set_enabled(next.start_with_windows)?;
    }

    let result = settings::save(&state.app_data_dir, &next).and_then(|data_dir| {
        if current.portable_settings != next.portable_settings {
            host.update_data_dir(&data_dir)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        if startup_changed {
            let _ = startup::set_enabled(current.start_with_windows);
        }
        if let Ok(previous_dir) = settings::save(&state.app_data_dir, &current) {
            if current.portable_settings != next.portable_settings {
                let _ = host.update_data_dir(&previous_dir);
            }
        }
        return Err(error);
    }

    state
        .close_to_tray
        .store(next.close_to_tray, Ordering::Release);
    *current = next.clone();
    Ok(next)
}

#[tauri::command]
fn get_update_status(state: State<'_, AppState>) -> Option<updater::UpdateInfo> {
    state.latest_update.lock().unwrap().clone()
}

#[tauri::command]
async fn check_for_updates(
    app: AppHandle,
    install: bool,
) -> Result<updater::UpdateCheckResult, String> {
    updater::run_check_or_install(&app, install, true).await
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<updater::UpdateCheckResult, String> {
    updater::run_check_or_install(&app, true, true).await
}

fn show_main_window(app: &AppHandle) {
    MAIN_MINIMIZED.store(false, Ordering::Relaxed);
    if app.get_webview_window("main").is_some() {
        let app_c = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = app_c.get_webview_window("main") {
                webview_opt::resume_for_active(&window);
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
                let _ = window.emit("main-minimized", false);
            }
        });
        return;
    }

    if MAIN_SPAWNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
        .is_err()
    {
        return;
    }

    let Some(mut config) = app.config().app.windows.first().cloned() else {
        MAIN_SPAWNING.store(false, Ordering::SeqCst);
        return;
    };

    // Build WebviewWindow off the Win32 UI thread so WebView2 COM initialization cannot deadlock.
    let app_spawn = app.clone();
    tauri::async_runtime::spawn(async move {
        // Leave room for native window borders and the title bar on high-DPI displays.
        if let Ok(Some(monitor)) = app_spawn.primary_monitor() {
            let work = monitor.work_area();
            let scale = monitor.scale_factor();
            let max_width = (work.size.width as f64 / scale - 32.0).max(280.0);
            let max_height = (work.size.height as f64 / scale - 64.0).max(280.0);
            config.width = config.width.min(max_width);
            config.height = config.height.min(max_height);
            config.min_width = config.min_width.map(|width| width.min(config.width));
            config.min_height = config.min_height.map(|height| height.min(config.height));
        }
        if let Ok(builder) = WebviewWindowBuilder::from_config(&app_spawn, &config) {
            if let Ok(window) = builder.visible(true).build() {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        MAIN_SPAWNING.store(false, Ordering::SeqCst);
    });
}

pub fn run() {
    configure_webview2_memory_args();

    let launched_from_startup = startup::has_autostart_arg(std::env::args());
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            let from_startup = startup::has_autostart_arg(args);
            if !from_startup {
                OPEN_REQUESTED.store(true, Ordering::Release);
            }
            if !APP_READY.load(Ordering::Acquire) {
                return;
            }
            if let Some(state) = app.try_state::<AppState>() {
                let start_in_tray = state.settings.lock().unwrap().start_in_tray;
                if startup::should_show_window(from_startup, start_in_tray) {
                    OPEN_REQUESTED.store(false, Ordering::Release);
                    show_main_window(app);
                }
            }
        }))
        .setup(move |app| {
            let app_data_dir = app.path().app_data_dir()?;
            updater::cleanup_updates_dir(&app_data_dir);
            let mut loaded_settings = settings::load(&app_data_dir);
            let active_dir = settings::active_data_dir(&app_data_dir);

            if !cfg!(debug_assertions) {
                if loaded_settings.start_with_windows {
                    let _ = startup::ensure_registered();
                } else {
                    let _ = startup::set_enabled(false);
                }
            }
            if let Ok(enabled) = startup::is_enabled() {
                loaded_settings.start_with_windows = enabled;
            }

            let bridge_path = app
                .path()
                .resource_dir()?
                .join("bin")
                .join("ControlON.ViGEmHost.exe");
            let host =
                HostService::start(active_dir, bridge_path).map_err(std::io::Error::other)?;
            app.manage(host);

            let open = MenuItem::with_id(app, "open", "Open ControlON", true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let check_updates = MenuItem::with_id(
                app,
                "check_updates",
                "Check for Updates",
                true,
                None::<&str>,
            )?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let quit = MenuItem::with_id(app, "quit", "Quit ControlON", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &sep1, &check_updates, &sep2, &quit])?;

            app.manage(AppState {
                quit: AtomicBool::new(false),
                close_to_tray: AtomicBool::new(loaded_settings.close_to_tray),
                settings: Mutex::new(loaded_settings.clone()),
                app_data_dir,
                latest_update: Mutex::new(None),
                tray_check_update_item: Mutex::new(Some(check_updates)),
            });

            let mut tray = TrayIconBuilder::with_id("controlon-tray")
                .tooltip("ControlON is ready")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_main_window(app),
                    "check_updates" => {
                        let app_c = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let (auto_update, has_cached) = app_c
                                .try_state::<AppState>()
                                .map(|st| {
                                    let auto = st.settings.lock().ok().map(|s| s.auto_update).unwrap_or(true);
                                    let cached = st
                                        .latest_update
                                        .lock()
                                        .ok()
                                        .and_then(|g| g.as_ref().map(|i| i.update_available && i.download_url.is_some()))
                                        .unwrap_or(false);
                                    (auto, cached)
                                })
                                .unwrap_or((true, false));
                            let _ = updater::run_check_or_install(&app_c, auto_update || has_cached, true).await;
                        });
                    }
                    "quit" => exit_app_cleanly(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray = tray.icon(icon);
            }
            tray.build(app)?;

            APP_READY.store(true, Ordering::Release);
            let requested = OPEN_REQUESTED.swap(false, Ordering::AcqRel);
            if requested
                || startup::should_show_window(launched_from_startup, loaded_settings.start_in_tray)
            {
                show_main_window(app.handle());
            } else if !MAIN_SPAWNING.load(Ordering::Acquire)
                && app.get_webview_window("main").is_none()
            {
                webview_opt::trim_process_tree(true);
            }

            updater::spawn_background_loop(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::Destroyed => {
                    MAIN_MINIMIZED.store(false, Ordering::Relaxed);
                    MAIN_SPAWNING.store(false, Ordering::SeqCst);
                    let app = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        let idle = app
                            .try_state::<HostService>()
                            .map(|h| h.connected_count() == 0)
                            .unwrap_or(true);
                        webview_opt::trim_process_tree(idle);
                    });
                }
                WindowEvent::CloseRequested { .. } => {
                    MAIN_MINIMIZED.store(false, Ordering::Relaxed);
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    let keep_tray = !state.quit.load(Ordering::Acquire)
                        && state.close_to_tray.load(Ordering::Acquire);
                    if !keep_tray {
                        state.quit.store(true, Ordering::Release);
                        app.state::<HostService>().shutdown();
                    }
                    // When keep_tray is true, allow the WebView2 window to destroy so renderer/GPU
                    // memory drops to zero; RunEvent::ExitRequested keeps the host alive in tray.
                }
                WindowEvent::Resized(_) => {
                    let is_min = window.is_minimized().unwrap_or(false);
                    let was_min = MAIN_MINIMIZED.swap(is_min, Ordering::Relaxed);
                    if is_min != was_min {
                        let _ = window.emit("main-minimized", is_min);
                        if is_min {
                            let app = window.app_handle().clone();
                            tauri::async_runtime::spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_millis(160)).await;
                                if !MAIN_MINIMIZED.load(Ordering::Relaxed) {
                                    return;
                                }
                                let app_c = app.clone();
                                let _ = app.run_on_main_thread(move || {
                                    if let Some(w) = app_c.get_webview_window("main") {
                                        if w.is_minimized().unwrap_or(false) {
                                            webview_opt::suspend_for_idle(&w);
                                            let idle = app_c
                                                .try_state::<HostService>()
                                                .map(|h| h.connected_count() == 0)
                                                .unwrap_or(true);
                                            webview_opt::trim_process_tree(idle);
                                        }
                                    }
                                });
                            });
                        } else if let Some(w) = window.app_handle().get_webview_window("main") {
                            webview_opt::resume_for_active(&w);
                        }
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_host_status,
            start_pairing,
            cancel_pairing,
            enable_driver,
            open_external_url,
            disconnect_slot,
            forget_phone,
            test_rumble,
            get_settings,
            get_startup_diagnostics,
            fix_duplicate_startup,
            get_app_version,
            update_settings,
            get_update_status,
            check_for_updates,
            install_update
        ])
        .build(tauri::generate_context!())
        .expect("failed to build ControlON");

    app.run(|app, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                if let Some(state) = app.try_state::<AppState>() {
                    if !state.quit.load(Ordering::Acquire)
                        && state.close_to_tray.load(Ordering::Acquire)
                    {
                        api.prevent_exit();
                        return;
                    }
                }
            }
            if let Some(host) = app.try_state::<HostService>() {
                host.shutdown();
            }
        }
    });
}
