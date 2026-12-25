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
            launcher::update_launcher,
            launcher::refresh_installed,
        ])
        .build(context())
        .expect("error while building tauri application");
    launcher::start(&app).expect("error while starting the launcher");
    app.run(launcher::on_event);
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use tauri::test::MockRuntime;

    use crate::catalog::CATALOG;

    /// The shared release workflow cannot see a mistake here, and a launcher that is released
    /// with one never gets an update again.
    #[test]
    fn the_launcher_looks_for_its_own_releases() {
        let context = super::context::<MockRuntime>();
        let updater = &context.config().plugins.0["updater"];

        assert_eq!(
            updater["endpoints"],
            serde_json::json!([
                "https://github.com/yamarag/app-launcher/releases/latest/download/latest.json"
            ])
        );
        assert_eq!(updater["requireSignedVersion"], true);
        // The workflow sets it. Here it would make every build ask for the key.
        assert_eq!(
            context.config().bundle.create_updater_artifacts,
            tauri::utils::config::Updater::Bool(false)
        );
    }

    #[test]
    fn the_launcher_has_a_key_of_its_own() {
        let context = super::context::<MockRuntime>();
        let key = context.config().plugins.0["updater"]["pubkey"]
            .as_str()
            .unwrap();

        let text = String::from_utf8(STANDARD.decode(key).expect("base64")).expect("UTF-8");
        minisign_verify::PublicKey::decode(&text).expect("a public key");
        assert!(CATALOG.iter().all(|app| app.pubkey != key));
    }
}
