pub mod avoided;
pub mod catalog;
pub mod installer;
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
    tauri::Builder::default()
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
        .run(context())
        .expect("error while running tauri application");
}
