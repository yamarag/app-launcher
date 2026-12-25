//! What the launcher knows, and what may happen next. It has no clock, no network and no
//! operating system: it is told what happened.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::Serialize;

use crate::avoided::{Avoided, Rollback};
use crate::catalog::ManagedApp;
use crate::installer::{InstallProblem, Outcome};
use crate::releases::{FetchProblem, Versions};
use crate::status::{Latest, Situation, situation};

use super::own::{OwnState, OwnUpdate};

const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Everything the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherState {
    pub apps: Vec<AppState>,
    /// The version of the launcher.
    pub version: String,
    pub own: OwnState,
    /// When the latest version of every app was last found out, in milliseconds since 1970.
    pub checked_at: Option<u64>,
    pub checking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub id: String,
    pub name: String,
    pub installed: Option<String>,
    pub latest: Option<String>,
    /// The versions that can be picked, newest first.
    pub versions: Vec<String>,
    /// The older versions are missing from `versions`, because they could not be read.
    pub versions_failed: bool,
    pub situation: Situation,
    pub job: Option<Job>,
    pub problem: Option<Problem>,
    /// The version whose install failed.
    pub tried: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Job {
    /// `percent` is unknown when the server does not say the size.
    Downloading {
        percent: Option<u8>,
    },
    Placing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    CheckFailed,
    DownloadFailed,
    BadSignature,
    CloseFailed,
    NotAllowed,
    PlaceFailed,
    OpenFailed,
}

/// Why a version could not be fetched for an install.
impl From<FetchProblem> for Problem {
    fn from(problem: FetchProblem) -> Self {
        match problem {
            FetchProblem::Unreachable | FetchProblem::Unsupported => Self::DownloadFailed,
            FetchProblem::BadSignature => Self::BadSignature,
        }
    }
}

impl From<InstallProblem> for Problem {
    fn from(problem: InstallProblem) -> Self {
        match problem {
            InstallProblem::CloseFailed => Self::CloseFailed,
            InstallProblem::NotAllowed => Self::NotAllowed,
            InstallProblem::PlaceFailed => Self::PlaceFailed,
        }
    }
}

/// Whether an automatic check should run. `last_check` is the last attempt, successful or not.
pub fn is_due(last_check: Option<SystemTime>, now: SystemTime) -> bool {
    // A time in the future means that the clock was set back.
    last_check
        .and_then(|last| now.duration_since(last).ok())
        .is_none_or(|passed| passed >= CHECK_INTERVAL)
}

/// The one state of the launcher.
pub struct Book {
    apps: Vec<App>,
    version: String,
    checked_at: Option<SystemTime>,
    last_check: Option<SystemTime>,
    check: Option<Check>,
    install: Option<Install>,
    own: OwnUpdate,
    quitting: bool,
}

struct App {
    managed: &'static ManagedApp,
    installed: Option<Version>,
    /// For this PC, as it was last found out.
    latest: Latest,
    /// The latest release, which may have no file for this PC.
    release: Latest,
    /// The last complete list, and what was read since then.
    list: Option<BTreeSet<Version>>,
    /// The newest version that the last answer could not tell about.
    missing: Option<Version>,
    /// Whether the list was ever complete.
    list_complete: bool,
    list_failed: bool,
    avoided: Option<Version>,
    /// Stays, whatever the row tells, until its version arrives or another install begins.
    rollback: Option<Rollback>,
    /// With the install that failed, if it was one.
    problem: Option<(Problem, Option<Tried>)>,
}

/// An install, with what was true when the button was pressed.
struct Tried {
    version: Version,
    from: Option<Version>,
    /// The newest that could be picked, when the latest version was not known.
    latest: Latest,
}

/// The check that is running, and the apps it has got an answer for.
struct Check {
    asked: bool,
    latest: BTreeSet<&'static str>,
    lists: BTreeSet<&'static str>,
    /// The apps that could not be opened since this check began.
    open_failed: BTreeSet<&'static str>,
    /// There was an answer for the launcher itself.
    own: bool,
}

/// The install that is running. There is only one place for it, so there is only one.
struct Install {
    id: &'static str,
    tried: Tried,
    job: Job,
}

impl Book {
    pub fn new(catalog: &'static [ManagedApp], version: String, avoided: &Avoided) -> Self {
        let apps = catalog.iter().map(|managed| App {
            managed,
            installed: None,
            latest: Latest::Unknown,
            release: Latest::Unknown,
            list: None,
            missing: None,
            list_complete: false,
            list_failed: false,
            avoided: avoided.get(managed.id).cloned(),
            rollback: avoided.rollback(managed.id).cloned(),
            problem: None,
        });
        Self {
            apps: apps.collect(),
            version,
            checked_at: None,
            last_check: None,
            check: None,
            install: None,
            own: OwnUpdate::default(),
            quitting: false,
        }
    }

    pub fn state(&self) -> LauncherState {
        LauncherState {
            apps: self.apps.iter().map(|app| self.app_state(app)).collect(),
            version: self.version.clone(),
            own: self.own.state(),
            checked_at: self.checked_at.map(milliseconds),
            // The first check begins as soon as the launcher starts. A window that asks before
            // that must not say that the check failed.
            checking: self.check.is_some() || self.last_check.is_none(),
        }
    }

    fn app_state(&self, app: &App) -> AppState {
        AppState {
            id: app.managed.id.into(),
            name: app.managed.name.into(),
            installed: app.installed.as_ref().map(Version::to_string),
            latest: app.latest_version().map(Version::to_string),
            versions: app
                .offered()
                .into_iter()
                .rev()
                .map(Version::to_string)
                .collect(),
            versions_failed: app.list_failed && !app.list_complete,
            situation: situation(app.installed.as_ref(), &app.latest, app.avoided.as_ref()),
            job: self.job(app.managed.id),
            problem: app.problem.as_ref().map(|(problem, _)| *problem),
            tried: app
                .problem
                .as_ref()
                .and_then(|(_, tried)| tried.as_ref().map(|tried| tried.version.to_string())),
        }
    }

    pub fn installed(&self, id: &str) -> Option<&Version> {
        self.app(id)?.installed.as_ref()
    }

    pub fn avoided(&self, id: &str) -> Option<&Version> {
        self.app(id)?.avoided.as_ref()
    }

    pub fn rollback(&self, id: &str) -> Option<&Rollback> {
        self.app(id)?.rollback.as_ref()
    }

    /// Takes what is installed now, whoever installed it.
    pub fn installed_read(&mut self, id: &str, installed: Option<Version>) {
        // Who brought the version is known only when the install has ended.
        let installing = self.job(id).is_some();
        let Some(app) = self.app_mut(id) else { return };
        if installed.is_some() && installed >= app.avoided {
            app.avoided = None;
        }
        let changed = app.installed != installed;
        app.installed = installed;
        if !installing {
            app.finish_rollback();
        }
        let outdated = match &app.problem {
            Some((Problem::OpenFailed, _)) => changed,
            Some((_, Some(tried))) => tried.is_reached(app.installed.as_ref()),
            _ => false,
        };
        if outdated {
            app.problem = None;
        }
    }

    /// `false` when no check should run now. One that is asked for while another runs only
    /// makes that one count as asked for.
    pub fn start_check(&mut self, asked: bool, now: SystemTime) -> bool {
        if let Some(check) = &mut self.check {
            check.asked |= asked;
            return false;
        }
        if !asked && !is_due(self.last_check, now) {
            return false;
        }
        self.last_check = Some(now);
        self.check = Some(Check {
            asked,
            latest: BTreeSet::new(),
            lists: BTreeSet::new(),
            open_failed: BTreeSet::new(),
            own: false,
        });
        true
    }

    /// Only for an answer. An app without one when the check finishes has failed.
    pub fn latest_found(&mut self, id: &str, latest: Latest) {
        let Some(app) = self.apps.iter_mut().find(|app| app.managed.id == id) else {
            return;
        };
        app.release = latest;
        let mut list_read = false;
        if let Some(check) = &mut self.check {
            check.latest.insert(app.managed.id);
            list_read = check.lists.contains(app.managed.id);
        }
        app.settle_latest(list_read);
    }

    /// Only for an answer, like `latest_found`. An incomplete one is added to what is known.
    pub fn versions_found(&mut self, id: &str, versions: Versions) {
        let Some(app) = self.apps.iter_mut().find(|app| app.managed.id == id) else {
            return;
        };
        let found = versions.found.into_iter();
        app.missing = versions.missing.into_iter().max();
        if app.missing.is_none() {
            app.list = Some(found.collect());
            app.list_complete = true;
        } else {
            app.list.get_or_insert_default().extend(found);
        }
        app.settle_latest(true);
        if let Some(check) = &mut self.check {
            check.lists.insert(app.managed.id);
        }
    }

    pub fn finish_check(&mut self, now: SystemTime) {
        let Some(check) = self.check.take() else {
            return;
        };
        if check.asked && !check.own {
            self.own.check_failed();
        }
        let installing = self.install.as_ref().map(|install| install.id);
        let mut all_found_out = true;
        for app in &mut self.apps {
            let id = app.managed.id;
            let list_read = check.lists.contains(id);
            app.list_failed = !list_read || app.missing.is_some();
            let found_out = check.latest.contains(id) && app.settle_latest(list_read);
            all_found_out &= found_out;
            if found_out {
                let outdated = match app.problem {
                    Some((Problem::CheckFailed, _)) => true,
                    Some((Problem::OpenFailed, _)) => !check.open_failed.contains(id),
                    _ => false,
                };
                if outdated {
                    app.problem = None;
                }
            } else if check.asked && installing != Some(id) {
                app.problem = Some((Problem::CheckFailed, None));
            }
        }
        if all_found_out {
            self.checked_at = Some(now);
        }
    }

    /// `false` when this version cannot be installed now.
    pub fn begin_install(&mut self, id: &str, version: &Version) -> bool {
        if self.install.is_some() || self.own.is_running() {
            return false;
        }
        let Some(app) = self.app_mut(id) else {
            return false;
        };
        if app.installed.as_ref() == Some(version) || !app.offered().contains(version) {
            return false;
        }
        app.problem = None;
        app.rollback = app
            .latest_version()
            .filter(|latest| version < latest)
            .map(|latest| Rollback {
                version: version.clone(),
                latest: latest.clone(),
            });
        self.install = Some(Install {
            id: app.managed.id,
            tried: Tried {
                version: version.clone(),
                from: app.installed.clone(),
                latest: match &app.latest {
                    Latest::Unknown => app
                        .offered()
                        .last()
                        .map_or(Latest::Unknown, |&newest| Latest::Known(newest.clone())),
                    latest => latest.clone(),
                },
            },
            job: Job::Downloading { percent: None },
        });
        true
    }

    pub fn received(&mut self, bytes: u64, total: Option<u64>) {
        if let Some(install) = &mut self.install {
            install.job = Job::Downloading {
                percent: total.and_then(|total| percent(bytes, total)),
            };
        }
    }

    /// `false` when the launcher is quitting, so that nothing is left half placed.
    pub fn start_placing(&mut self) -> bool {
        match &mut self.install {
            Some(install) if !self.quitting => {
                install.job = Job::Placing;
                true
            }
            _ => false,
        }
    }

    /// What is installed must have been read before this.
    pub fn finish_install(&mut self, result: Result<Outcome, Problem>) {
        let Some(install) = self.install.take() else {
            return;
        };
        let Some(app) = self.app_mut(install.id) else {
            return;
        };
        match result {
            // The app did it, not the owner.
            Ok(Outcome::ChangedMeanwhile) => app.rollback = None,
            // What is installed counts, not how it got there: an installer can outlive its
            // limit and still finish. If it finishes later, `installed_read` sees it.
            Ok(Outcome::Placed) | Err(_) => app.finish_rollback(),
        }
        if let Err(problem) = result
            && !install.tried.is_reached(app.installed.as_ref())
        {
            app.problem = Some((problem, Some(install.tried)));
        }
    }

    /// The install that has just finished closed the app and could not open it again.
    /// When the install failed too, the row tells why that happened instead.
    pub fn left_closed(&mut self, id: &str) {
        if self.app(id).is_some_and(|app| app.problem.is_none()) {
            self.open_failed(id);
        }
    }

    fn open_failed(&mut self, id: &str) {
        let Some(app) = self.apps.iter_mut().find(|app| app.managed.id == id) else {
            return;
        };
        app.problem = Some((Problem::OpenFailed, None));
        if let Some(check) = &mut self.check {
            check.open_failed.insert(app.managed.id);
        }
    }

    /// Only for an answer, like `latest_found`.
    pub fn own_checked(&mut self, newer: Option<Version>) {
        if let Some(check) = &mut self.check {
            check.own = true;
        }
        self.own.checked(newer);
    }

    /// `false` when the launcher itself cannot be updated now.
    pub fn begin_own_update(&mut self) -> bool {
        self.install.is_none() && self.own.begin()
    }

    /// What is the newest after the button was pressed. After a `false` the update has ended,
    /// because that version was withdrawn.
    pub fn own_found(&mut self, newer: Option<Version>) -> bool {
        self.own.found(newer)
    }

    pub fn own_received(&mut self, bytes: u64, total: Option<u64>) {
        self.own
            .received(total.and_then(|total| percent(bytes, total)));
    }

    /// `false` when the launcher is quitting.
    pub fn start_placing_own(&mut self) -> bool {
        if !self.quitting {
            self.own.start_placing();
        }
        !self.quitting
    }

    /// `false` when the launcher is quitting, so that it does not come back.
    pub fn own_update_placed(&mut self) -> bool {
        self.own.placed();
        !self.quitting
    }

    pub fn own_update_failed(&mut self) {
        self.own.failed();
    }

    pub fn can_open(&self, id: &str) -> bool {
        self.app(id).is_some() && self.job(id).is_none()
    }

    pub fn opened(&mut self, id: &str, success: bool) {
        // Its install may have begun in the meantime.
        if !self.can_open(id) {
            return;
        }
        if !success {
            self.open_failed(id);
        } else if let Some(app) = self.app_mut(id)
            && matches!(app.problem, Some((Problem::OpenFailed, _)))
        {
            app.problem = None;
        }
    }

    /// Whether the launcher may close now. After a `true` nothing is placed any more, so that
    /// placing cannot begin between the answer and the end of the launcher.
    pub fn may_quit(&mut self) -> bool {
        if self.is_placing() {
            return false;
        }
        self.quit();
        true
    }

    /// The launcher ends, whatever `may_quit` says. What is being placed is the last.
    ///
    /// `quitting` is never reset: a launcher that may close does close, because nothing else
    /// can stop it. So the window must not listen for `tauri://close-requested`, with which
    /// it could stay open, and then nothing could be installed any more.
    pub fn quit(&mut self) {
        self.quitting = true;
    }

    pub fn is_placing(&self) -> bool {
        let app = self.install.as_ref().map(|install| install.job);
        app == Some(Job::Placing) || self.own.is_placing()
    }

    fn job(&self, id: &str) -> Option<Job> {
        let install = self.install.as_ref()?;
        (install.id == id).then_some(install.job)
    }

    fn app(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|app| app.managed.id == id)
    }

    fn app_mut(&mut self, id: &str) -> Option<&mut App> {
        self.apps.iter_mut().find(|app| app.managed.id == id)
    }
}

