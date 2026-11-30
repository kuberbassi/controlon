mod host;
mod secret_store;
mod settings;

use host::{HostService, HostStatus, PairingInfo};
use settings::AppSettings;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager, RunEvent, State, WebviewWindowBuilder,
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_updater::UpdaterExt;

struct AppState {
    quit: AtomicBool,
    close_to_tray: AtomicBool,
    settings: Mutex<AppSettings>,
    app_data_dir: std::path::PathBuf,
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
fn enable_driver(host: State<'_, HostService>) -> Result<(), String> {
    host.enable_driver()
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Unsupported URL scheme.".into());
    }
    #[cfg(windows)]
    {
        use std::iter;
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let verb: Vec<u16> = "open".encode_utf16().chain(iter::once(0)).collect();
        let target: Vec<u16> = url.encode_utf16().chain(iter::once(0)).collect();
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
fn get_settings(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<AppSettings, String> {
    let mut current = state.settings.lock().unwrap().clone();
    current.start_with_windows = app
        .autolaunch()
        .is_enabled()
        .map_err(|error| format!("Could not read Windows startup status: {error}"))?;
    Ok(current)
}

#[tauri::command]
fn get_app_version(app: tauri::AppHandle) -> String {
    format!("v{}", app.package_info().version)
}

#[tauri::command]
fn update_settings(
    state: State<'_, AppState>,
    host: State<'_, HostService>,
    app: tauri::AppHandle,
    next: AppSettings,
) -> Result<AppSettings, String> {
    if next.start_with_windows {
        app.autolaunch()
            .enable()
            .map_err(|error| format!("Could not enable Windows startup: {error}"))?;
    } else {
        app.autolaunch()
            .disable()
            .map_err(|error| format!("Could not disable Windows startup: {error}"))?;
    }

    let data_dir = settings::save(&state.app_data_dir, &next)?;
    host.update_data_dir(&data_dir)?;
    state
        .close_to_tray
        .store(next.close_to_tray, Ordering::Release);
    *state.settings.lock().unwrap() = next.clone();
    Ok(next)
}

#[tauri::command]
async fn check_for_updates(app: tauri::AppHandle, install: bool) -> Result<String, String> {
    let updater = app
        .updater()
        .map_err(|error| format!("Updater is not configured: {error}"))?;
    let update = updater
        .check()
        .await
        .map_err(|error| format!("Could not check GitHub Releases: {error}"))?;
    let Some(update) = update else {
        return Ok("You are on the latest version.".into());
    };
    let version = update.version.clone();
    if !install {
        return Ok(format!("Update {version} is available on GitHub Releases."));
    }
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|error| format!("Update {version} download failed: {error}"))?;
    Ok(format!("Update {version} downloaded and ready on restart."))
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }

    if let Some(config) = app.config().app.windows.first().cloned() {
        if let Ok(builder) = WebviewWindowBuilder::from_config(app, &config) {
            if let Ok(window) = builder.build() {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
    }
}

pub fn run() {
    let launched_from_startup = std::env::args().any(|arg| arg == "--tray");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--tray"]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let app_data_dir = app.path().app_data_dir()?;
            let loaded_settings = settings::load(&app_data_dir);
            let active_dir = settings::active_data_dir(&app_data_dir);

            let bridge_path = app
                .path()
                .resource_dir()?
                .join("bin")
                .join("ControlON.ViGEmHost.exe");
            let host =
                HostService::start(active_dir, bridge_path).map_err(std::io::Error::other)?;
            app.manage(host);
            app.manage(AppState {
                quit: AtomicBool::new(false),
                close_to_tray: AtomicBool::new(loaded_settings.close_to_tray),
                settings: Mutex::new(loaded_settings.clone()),
                app_data_dir,
            });

            if !(launched_from_startup && loaded_settings.start_in_tray) {
                if let Some(config) = app.config().app.windows.first().cloned() {
                    WebviewWindowBuilder::from_config(app.handle(), &config)?.build()?;
                }
            }

            let open = MenuItem::with_id(app, "open", "Open ControlON", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit ControlON", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            let mut tray = TrayIconBuilder::with_id("controlon-tray")
                .tooltip("ControlON is ready")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_main_window(app),
                    "quit" => {
                        app.state::<AppState>().quit.store(true, Ordering::Release);
                        app.exit(0);
                    }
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_host_status,
            start_pairing,
            enable_driver,
            open_external_url,
            disconnect_slot,
            forget_phone,
            test_rumble,
            get_settings,
            get_app_version,
            update_settings,
            check_for_updates
        ])
        .build(tauri::generate_context!())
        .expect("failed to build ControlON");

    app.run(|app, event| {
        if let RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } = event
        {
            let state = app.state::<AppState>();
            if label == "main"
                && !state.quit.load(Ordering::Acquire)
                && state.close_to_tray.load(Ordering::Acquire)
            {
                api.prevent_close();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
        }
    });
}
