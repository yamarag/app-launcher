//! The apps the launcher manages.

use semver::Version;
use url::Url;

/// An app the launcher manages. Changing a value needs a new launcher release.
pub struct ManagedApp {
    /// Stands for the app in settings and messages.
    pub id: &'static str,
    /// Shown on the screen.
    pub name: &'static str,
    /// `owner/repository` on GitHub.
    pub repo: &'static str,
    /// The same key as the `pubkey` in the app's own `tauri.conf.json`.
    pub pubkey: &'static str,
    pub mac: MacApp,
    pub windows: WindowsApp,
}

pub struct MacApp {
    pub bundle_id: &'static str,
    /// The name of the `.app` when the launcher installs it.
    pub bundle_name: &'static str,
}

pub struct WindowsApp {
    /// The name of the app's uninstall entry in the registry.
    pub uninstall_key: &'static str,
    pub exe_name: &'static str,
}

/// In the order the rows are shown.
pub static CATALOG: &[ManagedApp] = &[ManagedApp {
    id: "display-control",
    name: "ディスプレイ切り替え",
    repo: "yamarag/display-control",
    pubkey: "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEVCQUJBQ0M0QTI5OEJGNjAKUldSZ3Y1aWl4S3lyNjByY1RoaEZxTUkwTkd5QlR6TW9vanNHeWk5NmhKU1o1YTBiQ2o1V3MwdTYK",
    mac: MacApp {
        bundle_id: "io.github.yamarag.display-control",
        bundle_name: "ディスプレイ切り替え.app",
    },
    windows: WindowsApp {
        uninstall_key: "ディスプレイ切り替え",
        exe_name: "display-control.exe",
    },
}];

pub fn find(id: &str) -> Option<&'static ManagedApp> {
    CATALOG.iter().find(|app| app.id == id)
}

impl ManagedApp {
    /// The update information of the latest release, which the app itself reads too.
    pub fn latest_url(&self) -> Url {
        self.url(format!(
            "https://github.com/{}/releases/latest/download/latest.json",
            self.repo
        ))
    }

    /// The update information of one release.
    pub fn version_url(&self, version: &Version) -> Url {
        self.url(format!(
            "https://github.com/{}/releases/download/v{version}/latest.json",
            self.repo
        ))
    }

    /// The newest releases, from the GitHub API.
    pub fn releases_url(&self) -> Url {
        self.url(format!(
            "https://api.github.com/repos/{}/releases?per_page=10",
            self.repo
        ))
    }

    fn url(&self, text: String) -> Url {
        // The host is fixed, and a catalog entry or a version cannot make the rest invalid.
        Url::parse(&text).expect("a URL built from the catalog")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use semver::Version;

    use super::*;

    #[test]
    fn the_catalog_knows_display_control() {
        let app = find("display-control").expect("display-control is in the catalog");

        assert_eq!(
            app.latest_url().as_str(),
            "https://github.com/yamarag/display-control/releases/latest/download/latest.json"
        );
        assert_eq!(
            app.version_url(&Version::new(0, 1, 1)).as_str(),
            "https://github.com/yamarag/display-control/releases/download/v0.1.1/latest.json"
        );
        assert_eq!(
            app.releases_url().as_str(),
            "https://api.github.com/repos/yamarag/display-control/releases?per_page=10"
        );
        assert!(find("no-such-app").is_none());
    }

    #[test]
    fn every_public_key_can_be_read() {
        let mut ids = HashSet::new();
        for app in CATALOG {
            let text = STANDARD.decode(app.pubkey).expect("base64");
            let text = String::from_utf8(text).expect("UTF-8");
            // Parsing it also catches a key that is cut short.
            if let Err(error) = minisign_verify::PublicKey::decode(&text) {
                panic!("{}: {error}", app.id);
            }
            assert!(ids.insert(app.id), "{} appears twice", app.id);
        }
    }
}