impl App {
    /// Avoids what was the latest version, if the older one has arrived.
    fn finish_rollback(&mut self) {
        let installed = self.installed.as_ref();
        if let Some(rollback) = self
            .rollback
            .take_if(|rollback| installed == Some(&rollback.version))
        {
            self.avoided = Some(rollback.latest);
        }
    }

    /// When the latest release has no file for this PC, the newest version that has one is the
    /// latest. Only a list that was read in the same check tells that. `false` when it cannot
    /// be told now, and then the last answer stays.
    fn settle_latest(&mut self, list_read: bool) -> bool {
        self.latest = if self.release == Latest::Unsupported {
            let newest = self.list.as_ref().and_then(BTreeSet::last);
            // Without a newest version, any that is missing is newer.
            if !list_read || self.missing.as_ref() > newest {
                return false;
            }
            newest.cloned().map_or(Latest::Unsupported, Latest::Known)
        } else {
            self.release.clone()
        };
        // Trying again would now go to a version that is no longer the one to choose.
        if let Some((_, Some(tried))) = &self.problem
            && self.latest != Latest::Unknown
            && tried.latest != self.latest
        {
            self.problem = None;
        }
        true
    }

    fn latest_version(&self) -> Option<&Version> {
        match &self.latest {
            Latest::Known(version) => Some(version),
            Latest::Unknown | Latest::Unsupported => None,
        }
    }

