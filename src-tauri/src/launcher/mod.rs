//! Ties the state to the network, to this computer and to the window: when it checks, how it
//! installs, and the commands of the window.
//!
//! What may take time runs in threads of its own, so that the main thread does not wait. The
//! only exception is the end of the launcher: `before_exit` waits there on purpose.

use std::collections::BTreeMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use semver::Version;
use tauri::async_runtime::block_on;
use tauri::{App, AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_updater::Update;

use crate::avoided::Avoided;
use crate::catalog::{CATALOG, ManagedApp};
use crate::installer::{self, Installed, Machine, Report};
use crate::machine::ThisMachine;
use crate::releases::{self, FetchProblem, Versions};
use crate::status::Latest;

pub mod book;
pub mod own;

use book::{Book, LauncherState, Problem};
use own::SelfUpdater;

const STATE_CHANGED: &str = "state-changed";
/// How often it looks whether a check is due.
const WATCH_INTERVAL: Duration = Duration::from_secs(60);
/// How long the launcher stays when it has to end while an app is being replaced.
const EXIT_LIMIT: Duration = Duration::from_secs(60);

/// Where the releases come from. The tests have one without a network.
pub trait Source: Send + Sync {
    fn latest(&self, app: &ManagedApp) -> Result<Latest, FetchProblem>;

    fn versions(&self, app: &ManagedApp) -> Result<Versions, FetchProblem>;

    /// `progress` gets the bytes received so far and the size of the file, if it is known.
    fn download(
        &self,
        app: &ManagedApp,
        version: &Version,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, FetchProblem>;
}

/// Which versions of one app have a file for this PC.
type KnownVersions = Arc<Mutex<BTreeMap<Version, bool>>>;

pub struct GitHub {
    app: AppHandle,
    known: Mutex<BTreeMap<&'static str, KnownVersions>>,
}

impl Source for GitHub {
    fn latest(&self, app: &ManagedApp) -> Result<Latest, FetchProblem> {
        block_on(releases::latest(&self.app, app))
    }

    fn versions(&self, app: &ManagedApp) -> Result<Versions, FetchProblem> {
        let known = lock(&self.known).entry(app.id).or_default().clone();
        block_on(releases::versions(&self.app, app, &known))
    }

    fn download(
        &self,
        app: &ManagedApp,
        version: &Version,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, FetchProblem> {
        block_on(releases::download(&self.app, app, version, progress))
    }
}

impl SelfUpdater for GitHub {
    type Update = Update;

    fn find_own(&self) -> Result<Option<(Version, Update)>, FetchProblem> {
        // `tauri dev` runs a bare executable, which a release must not replace.
        if tauri::is_dev() {
            return Ok(None);
        }
        block_on(releases::find_own(&self.app))
    }

    fn download_own(
        &self,
        update: &Update,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, FetchProblem> {
        block_on(releases::download_own(update, progress))
    }

    fn install_own(
        &self,
        update: Update,
        package: Vec<u8>,
    ) -> Result<(), tauri_plugin_updater::Error> {
        update.install(package)
    }

    fn restart(&self) {
        #[cfg(target_os = "macos")]
        match own::reopen(&self.app) {
            Ok(()) => return self.app.exit(0),
            Err(error) => eprintln!("cannot reopen the launcher in front: {error}"),
        }
        self.app.request_restart();
    }
}

/// The order of the locks: `reading` or `avoided` first, then `shared`, never the reverse.
pub struct Launcher<S, M> {
    catalog: &'static [ManagedApp],
    /// Held only for a moment, never during a request, a reading or an install, because the
    /// main thread takes it too.
    shared: Mutex<Shared>,
    /// Wakes whoever waits for a change of `shared`.
    changed: Condvar,
    /// Held from reading what is installed until the state has it, so that an older reading
    /// never replaces a newer one.
    reading: Mutex<()>,
    avoided: Mutex<Avoided>,
    source: S,
    machine: M,
}

struct Shared {
    book: Book,
    /// What the window was told last.
    told: LauncherState,
    /// Sending under the lock of the state keeps the order. Only the receiver, which has a
    /// thread of its own, emits.
    window: Sender<LauncherState>,
}

impl<S: Source + SelfUpdater, M: Machine> Launcher<S, M> {
    fn new(
        catalog: &'static [ManagedApp],
        version: String,
        avoided: Avoided,
        source: S,
        machine: M,
        window: Sender<LauncherState>,
    ) -> Self {
        let book = Book::new(catalog, version, &avoided);
        let told = book.state();
        Self {
            catalog,
            shared: Mutex::new(Shared { book, told, window }),
            changed: Condvar::new(),
            reading: Mutex::new(()),
            avoided: Mutex::new(avoided),
            source,
            machine,
        }
    }

    pub fn state(&self) -> LauncherState {
        lock(&self.shared).book.state()
    }

    pub fn may_quit(&self) -> bool {
        lock(&self.shared).book.may_quit()
    }

    /// Lets what is being placed end, with opening the app again, and saves the settings.
    /// Placing does not need the main thread, which waits here.
    fn before_exit(&self, limit: Duration) {
        let mut shared = lock(&self.shared);
        shared.book.quit();
        let (shared, waited) = self
            .changed
            .wait_timeout_while(shared, limit, |shared| shared.book.is_placing())
            .unwrap_or_else(PoisonError::into_inner);
        drop(shared);
        if waited.timed_out() {
            eprintln!("quitting before the install has ended");
        }
        // The thread of an install that has just ended may not have saved it yet.
        self.save_avoided();
    }

    /// Changes the state, and tells the window when something that it shows is different.
    fn change<T>(&self, change: impl FnOnce(&mut Book) -> T) -> T {
        let mut shared = lock(&self.shared);
        let result = change(&mut shared.book);
        let state = shared.book.state();
        if state != shared.told {
            shared.told = state.clone();
            // It fails only when nobody listens any more.
            let _ = shared.window.send(state);
        }
        // The window does not see everything that `before_exit` waits for.
        self.changed.notify_all();
        result
    }

    pub fn refresh_installed(&self) {
        for app in self.catalog {
            self.read(app);
        }
    }

    fn read(&self, app: &ManagedApp) -> Option<Installed> {
        let installed = {
            let _order = lock(&self.reading);
            let installed = self.machine.installed(app);
            let version = installed
                .as_ref()
                .map(|installed| installed.version.clone());
            self.change(|book| book.installed_read(app.id, version));
            installed
        };
        // The app may have reached the avoided version, or an older one may have arrived late.
        self.save_avoided();
        installed
    }

    /// Without it, the avoided version counts until the launcher closes.
    fn save_avoided(&self) {
        let mut avoided = lock(&self.avoided);
        for app in self.catalog {
            let (version, rollback) = {
                let book = &lock(&self.shared).book;
                (
                    book.avoided(app.id).cloned(),
                    book.rollback(app.id).cloned(),
                )
            };
            if let Err(error) = avoided.set(app.id, version, rollback) {
                eprintln!("cannot save the settings: {error}");
            }
        }
    }

    /// Returns when the check has ended, or at once when none should run now.
    pub fn check(&self, asked: bool) {
        if !self.change(|book| book.start_check(asked, SystemTime::now())) {
            return;
        }
        caught(|| self.refresh_installed());
        // Whatever gets no answer, even because of a panic, has failed.
        caught(|| {
            thread::scope(|scope| {
                scope.spawn(|| self.find_own());
                for app in self.catalog {
                    scope.spawn(|| self.find_latest(app));
                    scope.spawn(|| self.find_versions(app));
                }
            });
        });
        self.change(|book| book.finish_check(SystemTime::now()));
    }

    fn find_latest(&self, app: &ManagedApp) {
        match self.source.latest(app) {
            Ok(latest) => self.change(|book| book.latest_found(app.id, latest)),
            Err(problem) => eprintln!("cannot check {}: {problem:?}", app.id),
        }
    }

    fn find_versions(&self, app: &ManagedApp) {
        match self.source.versions(app) {
            Ok(versions) => self.change(|book| book.versions_found(app.id, versions)),
            Err(problem) => eprintln!("cannot list the versions of {}: {problem:?}", app.id),
        }
    }

    fn find_own(&self) {
        match self.source.find_own() {
            Ok(found) => self.change(|book| book.own_checked(found.map(|(newer, _)| newer))),
            Err(problem) => eprintln!("cannot check the launcher: {problem:?}"),
        }
    }

    /// Updates the launcher itself and restarts it. Returns at once when it cannot begin.
    pub fn update_launcher(&self) {
        if !self.change(Book::begin_own_update) {
            return;
        }
        let result = caught(|| self.replace_launcher()).unwrap_or(Err("a panic".into()));
        if let Err(reason) = result {
            eprintln!("cannot update the launcher: {reason}");
            self.change(Book::own_update_failed);
        }
    }

    fn replace_launcher(&self) -> Result<(), String> {
        let fetching = |problem: FetchProblem| format!("{problem:?}");
        // What was found before may have been withdrawn or replaced.
        let (newer, update) = self.source.find_own().map_err(fetching)?.unzip();
        if !self.change(|book| book.own_found(newer)) {
            return Ok(());
        }
        let Some(update) = update else { return Ok(()) };
        let package = self
            .source
            .download_own(&update, &mut |bytes, total| {
                self.change(|book| book.own_received(bytes, total));
            })
            .map_err(fetching)?;
        if !self.change(Book::start_placing_own) {
            // Nobody sees this.
            return Err("the launcher is quitting".into());
        }
        // On Windows the launcher ends in there, without `before_exit`.
        self.save_avoided();
        self.source
            .install_own(update, package)
            .map_err(|error| error.to_string())?;
        if self.change(Book::own_update_placed) {
            self.source.restart();
        }
        Ok(())
    }

    /// Returns when the install has ended, or at once when it cannot begin.
    /// `shown` is the installed version that the window showed. When the app is
    /// no longer at it, what was asked for may now mean going back without the
    /// question the window asks first, so nothing is done.
    pub fn install(&self, id: &str, version: &Version, shown: Option<&Version>) {
        let Some(app) = self.find(id) else { return };
        let begun = self.change(|book| {
            // Read under the same lock as the install begins.
            let from = book.installed(id).cloned();
            if from.as_ref() != shown {
                eprintln!(
                    "not installing {id} {version}: the window showed {shown:?}, not {from:?}"
                );
                return None;
            }
            book.begin_install(id, version).then_some(from)
        });
        let Some(from) = begun else { return };

        let report = caught(|| self.download_and_place(app, from.as_ref(), version))
            .unwrap_or(Err(Problem::PlaceFailed));
        let left_closed = report.is_ok_and(|report| report.left_closed);
        let result = report.and_then(|report| Ok(report.result?));
        caught(|| self.read(app));
        self.change(|book| {
            book.finish_install(result);
            if left_closed {
                book.left_closed(id);
            }
        });
        self.save_avoided();
    }

    fn download_and_place(
        &self,
        app: &ManagedApp,
        from: Option<&Version>,
        version: &Version,
    ) -> Result<Report, Problem> {
        let package = self.source.download(app, version, &mut |bytes, total| {
            self.change(|book| book.received(bytes, total));
        })?;
        if !self.change(Book::start_placing) {
            // The launcher is quitting, so nobody sees this.
            return Err(Problem::PlaceFailed);
        }
        // An installer can outlive the launcher.
        self.save_avoided();
        Ok(installer::install(
            &self.machine,
            app,
            from,
            version,
            &package,
        ))
    }

    pub fn open(&self, id: &str) {
        let Some(app) = self.find(id) else { return };
        if !lock(&self.shared).book.can_open(id) {
            return;
        }
        let opened = caught(|| match self.read(app) {
            Some(installed) => self.machine.open(&installed, false),
            None => Err(io::ErrorKind::NotFound.into()),
        });
        if let Some(Err(error)) = &opened {
            eprintln!("cannot open {id}: {error}");
        }
        self.change(|book| book.opened(id, matches!(opened, Some(Ok(())))));
    }

    fn find(&self, id: &str) -> Option<&'static ManagedApp> {
        self.catalog.iter().find(|app| app.id == id)
    }
}

/// The state is changed only by `Book`, so it is whole even after a panic elsewhere.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `None` after a panic, which has already been printed. Without this, an install or a check
/// would never end for the window.
fn caught<T>(work: impl FnOnce() -> T) -> Option<T> {
    // Nothing half changed is seen afterwards: see `lock`.
    catch_unwind(AssertUnwindSafe(work)).ok()
}

/// The launcher of the running app.
pub type Current = Arc<Launcher<GitHub, ThisMachine>>;

/// Must run before the event loop, because the window may ask for the state at once.
pub fn start(app: &App) -> tauri::Result<()> {
    let settings = app.path().app_config_dir()?.join("settings.json");
    let source = GitHub {
        app: app.handle().clone(),
        known: Mutex::default(),
    };
    let (window, states) = mpsc::channel();
    let launcher: Current = Arc::new(Launcher::new(
        CATALOG,
        app.package_info().version.to_string(),
        Avoided::load(settings),
        source,
        ThisMachine::new(),
        window,
    ));
    app.manage(launcher.clone());

    let emitter = app.handle().clone();
    thread::spawn(move || {
        for state in states {
            if let Err(error) = emitter.emit(STATE_CHANGED, state) {
                eprintln!("cannot tell the window: {error}");
            }
        }
    });

    thread::spawn(move || {
        loop {
            launcher.check(false);
            thread::sleep(WATCH_INTERVAL);
        }
    });
    Ok(())
}

/// Keeps the launcher open while an app is being replaced.
pub fn on_event(app: &AppHandle, event: RunEvent) {
    let launcher = app.state::<Current>();
    match event {
        RunEvent::WindowEvent {
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if !launcher.may_quit() => api.prevent_close(),
        RunEvent::ExitRequested { api, .. } if !launcher.may_quit() => api.prevent_exit(),
        // The only event for ⌘Q, the Dock and a logout, and too late to refuse.
        RunEvent::Exit => launcher.before_exit(EXIT_LIMIT),
        _ => {}
    }
}

#[tauri::command]
pub fn get_state(launcher: State<'_, Current>) -> LauncherState {
    launcher.state()
}

#[tauri::command]
pub fn check_now(launcher: State<'_, Current>) {
    in_background(&launcher, |launcher| launcher.check(true));
}

#[tauri::command]
pub fn install_version(
    launcher: State<'_, Current>,
    id: String,
    version: String,
    installed: Option<String>,
) {
    let versions = Version::parse(&version).and_then(|version| {
        let installed = installed.as_deref().map(Version::parse).transpose()?;
        Ok((version, installed))
    });
    match versions {
        Ok((version, installed)) => in_background(&launcher, move |launcher| {
            launcher.install(&id, &version, installed.as_ref())
        }),
        // Only versions that can be read are ever offered or shown.
        Err(error) => eprintln!("cannot install {id} {version:?} over {installed:?}: {error}"),
    }
}

#[tauri::command]
pub fn open_app(launcher: State<'_, Current>, id: String) {
    in_background(&launcher, move |launcher| launcher.open(&id));
}

#[tauri::command]
pub fn update_launcher(launcher: State<'_, Current>) {
    in_background(&launcher, |launcher| launcher.update_launcher());
}

#[tauri::command]
pub fn refresh_installed(launcher: State<'_, Current>) {
    in_background(&launcher, |launcher| launcher.refresh_installed());
}

/// Commands run in the main thread, which must not wait.
fn in_background(
    launcher: &Current,
    work: impl FnOnce(&Launcher<GitHub, ThisMachine>) + Send + 'static,
) {
    let launcher = launcher.clone();
    thread::spawn(move || work(&launcher));
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::Receiver;
    use std::time::Instant;

    use tempfile::{TempDir, tempdir};

    use super::book::Job;
    use super::own::OwnProblem;
    use super::*;
    use crate::installer::{Closing, InstallProblem};
    use crate::status::Situation;

    const ID: &str = "display-control";
    /// A limit that is never reached.
    const LONG: Duration = Duration::from_secs(60);

    type Progress<'a> = &'a mut dyn FnMut(u64, Option<u64>);
    type Download = Box<dyn Fn(Progress) -> Result<Vec<u8>, FetchProblem> + Send + Sync>;
    type Place = Box<dyn Fn() -> Result<(), InstallProblem> + Send + Sync>;
    type Replace = Box<dyn Fn() -> Result<(), tauri_plugin_updater::Error> + Send + Sync>;

    /// 0.2.0 is the latest version, and 0.1.1 and 0.1.0 can be picked too.
    struct FakeSource {
        check_panics: bool,
        download: Download,
        /// What is newer than the launcher itself.
        newer: Option<&'static str>,
        replace: Replace,
        /// What was done for the launcher itself.
        own_calls: Mutex<Vec<&'static str>>,
    }

    impl SelfUpdater for FakeSource {
        type Update = ();

        fn find_own(&self) -> Result<Option<(Version, ())>, FetchProblem> {
            assert!(!self.check_panics, "a panic for the test");
            lock(&self.own_calls).push("find");
            Ok(self.newer.map(|newer| (version(newer), ())))
        }

        fn download_own(&self, _: &(), progress: Progress) -> Result<Vec<u8>, FetchProblem> {
            lock(&self.own_calls).push("download");
            (self.download)(progress)
        }

        fn install_own(&self, (): (), package: Vec<u8>) -> Result<(), tauri_plugin_updater::Error> {
            assert_eq!(package, [7]);
            lock(&self.own_calls).push("install");
            (self.replace)()
        }

        fn restart(&self) {
            lock(&self.own_calls).push("restart");
        }
    }

    impl Source for FakeSource {
        fn latest(&self, _: &ManagedApp) -> Result<Latest, FetchProblem> {
            assert!(!self.check_panics, "a panic for the test");
            Ok(Latest::Known(version("0.2.0")))
        }

        fn versions(&self, _: &ManagedApp) -> Result<Versions, FetchProblem> {
            Ok(Versions {
                found: ["0.2.0", "0.1.1", "0.1.0"].map(version).into(),
                missing: Vec::new(),
            })
        }

        fn download(
            &self,
            _: &ManagedApp,
            _: &Version,
            progress: Progress,
        ) -> Result<Vec<u8>, FetchProblem> {
            (self.download)(progress)
        }
    }

    struct FakeMachine {
        installed: Mutex<Option<Version>>,
        running: Mutex<bool>,
        place: Place,
        opens: bool,
        /// Whether it was in the background, for each time the app was opened.
        opened: Mutex<Vec<bool>>,
    }

    impl Machine for FakeMachine {
        type Prepared = Version;

        fn installed(&self, _: &ManagedApp) -> Option<Installed> {
            let version = lock(&self.installed).clone()?;
            Some(Installed {
                version,
                path: "/Applications/App.app".into(),
            })
        }

        fn prepare(
            &self,
            _: &ManagedApp,
            version: &Version,
            _: &[u8],
        ) -> Result<Version, InstallProblem> {
            Ok(version.clone())
        }

        fn wait_for_other_installer(&self, _: &ManagedApp) -> bool {
            true
        }

        fn is_running(&self, _: &Installed) -> bool {
            *lock(&self.running)
        }

        fn close(&self, _: &Installed) -> Closing {
            *lock(&self.running) = false;
            Closing::Closed
        }

        fn place(
            &self,
            _: &ManagedApp,
            _: Option<&Installed>,
            prepared: Version,
        ) -> Result<(), InstallProblem> {
            (self.place)()?;
            *lock(&self.installed) = Some(prepared);
            Ok(())
        }

        fn open(&self, _: &Installed, in_background: bool) -> io::Result<()> {
            lock(&self.opened).push(in_background);
            if self.opens {
                Ok(())
            } else {
                Err(io::Error::other("cannot open"))
            }
        }
    }

    struct Trial {
        launcher: Launcher<FakeSource, FakeMachine>,
        window: Receiver<LauncherState>,
        settings: PathBuf,
        folder: TempDir,
    }

    impl Trial {
        fn new(installed: Option<&str>) -> Self {
            Self::with_settings_in(tempdir().unwrap(), installed)
        }

        /// The launcher was closed and opened again. Meanwhile the app came to `installed`.
        fn reopened(self, installed: Option<&str>) -> Self {
            Self::with_settings_in(self.folder, installed)
        }

        fn with_settings_in(folder: TempDir, installed: Option<&str>) -> Self {
            let settings = folder.path().join("settings.json");
            let (sender, window) = mpsc::channel();
            let source = FakeSource {
                check_panics: false,
                download: Box::new(|_| Ok(Vec::new())),
                newer: None,
                replace: Box::new(|| Ok(())),
                own_calls: Mutex::default(),
            };
            let machine = FakeMachine {
                installed: Mutex::new(installed.map(version)),
                running: Mutex::new(false),
                place: Box::new(|| Ok(())),
                opens: true,
                opened: Mutex::default(),
            };
            let avoided = Avoided::load(settings.clone());
            Self {
                launcher: Launcher::new(CATALOG, "0.1.0".into(), avoided, source, machine, sender),
                window,
                settings,
                folder,
            }
        }

        fn on_download(
            mut self,
            download: impl Fn(Progress) -> Result<Vec<u8>, FetchProblem> + Send + Sync + 'static,
        ) -> Self {
            self.launcher.source.download = Box::new(download);
            self
        }

        fn on_place(
            mut self,
            place: impl Fn() -> Result<(), InstallProblem> + Send + Sync + 'static,
        ) -> Self {
            self.launcher.machine.place = Box::new(place);
            self
        }

        /// 0.2.0 of the launcher itself is out, and `replace` puts it in place.
        fn with_own_update(
            mut self,
            replace: impl Fn() -> Result<(), tauri_plugin_updater::Error> + Send + Sync + 'static,
        ) -> Self {
            self.launcher.source.newer = Some("0.2.0");
            self.launcher.source.replace = Box::new(replace);
            self.on_download(|progress| {
                progress(1, Some(1));
                Ok(vec![7])
            })
        }

        /// What was done for the launcher itself since the last call.
        fn own_calls(&self) -> Vec<&'static str> {
            std::mem::take(&mut lock(&self.launcher.source.own_calls))
        }

        /// Checks first, because only a version that is known can be installed.
        fn checked(self) -> Self {
            self.launcher.check(false);
            self.sent();
            self
        }

        /// As the window does when it shows the state as it is now.
        fn install(&self, number: &str) {
            let shown = self.app().installed.map(|shown| version(&shown));
            self.launcher.install(ID, &version(number), shown.as_ref());
        }

        /// What the window was told since the last call.
        fn sent(&self) -> Vec<LauncherState> {
            self.window.try_iter().collect()
        }

        fn app(&self) -> book::AppState {
            self.launcher.state().apps.remove(0)
        }

        fn saved(&self) -> Option<Version> {
            Avoided::load(self.settings.clone()).get(ID).cloned()
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn a_check_finds_out_everything() {
        let trial = Trial::new(Some("0.1.1"));

        trial.launcher.check(false);

        let state = trial.launcher.state();
        assert_eq!(state.apps[0].installed.as_deref(), Some("0.1.1"));
        assert_eq!(state.apps[0].versions, ["0.2.0", "0.1.1", "0.1.0"]);
        assert_eq!(state.apps[0].situation, Situation::UpdateAvailable);
        assert!(state.checked_at.is_some());
        assert!(!state.checking);
        let sent = trial.sent();
        assert!(sent[0].checking);
        assert_eq!(sent.last(), Some(&state));

        // Not due again.
        trial.launcher.check(false);
        assert_eq!(trial.sent(), []);
    }

    #[test]
    fn a_panic_in_a_check_is_a_failed_check() {
        let mut trial = Trial::new(Some("0.1.1"));
        trial.launcher.source.check_panics = true;

        trial.launcher.check(true);

        assert_eq!(trial.app().problem, Some(Problem::CheckFailed));
        assert_eq!(trial.app().installed.as_deref(), Some("0.1.1"));
        assert!(!trial.launcher.state().checking);
        assert_eq!(trial.launcher.state().checked_at, None);

        trial.launcher.source.check_panics = false;
        trial.launcher.check(true);
        assert_eq!(trial.app().problem, None);
    }

    #[test]
    fn the_window_is_told_each_step_of_an_install_once() {
        let trial = Trial::new(Some("0.1.1"))
            .on_download(|progress| {
                for bytes in [0, 5, 10, 14, 1000] {
                    progress(bytes, Some(1000));
                }
                Ok(Vec::new())
            })
            .checked();

        trial.install("0.2.0");

        let sent = trial.sent();
        let downloading = |percent| Some(Job::Downloading { percent });
        let steps: Vec<_> = sent
            .iter()
            .map(|state| {
                (
                    state.apps[0].installed.as_deref().unwrap(),
                    state.apps[0].job,
                )
            })
            .collect();
        assert_eq!(
            steps,
            [
                ("0.1.1", downloading(None)),
                ("0.1.1", downloading(Some(0))),
                ("0.1.1", downloading(Some(1))),
                ("0.1.1", downloading(Some(100))),
                ("0.1.1", Some(Job::Placing)),
                ("0.2.0", Some(Job::Placing)),
                ("0.2.0", None),
            ]
        );
        assert_eq!(sent.last(), Some(&trial.launcher.state()));
        assert_eq!(trial.app().situation, Situation::Latest);
        assert_eq!(trial.app().problem, None);
    }

    #[test]
    fn an_install_begins_only_from_the_version_the_window_showed() {
        for (installed, shown) in [
            (Some("0.1.1"), Some("0.1.0")),
            (Some("0.1.1"), None),
            (None, Some("0.1.1")),
        ] {
            let downloads = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&downloads);
            let trial = Trial::new(installed)
                .on_download(move |_| {
                    count.fetch_add(1, Ordering::SeqCst);
                    Ok(Vec::new())
                })
                .checked();
            let before = trial.app();
            let shown = shown.map(version);

            trial
                .launcher
                .install(ID, &version("0.2.0"), shown.as_ref());

            assert_eq!(
                downloads.load(Ordering::SeqCst),
                0,
                "{installed:?} {shown:?}"
            );
            assert_eq!(trial.sent(), [], "{installed:?} {shown:?}");
            assert_eq!(trial.app(), before);

            // With what is really there, it goes on.
            trial.install("0.2.0");
            assert_eq!(downloads.load(Ordering::SeqCst), 1);
            assert_eq!(trial.app().installed.as_deref(), Some("0.2.0"));
        }
    }

    #[test]
    fn a_failed_install_ends_with_its_reason() {
        let download = Trial::new(Some("0.1.1"))
            .on_download(|_| Err(FetchProblem::BadSignature))
            .on_place(|| panic!("nothing was downloaded"));
        let place = Trial::new(Some("0.1.1")).on_place(|| Err(InstallProblem::NotAllowed));

        for (trial, problem) in [
            (download, Problem::BadSignature),
            (place, Problem::NotAllowed),
        ] {
            let trial = trial.checked();
            trial.install("0.2.0");

            assert_eq!(trial.app().problem, Some(problem));
            assert_eq!(trial.app().tried.as_deref(), Some("0.2.0"));
            assert_eq!(trial.app().installed.as_deref(), Some("0.1.1"));
            assert_eq!(trial.app().job, None);
        }
    }

    #[test]
    fn an_app_that_cannot_be_opened_again_is_told() {
        let mut trial = Trial::new(Some("0.1.1")).checked();
        *lock(&trial.launcher.machine.running) = true;
        trial.launcher.machine.opens = false;

        trial.install("0.2.0");

        assert_eq!(trial.app().installed.as_deref(), Some("0.2.0"));
        assert_eq!(trial.app().problem, Some(Problem::OpenFailed));
        assert_eq!(trial.app().tried, None);
        assert_eq!(*lock(&trial.launcher.machine.opened), [true]);
    }

    #[test]
    fn a_panic_in_an_install_ends_it() {
        let download = Trial::new(None).on_download(|_| panic!("a panic for the test"));
        let place = Trial::new(None).on_place(|| panic!("a panic for the test"));

        for trial in [download, place] {
            let mut trial = trial.checked();
            trial.install("0.2.0");
            assert_eq!(trial.app().job, None);
            assert_eq!(trial.app().problem, Some(Problem::PlaceFailed));

            trial.launcher.source.download = Box::new(|_| Ok(Vec::new()));
            trial.launcher.machine.place = Box::new(|| Ok(()));
            trial.install("0.2.0");
            assert_eq!(trial.app().installed.as_deref(), Some("0.2.0"));
            assert_eq!(trial.app().problem, None);
        }
    }

    #[test]
    fn an_app_that_updated_itself_is_only_read_again() {
        let trial = Trial::new(Some("0.1.0"))
            .on_place(|| panic!("nothing may be placed"))
            .checked();
        *lock(&trial.launcher.machine.installed) = Some(version("0.1.1"));

        trial.install("0.2.0");

        assert_eq!(trial.app().installed.as_deref(), Some("0.1.1"));
        assert_eq!(trial.app().problem, None);
        assert_eq!(trial.app().job, None);
        assert_eq!(trial.saved(), None);
    }

    #[test]
    fn the_avoided_version_is_saved_and_forgotten() {
        let trial = Trial::new(Some("0.2.0")).checked();

        trial.install("0.1.1");
        assert_eq!(trial.app().situation, Situation::HeldBack);
        assert_eq!(trial.saved(), Some(version("0.2.0")));

        // The app updated itself.
        *lock(&trial.launcher.machine.installed) = Some(version("0.2.0"));
        trial.launcher.refresh_installed();
        assert_eq!(trial.app().situation, Situation::Latest);
        assert_eq!(trial.saved(), None);
    }

    #[test]
    fn the_avoided_version_is_saved_when_the_older_one_arrives_late() {
        let trial = Trial::new(Some("0.2.0"))
            .on_place(|| Err(InstallProblem::PlaceFailed))
            .checked();
        trial.install("0.1.1");
        assert_eq!(trial.app().problem, Some(Problem::PlaceFailed));
        assert_eq!(trial.saved(), None);

        // The installer outlived its limit.
        *lock(&trial.launcher.machine.installed) = Some(version("0.1.1"));
        trial.launcher.refresh_installed();

        assert_eq!(trial.app().problem, None);
        assert_eq!(trial.app().situation, Situation::HeldBack);
        assert_eq!(trial.saved(), Some(version("0.2.0")));
    }

    #[test]
    fn an_older_version_that_arrives_while_the_launcher_is_closed_counts() {
        let trial = Trial::new(Some("0.2.0"))
            .on_place(|| Err(InstallProblem::PlaceFailed))
            .checked();
        trial.install("0.1.1");

        // The installer ends before the launcher is opened again.
        let trial = trial.reopened(Some("0.1.1")).checked();
        assert_eq!(trial.app().situation, Situation::HeldBack);
        assert_eq!(trial.saved(), Some(version("0.2.0")));

        // It counts once.
        let trial = trial.reopened(Some("0.2.0")).checked();
        assert_eq!(trial.saved(), None);
        let trial = trial.reopened(Some("0.1.1")).checked();
        assert_eq!(trial.app().situation, Situation::UpdateAvailable);
    }

    #[test]
    fn an_installer_that_outlives_a_killed_launcher_counts() {
        let trial = Trial::new(Some("0.2.0"));
        let (settings, then) = (
            trial.settings.clone(),
            trial.settings.with_extension("then"),
        );
        let (from, to) = (settings.clone(), then.clone());
        let trial = trial
            .on_place(move || {
                fs::copy(&from, &to).expect("the settings are saved before");
                Ok(())
            })
            .checked();
        trial.install("0.1.1");
        // As if the launcher had ended while the installer was at work.
        fs::rename(then, settings).unwrap();

        let trial = trial.reopened(Some("0.1.1")).checked();

        assert_eq!(trial.app().situation, Situation::HeldBack);
        assert_eq!(trial.saved(), Some(version("0.2.0")));
    }

    #[test]
    fn an_avoided_version_that_cannot_be_saved_still_counts() {
        let trial = Trial::new(Some("0.2.0")).checked();
        // A folder where the file should be makes every write fail.
        fs::create_dir(&trial.settings).unwrap();

        trial.install("0.1.1");
        trial.launcher.refresh_installed();

        assert_eq!(trial.app().situation, Situation::HeldBack);
        assert_eq!(trial.app().problem, None);
    }

    #[test]
    fn only_quitting_and_other_work_wait_while_placing() {
        let barrier = Arc::new(Barrier::new(2));
        let in_place = barrier.clone();
        let trial = Trial::new(Some("0.1.1"))
            .on_place(move || {
                in_place.wait();
                in_place.wait();
                Ok(())
            })
            .checked();
        let launcher = &trial.launcher;

        thread::scope(|scope| {
            scope.spawn(|| launcher.install(ID, &version("0.2.0"), Some(&version("0.1.1"))));
            barrier.wait();
            let job = launcher.state().apps[0].job;
            let may_quit = launcher.may_quit();
            // Both return at once and change nothing.
            launcher.install(ID, &version("0.1.0"), Some(&version("0.1.1")));
            launcher.open(ID);
            // Before the assertions, so that a failed one does not leave the thread waiting.
            barrier.wait();

            assert_eq!(job, Some(Job::Placing));
            assert!(!may_quit);
        });

        assert_eq!(trial.app().installed.as_deref(), Some("0.2.0"));
        assert!(lock(&launcher.machine.opened).is_empty());
        assert!(launcher.may_quit());
    }

    #[test]
    fn nothing_is_placed_after_quitting_during_a_download() {
        let barrier = Arc::new(Barrier::new(2));
        let in_download = barrier.clone();
        let trial = Trial::new(Some("0.1.1"))
            .on_download(move |_| {
                in_download.wait();
                in_download.wait();
                Ok(Vec::new())
            })
            .checked();
        let launcher = &trial.launcher;

        thread::scope(|scope| {
            scope.spawn(|| launcher.install(ID, &version("0.2.0"), Some(&version("0.1.1"))));
            barrier.wait();
            let may_quit = launcher.may_quit();
            barrier.wait();

            assert!(may_quit);
        });

        assert_eq!(*lock(&launcher.machine.installed), Some(version("0.1.1")));
    }

    #[test]
    fn the_exit_waits_only_while_placing() {
        let trial = Trial::new(Some("0.2.0")).checked();
        let start = Instant::now();
        trial.launcher.before_exit(LONG);
        assert!(start.elapsed() < LONG);

        let barrier = Arc::new(Barrier::new(2));
        let in_download = barrier.clone();
        let trial = Trial::new(Some("0.1.1"))
            .on_download(move |_| {
                in_download.wait();
                in_download.wait();
                Ok(Vec::new())
            })
            .checked();
        let launcher = &trial.launcher;
        thread::scope(|scope| {
            scope.spawn(|| launcher.install(ID, &version("0.2.0"), Some(&version("0.1.1"))));
            barrier.wait();
            let start = Instant::now();
            launcher.before_exit(LONG);
            let waited = start.elapsed();
            barrier.wait();
            assert!(waited < LONG);
        });
        assert_eq!(trial.app().installed.as_deref(), Some("0.1.1"));
    }

    #[test]
    fn the_exit_waits_until_the_install_has_ended() {
        let barrier = Arc::new(Barrier::new(2));
        let in_place = barrier.clone();
        let trial = Trial::new(Some("0.2.0"))
            .on_place(move || {
                in_place.wait();
                in_place.wait();
                Ok(())
            })
            .checked();
        let (launcher, settings) = (&trial.launcher, &trial.settings);
        let (ended, end) = mpsc::channel();

        thread::scope(|scope| {
            scope.spawn(|| launcher.install(ID, &version("0.1.1"), Some(&version("0.2.0"))));
            barrier.wait();

            // It gives up at the limit.
            launcher.before_exit(Duration::from_millis(1));
            let job = launcher.state().apps[0].job;

            scope.spawn(|| {
                launcher.before_exit(LONG);
                let saved = Avoided::load(settings.clone()).get(ID).cloned();
                ended.send((launcher.state(), saved)).unwrap();
            });
            let early = end.recv_timeout(Duration::from_millis(100));
            // Before the assertions, so that a failed one does not leave the thread waiting.
            barrier.wait();

            assert_eq!(job, Some(Job::Placing));
            assert!(early.is_err(), "it did not wait");
            let (state, saved) = end.recv().unwrap();
            assert_eq!(state.apps[0].job, None);
            assert_eq!(state.apps[0].installed.as_deref(), Some("0.1.1"));
            assert_eq!(saved, Some(version("0.2.0")));
        });
    }

    #[test]
    fn the_launcher_is_replaced_and_restarted() {
        let trial = Trial::new(None).with_own_update(|| Ok(())).checked();
        assert_eq!(trial.own_calls(), ["find"]);
        let offered = trial.launcher.state().own;
        assert_eq!(offered.new_version.as_deref(), Some("0.2.0"));

        trial.launcher.update_launcher();

        assert_eq!(
            trial.own_calls(),
            ["find", "download", "install", "restart"]
        );
        let jobs: Vec<_> = trial.sent().iter().map(|state| state.own.job).collect();
        let downloading = |percent| Some(Job::Downloading { percent });
        assert_eq!(
            jobs,
            [
                downloading(None),
                downloading(Some(100)),
                Some(Job::Placing)
            ]
        );
    }

    #[test]
    fn a_withdrawn_launcher_is_not_downloaded() {
        let mut trial = Trial::new(None).with_own_update(|| Ok(())).checked();
        trial.launcher.source.newer = None;
        trial.own_calls();

        trial.launcher.update_launcher();

        assert_eq!(trial.own_calls(), ["find"]);
        let own = trial.launcher.state().own;
        assert_eq!((own.new_version, own.job, own.problem), (None, None, None));

        trial.launcher.update_launcher();
        assert_eq!(trial.own_calls(), [""; 0]);
    }

    #[test]
    fn nothing_is_restarted_when_the_replacement_fails() {
        let install =
            Trial::new(None).with_own_update(|| Err(tauri_plugin_updater::Error::ReleaseNotFound));
        let download = Trial::new(None)
            .with_own_update(|| Ok(()))
            .on_download(|_| Err(FetchProblem::BadSignature));

        for (trial, calls) in [
            (install, vec!["find", "download", "install"]),
            (download, vec!["find", "download"]),
        ] {
            let trial = trial.checked();
            trial.own_calls();

            trial.launcher.update_launcher();

            assert_eq!(trial.own_calls(), calls);
            let own = trial.launcher.state().own;
            assert_eq!(own.problem, Some(OwnProblem::UpdateFailed));
            assert_eq!(own.job, None);
            assert!(trial.launcher.may_quit());
        }
    }

    #[test]
    fn a_panic_ends_the_update_of_the_launcher() {
        let mut trial = Trial::new(None)
            .with_own_update(|| Ok(()))
            .on_download(|_| panic!("a panic for the test"))
            .checked();

        trial.launcher.update_launcher();
        let own = trial.launcher.state().own;
        assert_eq!(own.problem, Some(OwnProblem::UpdateFailed));
        assert_eq!(own.job, None);

        trial.launcher.source.download = Box::new(|_| Ok(vec![7]));
        trial.own_calls();
        trial.launcher.update_launcher();
        assert_eq!(trial.own_calls().last(), Some(&"restart"));
    }

    #[test]
    fn the_settings_are_saved_before_the_launcher_is_replaced() {
        let saved = Arc::new(Mutex::new(None));
        let trial = Trial::new(Some("0.2.0"));
        let (settings, seen) = (trial.settings.clone(), saved.clone());
        let trial = trial
            .with_own_update(move || {
                *lock(&seen) = Avoided::load(settings.clone()).get(ID).cloned();
                Ok(())
            })
            .checked();
        // The first attempt to save fails.
        fs::create_dir(&trial.settings).unwrap();
        trial.install("0.1.1");
        fs::remove_dir(&trial.settings).unwrap();
        assert_eq!(trial.saved(), None);

        trial.launcher.update_launcher();

        assert_eq!(*lock(&saved), Some(version("0.2.0")));
    }

    #[test]
    fn quitting_waits_for_the_replacement_and_does_not_restart() {
        let barrier = Arc::new(Barrier::new(2));
        let in_place = barrier.clone();
        let trial = Trial::new(None)
            .with_own_update(move || {
                in_place.wait();
                in_place.wait();
                Ok(())
            })
            .checked();
        let launcher = &trial.launcher;
        let (ended, end) = mpsc::channel();

        thread::scope(|scope| {
            scope.spawn(|| launcher.update_launcher());
            barrier.wait();
            scope.spawn(|| {
                // Shorter than `LONG`, so that a missed end fails without a long wait.
                let start = Instant::now();
                launcher.before_exit(Duration::from_secs(10));
                ended.send(start.elapsed()).unwrap();
            });
            let early = end.recv_timeout(Duration::from_millis(100));
            // Before the assertions, so that a failed one does not leave the thread waiting.
            barrier.wait();

            assert!(early.is_err(), "it did not wait");
            assert!(end.recv().unwrap() < Duration::from_secs(5));
        });
        assert!(!trial.own_calls().contains(&"restart"));
    }

    #[test]
    fn opens_in_the_foreground_and_tells_a_failure() {
        let mut trial = Trial::new(Some("0.1.1")).checked();

        trial.launcher.open(ID);
        assert_eq!(*lock(&trial.launcher.machine.opened), [false]);
        assert_eq!(trial.sent(), []);

        trial.launcher.machine.opens = false;
        trial.launcher.open(ID);
        assert_eq!(trial.app().problem, Some(Problem::OpenFailed));

        trial.launcher.machine.opens = true;
        trial.launcher.open(ID);
        assert_eq!(trial.app().problem, None);

        // It was deleted in the meantime.
        *lock(&trial.launcher.machine.installed) = None;
        trial.launcher.open(ID);
        assert_eq!(trial.app().problem, Some(Problem::OpenFailed));
        assert_eq!(trial.app().installed, None);
        assert_eq!(lock(&trial.launcher.machine.opened).len(), 3);
    }
}
