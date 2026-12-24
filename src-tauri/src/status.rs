//! Decides what state an app is in from the versions.

use std::cmp::Ordering;

use semver::Version;
use serde::Serialize;

/// What is known about the latest release of an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Latest {
    /// No check has succeeded yet.
    Unknown,
    /// The latest release has no file for this PC.
    Unsupported,
    Known(Version),
}

/// The state of an app, as the screen shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Situation {
    NotInstalled,
    UpdateAvailable,
    Latest,
    /// Rolled back from the latest version, so no update is suggested.
    HeldBack,
    /// The release of the installed version was withdrawn.
    NewerThanLatest,
    Unsupported,
    Unknown,
}

pub fn situation(
    installed: Option<&Version>,
    latest: &Latest,
    avoided: Option<&Version>,
) -> Situation {
    let latest = match latest {
        Latest::Unknown => return Situation::Unknown,
        Latest::Unsupported => return Situation::Unsupported,
        Latest::Known(version) => version,
    };
    let Some(installed) = installed else {
        return Situation::NotInstalled;
    };
    // The same ordering as the updater each app has, so that the two never disagree.
    match installed.cmp(latest) {
        Ordering::Less if avoided == Some(latest) => Situation::HeldBack,
        Ordering::Less => Situation::UpdateAvailable,
        Ordering::Equal => Situation::Latest,
        Ordering::Greater => Situation::NewerThanLatest,
    }
}

#[cfg(test)]
mod tests {
    use semver::Version;

    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_versions_decide_the_situation() {
        use Situation as S;
        let known = |text| Latest::Known(version(text));
        let table = [
            (None, known("0.2.0"), None, S::NotInstalled),
            (Some("0.1.1"), known("0.2.0"), None, S::UpdateAvailable),
            (Some("0.2.0"), known("0.2.0"), Some("0.2.0"), S::Latest),
            (Some("0.1.1"), known("0.2.0"), Some("0.2.0"), S::HeldBack),
            (
                Some("0.1.1"),
                known("0.3.0"),
                Some("0.2.0"),
                S::UpdateAvailable,
            ),
            // The avoided version was withdrawn and a fixed one came out.
            (
                Some("0.1.1"),
                known("0.1.2"),
                Some("0.2.0"),
                S::UpdateAvailable,
            ),
            (Some("0.2.0"), known("0.1.1"), None, S::NewerThanLatest),
            (Some("0.9.0"), known("0.10.0"), None, S::UpdateAvailable),
            (Some("0.1.1"), Latest::Unsupported, None, S::Unsupported),
            (None, Latest::Unsupported, None, S::Unsupported),
            (Some("0.1.1"), Latest::Unknown, None, S::Unknown),
            (None, Latest::Unknown, None, S::Unknown),
        ];

        for (installed, latest, avoided, expected) in table {
            let installed_version = installed.map(version);
            let avoided_version = avoided.map(version);
            assert_eq!(
                situation(
                    installed_version.as_ref(),
                    &latest,
                    avoided_version.as_ref()
                ),
                expected,
                "installed {installed:?}, latest {latest:?}, avoided {avoided:?}"
            );
        }
    }

    #[test]
    fn the_screen_gets_camel_case_names() {
        use Situation as S;
        let names = [
            (S::NotInstalled, "notInstalled"),
            (S::UpdateAvailable, "updateAvailable"),
            (S::Latest, "latest"),
            (S::HeldBack, "heldBack"),
            (S::NewerThanLatest, "newerThanLatest"),
            (S::Unsupported, "unsupported"),
            (S::Unknown, "unknown"),
        ];

        for (situation, name) in names {
            assert_eq!(serde_json::to_value(situation).unwrap(), name);
        }
    }
}