    /// The versions that can be picked, oldest first.
    fn offered(&self) -> BTreeSet<&Version> {
        let list = self.list.iter().flatten();
        list.chain(self.latest_version())
            .chain(&self.installed)
            .collect()
    }
}

impl Tried {
    /// The app got to the version after all, or past it by itself. An app that is as it was
    /// has done neither, also when the version was an older one.
    fn is_reached(&self, installed: Option<&Version>) -> bool {
        installed != self.from.as_ref() && installed >= Some(&self.version)
    }
}

fn percent(bytes: u64, total: u64) -> Option<u8> {
    let percent = (u128::from(bytes) * 100).checked_div(total.into())?;
    // The server may have said a size that is too small.
    Some(percent.min(100) as u8)
}

fn milliseconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    since.as_millis().try_into().unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::tempdir;

    use super::super::own::OwnProblem;
    use super::*;
    use crate::catalog::{MacApp, WindowsApp};

    static CATALOG: [ManagedApp; 2] = [app("one", "One"), app("two", "Two")];

    const fn app(id: &'static str, name: &'static str) -> ManagedApp {
        ManagedApp {
            id,
            name,
            repo: "owner/repository",
            pubkey: "",
            mac: MacApp {
                bundle_id: id,
                bundle_name: name,
            },
            windows: WindowsApp {
                uninstall_key: id,
                exe_name: name,
            },
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn minutes(minutes: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(minutes * 60)
    }

    fn new_book() -> Book {
        let folder = tempdir().unwrap();
        let nothing = Avoided::load(folder.path().join("settings.json"));
        Book::new(&CATALOG, "0.1.0".into(), &nothing)
    }

    fn versions(found: &[&str], missing: &[&str]) -> Versions {
        let versions = |numbers: &[&str]| numbers.iter().copied().map(version).collect();
        Versions {
            found: versions(found),
            missing: versions(missing),
        }
    }

    fn strings(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    /// A check that gets these answers for app "one".
    fn check_one(book: &mut Book, asked: bool, latest: Latest, list: Option<Versions>) {
        let now = book.last_check.unwrap_or(UNIX_EPOCH) + CHECK_INTERVAL;
        assert!(book.start_check(asked, now));
        book.latest_found("one", latest);
        if let Some(list) = list {
            book.versions_found("one", list);
        }
        book.finish_check(now);
    }

    /// The same answers for both apps. `None` is a failure.
    fn check(book: &mut Book, asked: bool, latest: Option<&str>, list: Option<&[&str]>) {
        // Long after the check before.
        let now = book.last_check.unwrap_or(UNIX_EPOCH) + CHECK_INTERVAL;
        assert!(book.start_check(asked, now));
        for app in &CATALOG {
            if let Some(latest) = latest {
                book.latest_found(app.id, Latest::Known(version(latest)));
            }
            if let Some(list) = list {
                book.versions_found(app.id, versions(list, &[]));
            }
        }
        book.finish_check(now);
    }

    /// Both apps are at `installed`. 0.2.0 is the latest version.
    fn book_with(installed: Option<&str>) -> Book {
        let mut book = new_book();
        for app in &CATALOG {
            book.installed_read(app.id, installed.map(version));
        }
        let list = ["0.2.0", "0.1.1", "0.1.0"];
        check(&mut book, false, Some("0.2.0"), Some(&list));
        book
    }

    fn one(book: &Book) -> AppState {
        book.state().apps.remove(0)
    }

    /// Installs app "one", up to what is read afterwards.
    fn install(book: &mut Book, number: &str) {
        assert!(book.begin_install("one", &version(number)));
        assert!(book.start_placing());
        book.installed_read("one", Some(version(number)));
        book.finish_install(Ok(Outcome::Placed));
    }

    fn fail(book: &mut Book, number: &str, problem: Problem) {
        assert!(book.begin_install("one", &version(number)));
        book.finish_install(Err(problem));
    }

    #[test]
    fn one_install_at_a_time() {
        let mut book = book_with(Some("0.1.1"));

        assert!(book.begin_install("one", &version("0.2.0")));
        assert!(!book.begin_install("two", &version("0.2.0")));
        assert!(!book.begin_install("one", &version("0.1.0")));
        assert!(book.start_placing());
        assert!(!book.begin_install("two", &version("0.2.0")));

        book.finish_install(Err(Problem::PlaceFailed));
        assert!(book.begin_install("two", &version("0.2.0")));
    }

    #[test]
    fn a_version_that_is_not_offered_cannot_be_installed() {
        let mut book = book_with(Some("0.1.1"));

        assert!(!book.begin_install("one", &version("0.3.0")));
        assert!(!book.begin_install("one", &version("0.1.1")), "installed");
        assert!(!book.begin_install("three", &version("0.2.0")));
        assert_eq!(one(&book).job, None);
        // Nothing is known yet.
        assert!(!new_book().begin_install("one", &version("0.2.0")));
    }

    #[test]
    fn a_failed_check_keeps_what_was_known() {
        let mut book = book_with(Some("0.1.1"));
        let known = one(&book);
        let checked_at = book.state().checked_at;

        check(&mut book, false, None, None);
        assert_eq!(one(&book), known);
        assert_eq!(book.state().checked_at, checked_at);

        check(&mut book, true, None, None);
        assert_eq!(one(&book).latest.as_deref(), Some("0.2.0"));
        assert_eq!(one(&book).versions, known.versions);
        assert_eq!(one(&book).problem, Some(Problem::CheckFailed));

        // One that fails by itself leaves the message, and a successful one removes it.
        check(&mut book, false, None, None);
        assert_eq!(one(&book).problem, Some(Problem::CheckFailed));
        check(&mut book, false, Some("0.2.0"), None);
        assert_eq!(one(&book), known);
    }

    #[test]
    fn only_the_apps_whose_check_failed_say_so() {
        let mut book = book_with(Some("0.1.1"));
        let before = book.state().checked_at;

        assert!(book.start_check(true, minutes(300)));
        book.latest_found("two", Latest::Known(version("0.2.0")));
        book.finish_check(minutes(300));

        let state = book.state();
        assert_eq!(state.apps[0].problem, Some(Problem::CheckFailed));
        assert_eq!(state.apps[1].problem, None);
        assert_eq!(state.checked_at, before);
    }

    #[test]
    fn a_first_failed_check_is_told() {
        let mut book = new_book();
        // Until the first check has ended, the window must not say that it failed.
        assert!(book.state().checking);

        check(&mut book, false, None, None);

        assert_eq!(one(&book).situation, Situation::Unknown);
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).versions, [""; 0]);
        assert!(!book.state().checking);
        assert_eq!(book.state().checked_at, None);
    }

    #[test]
    fn no_file_for_this_computer_is_an_answer() {
        let mut book = new_book();

        assert!(book.start_check(true, minutes(1)));
        for app in &CATALOG {
            book.latest_found(app.id, Latest::Unsupported);
            book.versions_found(app.id, versions(&[], &[]));
        }
        book.finish_check(minutes(2));

        assert_eq!(one(&book).situation, Situation::Unsupported);
        assert_eq!(one(&book).problem, None);
        assert_eq!(book.state().checked_at, Some(120_000));
    }

    #[test]
    fn only_the_latest_is_offered_when_the_list_fails() {
        let mut book = new_book();
        check(&mut book, false, Some("0.2.0"), None);
        assert_eq!(one(&book).versions, ["0.2.0"]);
        assert!(one(&book).versions_failed);

        check(&mut book, false, Some("0.2.0"), Some(&["0.2.0", "0.1.1"]));
        assert_eq!(one(&book).versions, ["0.2.0", "0.1.1"]);
        assert!(!one(&book).versions_failed);

        check(&mut book, false, Some("0.3.0"), None);
        assert_eq!(one(&book).versions, ["0.3.0", "0.2.0", "0.1.1"]);
        assert!(!one(&book).versions_failed);
    }

    #[test]
    fn the_versions_that_could_be_read_are_offered() {
        let mut book = new_book();
        let mut check = |list| {
            check_one(&mut book, false, Latest::Known(version("0.4.0")), list);
            (one(&book).versions, one(&book).versions_failed)
        };

        let list = versions(&["0.4.0", "0.2.0"], &["0.3.0", "0.1.0"]);
        assert_eq!(check(Some(list)), (strings(&["0.4.0", "0.2.0"]), true));
        // What was read once stays, whatever fails the next time.
        let list = versions(&["0.4.0", "0.1.0"], &["0.3.0", "0.2.0"]);
        let read = strings(&["0.4.0", "0.2.0", "0.1.0"]);
        assert_eq!(check(Some(list)), (read.clone(), true));
        assert_eq!(check(None), (read, true));

        // 0.1.0 is not among the last ten any more.
        let list = versions(&["0.4.0", "0.3.0", "0.2.0"], &[]);
        assert_eq!(
            check(Some(list)),
            (strings(&["0.4.0", "0.3.0", "0.2.0"]), false)
        );
        // Nothing older is missing from a list that was complete once.
        let list = versions(&["0.5.0", "0.2.0"], &["0.4.0"]);
        assert_eq!(
            check(Some(list)),
            (strings(&["0.5.0", "0.4.0", "0.3.0", "0.2.0"]), false)
        );
    }

    #[test]
    fn the_newest_version_for_this_computer_is_the_latest() {
        let older = || Some(versions(&["0.1.1", "0.1.0"], &[]));
        let mut book = new_book();

        check_one(&mut book, true, Latest::Unsupported, older());
        assert_eq!(one(&book).situation, Situation::NotInstalled);
        assert_eq!(one(&book).latest.as_deref(), Some("0.1.1"));
        assert_eq!(one(&book).versions, ["0.1.1", "0.1.0"]);
        assert_eq!(one(&book).problem, None);

        book.installed_read("one", Some(version("0.1.1")));
        assert_eq!(one(&book).situation, Situation::Latest);

        // Going back avoids it like any latest version.
        install(&mut book, "0.1.0");
        assert_eq!(book.avoided("one"), Some(&version("0.1.1")));
        assert_eq!(one(&book).situation, Situation::HeldBack);

        // The file for this computer was added to the release later.
        check_one(&mut book, true, Latest::Known(version("0.2.0")), older());
        assert_eq!(one(&book).latest.as_deref(), Some("0.2.0"));
        assert_eq!(one(&book).situation, Situation::UpdateAvailable);
    }

    #[test]
    fn an_older_version_that_is_missing_does_not_matter_for_the_latest() {
        let mut book = new_book();

        let list = versions(&["0.2.0"], &["0.1.0"]);
        check_one(&mut book, true, Latest::Unsupported, Some(list));

        assert_eq!(one(&book).latest.as_deref(), Some("0.2.0"));
        assert_eq!(one(&book).problem, None);
        assert!(one(&book).versions_failed);
    }

    #[test]
    fn the_latest_stays_while_a_newer_version_may_be_missing() {
        let mut book = new_book();
        let missing = || versions(&["0.1.0"], &["0.2.0"]);

        // Nothing was known before, so nothing is known now.
        check_one(&mut book, true, Latest::Unsupported, Some(missing()));
        assert_eq!(one(&book).situation, Situation::Unknown);
        assert_eq!(one(&book).versions, ["0.1.0"]);
        assert_eq!(one(&book).problem, Some(Problem::CheckFailed));

        check_one(
            &mut book,
            true,
            Latest::Known(version("0.2.0")),
            Some(missing()),
        );
        assert_eq!(one(&book).problem, None);

        // 0.3.0 came out for another computer.
        for list in [Some(missing()), None] {
            check_one(&mut book, true, Latest::Unsupported, list);
            assert_eq!(one(&book).latest.as_deref(), Some("0.2.0"));
            assert_eq!(one(&book).versions, ["0.2.0", "0.1.0"]);
            assert_eq!(one(&book).problem, Some(Problem::CheckFailed));
            // One that runs by itself finds out no more, so it leaves the message.
            check_one(&mut book, false, Latest::Unsupported, Some(missing()));
            assert_eq!(one(&book).problem, Some(Problem::CheckFailed));
        }
    }

    #[test]
    fn an_old_list_does_not_bring_back_an_older_latest() {
        let mut book = new_book();
        let list = versions(&["0.1.0"], &[]);
        check_one(&mut book, true, Latest::Known(version("0.1.0")), Some(list));
        check_one(&mut book, true, Latest::Known(version("0.2.0")), None);

        // 0.3.0 came out for another computer, and the list does not arrive again.
        check_one(&mut book, true, Latest::Unsupported, None);

        assert_eq!(one(&book).latest.as_deref(), Some("0.2.0"));
        assert_eq!(one(&book).problem, Some(Problem::CheckFailed));
    }

    #[test]
    fn no_version_for_this_computer_is_said_only_when_all_were_read() {
        let mut book = new_book();
        assert!(book.start_check(false, minutes(1)));
        book.latest_found("one", Latest::Unsupported);
        book.latest_found("two", Latest::Known(version("0.2.0")));
        // The list may still bring an older one.
        assert_eq!(one(&book).situation, Situation::Unknown);
        book.finish_check(minutes(1));
        assert_eq!(one(&book).situation, Situation::Unknown);
        assert_eq!(book.state().checked_at, None, "it was not found out");

        let list = versions(&[], &["0.1.0"]);
        check_one(&mut book, false, Latest::Unsupported, Some(list));
        assert_eq!(one(&book).situation, Situation::Unknown);
        let list = versions(&[], &[]);
        check_one(&mut book, false, Latest::Unsupported, Some(list));
        assert_eq!(one(&book).situation, Situation::Unsupported);
        check_one(&mut book, false, Latest::Unsupported, None);
        assert_eq!(one(&book).situation, Situation::Unsupported);
    }

    #[test]
    fn the_installed_version_can_always_be_picked() {
        let mut book = new_book();
        book.installed_read("one", Some(version("0.0.9")));
        assert_eq!(one(&book).versions, ["0.0.9"]);

        let list = ["0.0.10", "0.0.8"];
        check(&mut book, false, Some("0.0.10"), Some(&list));
        assert_eq!(one(&book).versions, ["0.0.10", "0.0.9", "0.0.8"]);

        book.installed_read("one", Some(version("0.0.8")));
        assert_eq!(one(&book).versions, ["0.0.10", "0.0.8"]);
    }

    #[test]
    fn an_older_version_avoids_the_latest() {
        for from in [Some("0.2.0"), None, Some("0.1.0")] {
            let mut book = book_with(from);

            fail(&mut book, "0.1.1", Problem::PlaceFailed);
            assert_eq!(book.avoided("one"), None, "from {from:?}");

            install(&mut book, "0.1.1");
            assert_eq!(
                book.avoided("one"),
                Some(&version("0.2.0")),
                "from {from:?}"
            );
            assert_eq!(one(&book).situation, Situation::HeldBack);
            assert_eq!(book.avoided("two"), None);
        }
    }

    #[test]
    fn a_version_that_came_out_during_the_install_is_not_avoided() {
        let mut book = book_with(Some("0.1.1"));

        assert!(book.begin_install("one", &version("0.2.0")));
        let list = ["0.3.0", "0.2.0"];
        check(&mut book, false, Some("0.3.0"), Some(&list));
        book.installed_read("one", Some(version("0.2.0")));
        book.finish_install(Ok(Outcome::Placed));

        assert_eq!(book.avoided("one"), None);
        assert_eq!(one(&book).situation, Situation::UpdateAvailable);
    }

    #[test]
    fn reaching_the_latest_forgets_what_was_avoided() {
        let mut book = book_with(Some("0.2.0"));

        install(&mut book, "0.1.1");
        install(&mut book, "0.2.0");
        assert_eq!(book.avoided("one"), None);
        assert_eq!(one(&book).situation, Situation::Latest);

        // The app updated itself, even past the avoided version.
        for reached in ["0.2.0", "0.3.0"] {
            install(&mut book, "0.1.1");
            book.installed_read("one", Some(version("0.1.1")));
            book.installed_read("one", None);
            assert_eq!(book.avoided("one"), Some(&version("0.2.0")));
            book.installed_read("one", Some(version(reached)));
            assert_eq!(book.avoided("one"), None);
        }
    }

    #[test]
    fn a_problem_goes_away_when_trying_again() {
        let mut book = book_with(Some("0.1.1"));
        fail(&mut book, "0.2.0", Problem::DownloadFailed);
        assert_eq!(one(&book).problem, Some(Problem::DownloadFailed));
        assert_eq!(one(&book).tried.as_deref(), Some("0.2.0"));
        assert_eq!(one(&book).job, None);

        assert!(book.begin_install("one", &version("0.1.0")));
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).tried, None);

        // The app updated itself to a version that is still older than the latest.
        book.installed_read("one", Some(version("0.1.0")));
        book.finish_install(Ok(Outcome::ChangedMeanwhile));
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).tried, None);
        assert_eq!(one(&book).job, None);
        assert_eq!(book.avoided("one"), None);
    }

    #[test]
    fn a_problem_goes_away_when_the_version_arrives_after_all() {
        let mut book = book_with(Some("0.1.0"));
        fail(&mut book, "0.2.0", Problem::CloseFailed);

        // The app updated itself, but not to the version of the failed install.
        book.installed_read("one", Some(version("0.1.1")));
        assert_eq!(one(&book).problem, Some(Problem::CloseFailed));
        assert_eq!(one(&book).tried.as_deref(), Some("0.2.0"));

        book.installed_read("one", Some(version("0.2.0")));
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).tried, None);
    }

    #[test]
    fn an_older_version_that_arrives_late_avoids_the_latest() {
        let mut book = book_with(Some("0.2.0"));
        fail(&mut book, "0.1.1", Problem::PlaceFailed);
        // What counts is the latest version when the install began.
        let list = ["0.3.0", "0.2.0", "0.1.1"];
        check(&mut book, false, Some("0.3.0"), Some(&list));

        // Another version is not the one that was asked for.
        book.installed_read("one", Some(version("0.1.0")));
        assert_eq!(book.avoided("one"), None);

        book.installed_read("one", Some(version("0.1.1")));
        assert_eq!(book.avoided("one"), Some(&version("0.2.0")));
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).tried, None);
    }

    #[test]
    fn an_older_version_that_arrives_late_counts_without_its_message() {
        let mut book = book_with(Some("0.2.0"));
        fail(&mut book, "0.1.1", Problem::PlaceFailed);
        check(&mut book, true, None, None);
        assert_eq!(one(&book).problem, Some(Problem::CheckFailed));

        book.installed_read("one", Some(version("0.1.1")));

        assert_eq!(book.avoided("one"), Some(&version("0.2.0")));
        // It counts once. The owner may have installed it again later.
        book.installed_read("one", Some(version("0.2.0")));
        book.installed_read("one", Some(version("0.1.1")));
        assert_eq!(book.avoided("one"), None);
    }

    #[test]
    fn an_older_version_is_not_awaited_after_another_install() {
        let mut book = book_with(Some("0.1.0"));
        fail(&mut book, "0.1.1", Problem::PlaceFailed);
        fail(&mut book, "0.2.0", Problem::DownloadFailed);

        book.installed_read("one", Some(version("0.1.1")));

        assert_eq!(book.avoided("one"), None);
    }

    #[test]
    fn a_failure_goes_away_with_another_latest_version() {
        // A new version came out, or the failed one was withdrawn.
        for latest in ["0.3.0", "0.1.1"] {
            let mut book = book_with(Some("0.1.0"));
            fail(&mut book, "0.2.0", Problem::DownloadFailed);

            check(&mut book, false, Some("0.2.0"), None);
            assert_eq!(one(&book).problem, Some(Problem::DownloadFailed));
            check(&mut book, false, None, None);
            assert_eq!(one(&book).problem, Some(Problem::DownloadFailed));

            check(&mut book, false, Some(latest), None);
            assert_eq!(one(&book).problem, None, "{latest}");
            assert_eq!(one(&book).tried, None);
        }
    }

    #[test]
    fn a_failure_from_before_the_latest_was_known_goes_away_with_a_newer_one() {
        for (latest, problem) in [
            // It was the newest that could be picked, so nothing has changed.
            ("0.2.0", Some(Problem::DownloadFailed)),
            ("0.3.0", None),
        ] {
            for tried in ["0.2.0", "0.1.0"] {
                let mut book = new_book();
                check(&mut book, false, None, Some(&["0.2.0", "0.1.0"]));
                fail(&mut book, tried, Problem::DownloadFailed);
                check(&mut book, false, None, Some(&["0.2.0", "0.1.0"]));
                assert_eq!(one(&book).problem, Some(Problem::DownloadFailed));

                check(&mut book, false, Some(latest), None);
                assert_eq!(one(&book).problem, problem, "{tried}, then {latest}");
            }
        }
    }

    #[test]
    fn a_failure_is_told_when_the_latest_version_changed_during_the_install() {
        let mut book = book_with(Some("0.1.1"));
        assert!(book.begin_install("one", &version("0.2.0")));
        check(&mut book, false, Some("0.3.0"), None);
        book.finish_install(Err(Problem::DownloadFailed));
        assert_eq!(one(&book).problem, Some(Problem::DownloadFailed));

        check(&mut book, false, Some("0.3.0"), None);
        assert_eq!(one(&book).problem, None);
    }

    #[test]
    fn a_failure_goes_away_when_the_app_gets_past_its_version() {
        for (from, tried) in [("0.1.0", "0.1.1"), ("0.1.1", "0.1.0")] {
            let mut book = book_with(Some(from));
            fail(&mut book, tried, Problem::DownloadFailed);

            book.installed_read("one", Some(version(from)));
            // An installer that is still at work may hide the app for a moment.
            book.installed_read("one", None);
            book.installed_read("one", Some(version(from)));
            assert_eq!(one(&book).problem, Some(Problem::DownloadFailed), "{tried}");

            // The app updated itself.
            book.installed_read("one", Some(version("0.2.0")));
            assert_eq!(one(&book).problem, None, "{tried}");
            assert_eq!(one(&book).tried, None);
        }
    }

    #[test]
    fn an_app_that_got_past_the_version_during_the_install_has_no_failure() {
        let mut book = book_with(Some("0.1.0"));
        assert!(book.begin_install("one", &version("0.1.1")));
        book.installed_read("one", Some(version("0.2.0")));

        book.finish_install(Err(Problem::DownloadFailed));

        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).situation, Situation::Latest);
    }

    #[test]
    fn the_latest_version_that_arrives_late_avoids_nothing() {
        let mut book = book_with(Some("0.1.1"));
        fail(&mut book, "0.2.0", Problem::PlaceFailed);

        book.installed_read("one", Some(version("0.2.0")));

        assert_eq!(book.avoided("one"), None);
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).situation, Situation::Latest);
    }

    #[test]
    fn an_install_that_reached_its_version_has_not_failed() {
        let mut book = book_with(Some("0.2.0"));

        assert!(book.begin_install("one", &version("0.1.1")));
        assert!(book.start_placing());
        // The installer outlived its limit, but finished before the reading.
        book.installed_read("one", Some(version("0.1.1")));
        book.finish_install(Err(Problem::PlaceFailed));

        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).tried, None);
        assert_eq!(book.avoided("one"), Some(&version("0.2.0")));
        assert_eq!(one(&book).situation, Situation::HeldBack);
    }

    #[test]
    fn a_check_leaves_other_problems_and_installs_alone() {
        let mut book = book_with(Some("0.1.1"));
        fail(&mut book, "0.2.0", Problem::BadSignature);
        check(&mut book, true, Some("0.2.0"), None);
        assert_eq!(one(&book).problem, Some(Problem::BadSignature));
        assert_eq!(one(&book).tried.as_deref(), Some("0.2.0"));

        assert!(book.begin_install("one", &version("0.2.0")));
        check(&mut book, true, None, None);
        assert_eq!(one(&book).problem, None);
        assert_eq!(one(&book).job, Some(Job::Downloading { percent: None }));
        assert_eq!(book.state().apps[1].problem, Some(Problem::CheckFailed));
    }

    #[test]
    fn checks_every_hour() {
        let last = minutes(100);

        assert!(is_due(None, last));
        assert!(!is_due(Some(last), minutes(159)));
        assert!(is_due(Some(last), minutes(160)));
        assert!(is_due(Some(last), minutes(99)), "the clock was set back");
    }

    #[test]
    fn a_failed_check_is_not_repeated_at_once() {
        let mut book = new_book();

        assert!(book.start_check(false, minutes(0)));
        book.finish_check(minutes(1));

        assert!(!book.start_check(false, minutes(59)));
        assert!(book.start_check(false, minutes(60)));
    }

    #[test]
    fn one_check_at_a_time() {
        let mut book = new_book();
        assert!(book.start_check(false, minutes(0)));
        assert!(book.state().checking);

        // Now it counts as asked for.
        assert!(!book.start_check(true, minutes(1)));
        assert!(!book.start_check(false, minutes(200)));
        book.finish_check(minutes(2));

        assert_eq!(one(&book).problem, Some(Problem::CheckFailed));
        assert!(!book.state().checking);
        assert!(book.start_check(true, minutes(3)));
    }

    #[test]
    fn the_progress_is_a_percentage() {
        let mut book = book_with(Some("0.1.1"));
        assert!(book.begin_install("one", &version("0.2.0")));

        for (bytes, total, percent) in [
            (10, None, None),
            (0, Some(0), None),
            (0, Some(300), Some(0)),
            (299, Some(300), Some(99)),
            (300, Some(300), Some(100)),
            (400, Some(300), Some(100)),
            (u64::MAX, Some(u64::MAX), Some(100)),
        ] {
            book.received(bytes, total);
            assert_eq!(
                one(&book).job,
                Some(Job::Downloading { percent }),
                "{bytes} of {total:?}"
            );
        }
        assert!(book.start_placing());
        assert_eq!(one(&book).job, Some(Job::Placing));
    }

    #[test]
    fn the_launcher_stays_open_while_placing() {
        let mut book = book_with(Some("0.1.1"));

        assert!(book.begin_install("one", &version("0.2.0")));
        assert!(book.start_placing());
        assert!(!book.may_quit());
        book.finish_install(Err(Problem::PlaceFailed));
        assert!(book.may_quit());
    }

    #[test]
    fn nothing_is_placed_once_the_launcher_is_quitting() {
        let mut book = book_with(Some("0.1.1"));

        assert!(book.begin_install("one", &version("0.2.0")));
        assert!(book.may_quit(), "closing works while downloading");
        assert!(!book.start_placing());
        assert!(book.may_quit());
    }

    #[test]
    fn what_is_being_placed_is_the_last_when_the_launcher_ends() {
        let mut book = book_with(Some("0.1.1"));
        assert!(!book.is_placing());
        assert!(book.begin_install("one", &version("0.2.0")));
        assert!(!book.is_placing());
        assert!(book.start_placing());

        book.quit();
        assert!(book.is_placing());
        book.installed_read("one", Some(version("0.2.0")));
        book.finish_install(Ok(Outcome::Placed));
        assert!(!book.is_placing());

        assert!(book.begin_install("one", &version("0.1.1")));
        assert!(!book.start_placing());
    }

    #[test]
    fn an_app_that_an_install_left_closed_is_told() {
        let mut book = book_with(Some("0.1.1"));
        install(&mut book, "0.2.0");
        book.left_closed("one");
        assert_eq!(one(&book).problem, Some(Problem::OpenFailed));
        assert_eq!(one(&book).tried, None);
        assert_eq!(one(&book).situation, Situation::Latest);

        // Why the install failed matters more.
        fail(&mut book, "0.1.1", Problem::PlaceFailed);
        book.left_closed("one");
        assert_eq!(one(&book).problem, Some(Problem::PlaceFailed));
        assert_eq!(one(&book).tried.as_deref(), Some("0.1.1"));
    }

    #[test]
    fn a_failure_to_open_is_told_until_it_opens() {
        let mut book = book_with(Some("0.1.1"));
        assert!(book.can_open("one"));
        assert!(!book.can_open("three"));

        book.opened("one", false);
        assert_eq!(one(&book).problem, Some(Problem::OpenFailed));
        book.opened("one", true);
        assert_eq!(one(&book).problem, None);

        fail(&mut book, "0.2.0", Problem::CloseFailed);
        book.opened("one", true);
        assert_eq!(one(&book).problem, Some(Problem::CloseFailed));
        // `tried` belongs to the failed install, which is no longer what the row tells.
        book.opened("one", false);
        assert_eq!(one(&book).problem, Some(Problem::OpenFailed));
        assert_eq!(one(&book).tried, None);

        assert!(book.begin_install("one", &version("0.2.0")));
        assert!(!book.can_open("one"));
        assert!(book.can_open("two"));
        // It was being opened when the install began.
        book.opened("one", false);
        assert_eq!(one(&book).problem, None);
    }

    #[test]
    fn a_failure_to_open_goes_away_with_the_next_check() {
        let mut book = book_with(Some("0.1.1"));
        book.opened("one", false);
        check(&mut book, true, None, None);
        book.opened("one", false);

        check(&mut book, false, None, None);
        assert_eq!(one(&book).problem, Some(Problem::OpenFailed));
        check(&mut book, false, Some("0.2.0"), None);
        assert_eq!(one(&book).problem, None);
    }

    #[test]
    fn a_check_that_was_already_running_leaves_the_failure_to_open() {
        let open_fails: fn(&mut Book) = |book| book.opened("one", false);
        let left_closed: fn(&mut Book) = |book| {
            install(book, "0.2.0");
            book.left_closed("one");
        };
        for fails in [open_fails, left_closed] {
            let mut book = book_with(Some("0.1.1"));
            assert!(book.start_check(true, minutes(300)));
            fails(&mut book);
            for app in &CATALOG {
                book.latest_found(app.id, Latest::Known(version("0.2.0")));
            }
            book.finish_check(minutes(300));
            assert_eq!(one(&book).problem, Some(Problem::OpenFailed));

            check(&mut book, false, Some("0.2.0"), None);
            assert_eq!(one(&book).problem, None);
        }
    }

    #[test]
    fn a_failure_to_open_goes_away_with_another_installed_version() {
        for after in [Some("0.2.0"), Some("0.1.0"), None] {
            let mut book = book_with(Some("0.1.1"));
            book.opened("one", false);

            book.installed_read("one", Some(version("0.1.1")));
            assert_eq!(one(&book).problem, Some(Problem::OpenFailed));
            book.installed_read("one", after.map(version));
            assert_eq!(one(&book).problem, None, "{after:?}");
        }
    }

    #[test]
    fn why_an_install_failed() {
        for (problem, shown) in [
            (FetchProblem::Unreachable, Problem::DownloadFailed),
            (FetchProblem::Unsupported, Problem::DownloadFailed),
            (FetchProblem::BadSignature, Problem::BadSignature),
        ] {
            assert_eq!(Problem::from(problem), shown);
        }
        for (problem, shown) in [
            (InstallProblem::CloseFailed, Problem::CloseFailed),
            (InstallProblem::NotAllowed, Problem::NotAllowed),
            (InstallProblem::PlaceFailed, Problem::PlaceFailed),
        ] {
            assert_eq!(Problem::from(problem), shown);
        }
    }

    #[test]
    fn the_state_has_the_shape_the_window_expects() {
        let mut book = book_with(Some("0.1.1"));
        book.installed_read("two", None);
        assert!(book.start_check(true, minutes(120)));
        book.finish_check(minutes(120));
        fail(&mut book, "0.1.0", Problem::BadSignature);
        assert!(book.begin_install("two", &version("0.2.0")));
        book.received(62, Some(100));
        assert!(book.start_check(false, minutes(180)));

        assert_eq!(
            serde_json::to_value(book.state()).unwrap(),
            json!({
                "apps": [
                    {
                        "id": "one",
                        "name": "One",
                        "installed": "0.1.1",
                        "latest": "0.2.0",
                        "versions": ["0.2.0", "0.1.1", "0.1.0"],
                        "versionsFailed": false,
                        "situation": "updateAvailable",
                        "job": null,
                        "problem": "badSignature",
                        "tried": "0.1.0",
                    },
                    {
                        "id": "two",
                        "name": "Two",
                        "installed": null,
                        "latest": "0.2.0",
                        "versions": ["0.2.0", "0.1.1", "0.1.0"],
                        "versionsFailed": false,
                        "situation": "notInstalled",
                        "job": {"kind": "downloading", "percent": 62},
                        "problem": null,
                        "tried": null,
                    },
                ],
                "version": "0.1.0",
                "own": {"newVersion": null, "job": null, "problem": "checkFailed"},
                "checkedAt": 3_600_000,
                "checking": true,
            })
        );
        assert_eq!(
            serde_json::to_value(Job::Placing).unwrap(),
            json!({"kind": "placing"})
        );
    }

    /// 0.2.0 of the launcher was found.
    fn book_with_own_update() -> Book {
        let mut book = book_with(Some("0.1.1"));
        own_check(&mut book, false, Some(Some("0.2.0")));
        book
    }

    /// `None` is a failure, `Some(None)` says that nothing is newer. The apps get no answer.
    fn own_check(book: &mut Book, asked: bool, answer: Option<Option<&str>>) {
        let now = book.last_check.unwrap_or(UNIX_EPOCH) + CHECK_INTERVAL;
        assert!(book.start_check(asked, now));
        if let Some(newer) = answer {
            book.own_checked(newer.map(version));
        }
        book.finish_check(now);
    }

    fn own(book: &Book) -> OwnState {
        book.state().own
    }

    fn offer(number: &str) -> OwnState {
        OwnState {
            new_version: Some(number.into()),
            job: None,
            problem: None,
        }
    }

    const NOTHING_NEW: OwnState = OwnState {
        new_version: None,
        job: None,
        problem: None,
    };

    #[test]
    fn a_newer_launcher_is_offered() {
        let mut book = book_with(Some("0.1.1"));
        assert_eq!(own(&book), NOTHING_NEW);

        own_check(&mut book, false, Some(Some("0.2.0")));
        assert_eq!(own(&book), offer("0.2.0"));

        // It was withdrawn.
        own_check(&mut book, false, Some(None));
        assert_eq!(own(&book), NOTHING_NEW);
    }

    #[test]
    fn only_a_check_that_was_asked_for_tells_about_the_launcher() {
        let mut book = book_with_own_update();

        own_check(&mut book, false, None);
        assert_eq!(own(&book), offer("0.2.0"));

        own_check(&mut book, true, None);
        assert_eq!(own(&book).problem, Some(OwnProblem::CheckFailed));
        assert_eq!(own(&book).new_version.as_deref(), Some("0.2.0"));

        own_check(&mut book, false, Some(Some("0.2.0")));
        assert_eq!(own(&book), offer("0.2.0"));
    }

    #[test]
    fn the_time_of_the_check_does_not_need_the_launcher() {
        let mut book = new_book();

        check(&mut book, true, Some("0.2.0"), None);

        assert!(book.state().checked_at.is_some());
        assert_eq!(own(&book).problem, Some(OwnProblem::CheckFailed));
    }

    #[test]
    fn the_launcher_and_an_app_are_never_updated_together() {
        let mut book = book_with_own_update();

        assert!(book.begin_install("one", &version("0.2.0")));
        assert!(!book.begin_own_update());
        book.finish_install(Err(Problem::DownloadFailed));

        assert!(book.begin_own_update());
        assert!(!book.begin_own_update(), "only once");
        assert!(!book.begin_install("one", &version("0.2.0")));
        assert!(book.can_open("one"));
        book.own_update_failed();

        assert!(book.begin_install("one", &version("0.2.0")));
    }

    #[test]
    fn a_launcher_without_a_newer_version_is_not_updated() {
        assert!(!book_with(Some("0.1.1")).begin_own_update());
    }

    #[test]
    fn a_withdrawn_launcher_is_not_installed() {
        let mut book = book_with_own_update();
        assert!(book.begin_own_update());

        assert!(!book.own_found(None));

        assert_eq!(own(&book), NOTHING_NEW);
        assert!(!book.begin_own_update());
        assert!(book.begin_install("one", &version("0.2.0")));
    }

    #[test]
    fn a_newer_find_replaces_the_offer() {
        let mut book = book_with_own_update();
        assert!(book.begin_own_update());

        assert!(book.own_found(Some(version("0.3.0"))));
        book.own_received(62, Some(100));

        assert_eq!(own(&book).new_version.as_deref(), Some("0.3.0"));
        let percent = Some(62);
        assert_eq!(own(&book).job, Some(Job::Downloading { percent }));
    }

    #[test]
    fn a_check_during_the_update_changes_nothing() {
        let mut book = book_with_own_update();
        assert!(book.begin_own_update());
        let updating = own(&book);

        own_check(&mut book, true, Some(None));
        assert_eq!(own(&book), updating);
        own_check(&mut book, true, None);
        assert_eq!(own(&book), updating);
    }

    #[test]
    fn a_failed_update_can_be_tried_again() {
        let mut book = book_with_own_update();
        assert!(book.begin_own_update());
        book.own_update_failed();
        let failed = OwnState {
            problem: Some(OwnProblem::UpdateFailed),
            ..offer("0.2.0")
        };
        assert_eq!(own(&book), failed);

        // The same version is still the one that failed, also when no check gets through.
        own_check(&mut book, false, Some(Some("0.2.0")));
        assert_eq!(own(&book), failed);
        own_check(&mut book, true, None);
        assert_eq!(own(&book), failed);

        assert!(book.begin_own_update());
        assert_eq!(own(&book).problem, None);
        book.own_update_failed();
        own_check(&mut book, false, Some(Some("0.3.0")));
        assert_eq!(own(&book), offer("0.3.0"));
    }

    #[test]
    fn the_launcher_stays_open_only_while_it_is_replaced() {
        let mut book = book_with_own_update();
        assert!(book.begin_own_update());
        assert!(!book.is_placing());
        assert!(book.start_placing_own());
        assert_eq!(own(&book).job, Some(Job::Placing));
        assert!(!book.may_quit());

        assert!(book.own_update_placed());

        // Until it starts again, nothing else may begin.
        assert_eq!(own(&book).job, Some(Job::Placing));
        assert!(!book.begin_install("one", &version("0.2.0")));
        assert!(book.may_quit());
    }

    #[test]
    fn a_launcher_that_is_quitting_is_neither_replaced_nor_restarted() {
        let mut book = book_with_own_update();
        assert!(book.begin_own_update());
        assert!(book.may_quit(), "closing works while downloading");
        assert!(!book.start_placing_own());

        let mut book = book_with_own_update();
        assert!(book.begin_own_update());
        assert!(book.start_placing_own());
        book.quit();
        assert!(book.is_placing());
        assert!(!book.own_update_placed());
        assert!(!book.is_placing());
    }

    #[test]
    fn the_problems_of_the_launcher_have_camel_case_names() {
        for (problem, name) in [
            (OwnProblem::CheckFailed, "checkFailed"),
            (OwnProblem::UpdateFailed, "updateFailed"),
        ] {
            assert_eq!(serde_json::to_value(problem).unwrap(), name);
        }
    }

    #[test]
    fn the_problems_have_camel_case_names() {
        for (problem, name) in [
            (Problem::CheckFailed, "checkFailed"),
            (Problem::DownloadFailed, "downloadFailed"),
            (Problem::BadSignature, "badSignature"),
            (Problem::CloseFailed, "closeFailed"),
            (Problem::NotAllowed, "notAllowed"),
            (Problem::PlaceFailed, "placeFailed"),
            (Problem::OpenFailed, "openFailed"),
        ] {
            assert_eq!(serde_json::to_value(problem).unwrap(), name);
        }
    }
}
