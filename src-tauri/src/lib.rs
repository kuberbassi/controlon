use controlon_core::ControllerRouter;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager, RunEvent, WebviewWindowBuilder,
};

struct AppState {
    quit: AtomicBool,
    #[allow(dead_code)]
    router: Mutex<ControllerRouter>,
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
    let start_in_tray = std::env::args().any(|arg| arg == "--tray");
    let app = tauri::Builder::default()
        .manage(AppState {
            quit: AtomicBool::new(false),
            router: Mutex::new(ControllerRouter::default()),
        })
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--tray".into()]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            if !start_in_tray {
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
        .build(tauri::generate_context!())
        .expect("failed to build ControlON");

    app.run(|app, event| {
        if let RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } = event
        {
            if label == "main" && !app.state::<AppState>().quit.load(Ordering::Acquire) {
                api.prevent_close();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
        }
    });
}
