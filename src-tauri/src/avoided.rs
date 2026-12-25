//! The versions the owner rolled back from, saved in `settings.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use semver::Version;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

/// The contents of `settings.json`.
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    avoided: BTreeMap<String, Version>,
}

/// One avoided version per app: no update is suggested while it is the latest.
pub struct Avoided {
    path: PathBuf,
    versions: BTreeMap<String, Version>,
}

impl Avoided {
    /// A file that cannot be read means that nothing is avoided.
    pub fn load(path: PathBuf) -> Self {
        let settings: Settings = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            versions: settings.avoided,
        }
    }

    pub fn get(&self, id: &str) -> Option<&Version> {
        self.versions.get(id)
    }

    /// Remembers or, with `None`, forgets the avoided version. On an error nothing changes.
    pub fn set(&mut self, id: &str, version: Option<Version>) -> io::Result<()> {
        if self.get(id) == version.as_ref() {
            return Ok(());
        }
        let mut versions = self.versions.clone();
        match version {
            Some(version) => versions.insert(id.to_owned(), version),
            None => versions.remove(id),
        };
        let settings = Settings { avoided: versions };
        save(&self.path, &settings)?;
        self.versions = settings.avoided;
        Ok(())
    }
}

/// Replaces the file in one step, so that a crash never leaves half of it.
fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    // A bare file name has an empty parent, which stands for the current folder.
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    fs::create_dir_all(folder)?;
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(&serde_json::to_vec(settings)?)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use semver::Version;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn avoided_survives_a_restart() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("settings.json");

        let mut avoided = Avoided::load(path.clone());
        avoided
            .set("display-control", Some(Version::new(0, 2, 0)))
            .unwrap();
        assert_eq!(
            Avoided::load(path.clone()).get("display-control"),
            Some(&Version::new(0, 2, 0))
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&fs::read_to_string(&path).unwrap()).unwrap(),
            serde_json::json!({"avoided": {"display-control": "0.2.0"}})
        );

        avoided.set("display-control", None).unwrap();
        assert_eq!(avoided.get("display-control"), None);
        assert_eq!(Avoided::load(path).get("display-control"), None);
    }

    #[test]
    fn a_broken_file_means_nothing_is_avoided() {
        let folder = tempdir().unwrap();
        let broken = folder.path().join("broken.json");
        fs::write(&broken, "{").unwrap();

        assert_eq!(Avoided::load(broken).get("display-control"), None);
        assert_eq!(
            Avoided::load(folder.path().join("missing.json")).get("display-control"),
            None
        );
    }

    #[test]
    fn the_first_save_creates_the_settings_folder() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("not").join("yet").join("settings.json");

        Avoided::load(path.clone())
            .set("display-control", Some(Version::new(0, 2, 0)))
            .unwrap();

        assert_eq!(
            Avoided::load(path).get("display-control"),
            Some(&Version::new(0, 2, 0))
        );
    }

    #[test]
    fn a_failed_save_changes_nothing_in_memory() {
        let folder = tempdir().unwrap();
        // A file where the settings folder should be makes every write fail.
        let blocker = folder.path().join("blocker");
        fs::write(&blocker, "").unwrap();
        let mut avoided = Avoided::load(blocker.join("settings.json"));

        let result = avoided.set("display-control", Some(Version::new(0, 2, 0)));

        assert!(result.is_err());
        assert_eq!(avoided.get("display-control"), None);
    }

    #[test]
    fn nothing_is_written_when_nothing_changes() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let mut avoided = Avoided::load(path.clone());

        avoided.set("display-control", None).unwrap();
        assert!(!path.exists());

        let version = Some(Version::new(0, 2, 0));
        avoided.set("display-control", version.clone()).unwrap();
        fs::remove_file(&path).unwrap();
        avoided.set("display-control", version).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_failed_removal_changes_nothing_in_memory() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("settings.json");
        let mut avoided = Avoided::load(path.clone());
        avoided
            .set("display-control", Some(Version::new(0, 2, 0)))
            .unwrap();
        // A folder where the file should be cannot be replaced.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();

        assert!(avoided.set("display-control", None).is_err());

        assert_eq!(avoided.get("display-control"), Some(&Version::new(0, 2, 0)));
    }
}
