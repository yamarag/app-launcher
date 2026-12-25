pub mod avoided;
pub mod catalog;
pub mod installer;
pub mod launcher;
pub mod machine;
pub mod releases;
pub mod status;

use tauri::{Manager, Runtime};

/// What `tauri.conf.json` says, for the app and for its tests.
/// `generate_context!` can appear only once in a crate.
fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        // It must be the first plugin.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                // `set_focus` alone does nothing to a minimized window.
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            launcher::get_state,
            launcher::check_now,
            launcher::install_version,
            launcher::open_app,
            launcher::refresh_installed,
        ])
        .build(context())
        .expect("error while building tauri application");
    launcher::start(&app).expect("error while starting the launcher");
    app.run(launcher::on_event);
}
