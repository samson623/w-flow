mod app;
mod audio;
mod cleanup;
mod domain;
mod error;
mod model;
mod persistence;
mod platform;
mod secret_store;
mod transcription;

use std::sync::Arc;

use app::AppRuntime;
use tauri::{
    Manager,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};
use tauri_plugin_autostart::MacosLauncher;
#[cfg(windows)]
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let app_data = app.path().app_data_dir()?;
            let runtime = tauri::async_runtime::block_on(AppRuntime::initialize(app_data))
                .map_err(|error| Box::<dyn std::error::Error>::from(error.to_string()))?;
            app.manage(Arc::clone(&runtime));

            if let Some(hud) = app.get_webview_window("hud") {
                hud.set_focusable(false)?;
                hud.set_ignore_cursor_events(true)?;
                #[cfg(target_os = "macos")]
                {
                    use objc2_app_kit::{
                        NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior,
                    };
                    // Tauri's alwaysOnTop/visibleOnAllWorkspaces alone leave the
                    // HUD below full-screen apps and outside their Spaces; a
                    // status-level auxiliary panel appears everywhere.
                    let ns_window = hud.ns_window()?.cast::<NSWindow>();
                    unsafe {
                        let window = &*ns_window;
                        window.setLevel(NSStatusWindowLevel);
                        window.setHidesOnDeactivate(false);
                        window.setCollectionBehavior(
                            NSWindowCollectionBehavior::CanJoinAllSpaces
                                | NSWindowCollectionBehavior::CanJoinAllApplications
                                | NSWindowCollectionBehavior::FullScreenAuxiliary
                                | NSWindowCollectionBehavior::IgnoresCycle,
                        );
                    }
                }
                if let Some(monitor) = hud.primary_monitor()? {
                    let scale = monitor.scale_factor();
                    let work = monitor.work_area();
                    let hud_width = (340.0 * scale) as i32;
                    let hud_height = (76.0 * scale) as i32;
                    let margin = (28.0 * scale) as i32;
                    let x = work.position.x + (work.size.width as i32 - hud_width) / 2;
                    let y = work.position.y + work.size.height as i32 - hud_height - margin;
                    hud.set_position(tauri::PhysicalPosition::new(x, y))?;
                }
            }

            let onboarding_runtime = Arc::clone(&runtime);
            tauri::async_runtime::spawn(async move {
                onboarding_runtime.onboard_permissions().await;
            });

            let show = MenuItem::with_id(app, "show", "Open VoiceFlow", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit VoiceFlow", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("VoiceFlow Desktop")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            #[cfg(target_os = "macos")]
            {
                let shortcut_runtime = Arc::clone(&runtime);
                let shortcut_app = app.handle().clone();
                platform::start_right_option_listener(move || {
                    let runtime = Arc::clone(&shortcut_runtime);
                    let app = shortcut_app.clone();
                    tauri::async_runtime::spawn(async move {
                        runtime.toggle_from_shortcut(app).await;
                    });
                })?;
            }
            #[cfg(windows)]
            let shortcut =
                { Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::Space) };
            #[cfg(windows)]
            let shortcut_runtime = Arc::clone(&runtime);
            #[cfg(windows)]
            app.global_shortcut()
                .on_shortcut(shortcut, move |app, _, event| {
                    if event.state() == ShortcutState::Pressed {
                        let runtime = Arc::clone(&shortcut_runtime);
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            runtime.toggle_from_shortcut(app).await;
                        });
                    }
                })?;
            #[cfg(feature = "acceptance-harness")]
            if std::env::var_os("VOICEFLOW_ACCEPTANCE_AUTORUN").is_some() {
                let acceptance_runtime = Arc::clone(&runtime);
                let acceptance_app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    acceptance_runtime
                        .run_packaged_acceptance(acceptance_app)
                        .await;
                });
            }
            #[cfg(feature = "acceptance-harness")]
            if std::env::var_os("VOICEFLOW_TARGET_PROBE").is_some() {
                let probe_runtime = Arc::clone(&runtime);
                tauri::async_runtime::spawn(async move {
                    probe_runtime.run_target_probe().await;
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            app::get_app_snapshot,
            app::request_permissions,
            app::save_api_key,
            app::set_cleanup_mode,
            app::set_active_model,
            app::download_model,
            app::start_dictation,
            app::stop_dictation,
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoiceFlow Desktop");
}
