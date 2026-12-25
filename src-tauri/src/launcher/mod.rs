//! Ties the state to the network, to this computer and to the window: when it checks, how it
//! installs, and the commands of the window.
//!
//! What may take time runs in threads of its own, never in the main thread.

use std::collections::BTreeMap;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use semver::Version;
use tauri::async_runtime::block_on;
use tauri::{App, AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};

use crate::avoided::Avoided;
use crate::catalog::{CATALOG, ManagedApp};
use crate::installer::{self, Installed, Machine, Outcome};
use crate::machine::ThisMachine;
use crate::releases::{self, FetchProblem};
use crate::status::Latest;

pub mod book;

use book::{Book, LauncherState, Problem};

const STATE_CHANGED: &str = "state-changed";
/// How often it looks whether a check is due.
const WATCH_INTERVAL: Duration = Duration::from_secs(60);

/// Where the releases come from. The tests have one without a network.
pub trait Source: Send + Sync {
    fn latest(&self, app: &ManagedApp) -> Result<Latest, FetchProblem>;

    fn versions(&self, app: &ManagedApp) -> Result<Vec<Version>, FetchProblem>;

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

    fn versions(&self, app: &ManagedApp) -> Result<Vec<Version>, FetchProblem> {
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

pub struct Launcher<S, M> {
    catalog: &'static [ManagedApp],
    /// Held only for a moment, never during a request, a reading or an install, because the
    /// main thread takes it too.
    shared: Mutex<Shared>,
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

impl<S: Source, M: Machine> Launcher<S, M> {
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
        // The app may have reached the avoided version.
        self.save_avoided();
        installed
    }

    /// Without it, the avoided version counts until the launcher closes.
    fn save_avoided(&self) {
        let mut avoided = lock(&self.avoided);
        for app in self.catalog {
            let version = lock(&self.shared).book.avoided(app.id).cloned();
            if let Err(error) = avoided.set(app.id, version) {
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

    /// Returns when the install has ended, or at once when it cannot begin.
    pub fn install(&self, id: &str, version: &Version) {
        let Some(app) = self.find(id) else { return };
        let begun = self.change(|book| {
            // Read under the same lock: this is what the window showed.
            let from = book.installed(id).cloned();
            book.begin_install(id, version).then_some(from)
        });
        let Some(from) = begun else { return };

        let result = caught(|| self.download_and_place(app, from.as_ref(), version))
            .unwrap_or(Err(Problem::PlaceFailed));
        caught(|| self.read(app));
        self.change(|book| book.finish_install(result));
        self.save_avoided();
    }

    fn download_and_place(
        &self,
        app: &ManagedApp,
        from: Option<&Version>,
        version: &Version,
    ) -> Result<Outcome, Problem> {
        let package = self.source.download(app, version, &mut |bytes, total| {
            self.change(|book| book.received(bytes, total));
        })?;
        if !self.change(Book::start_placing) {
            // The launcher is quitting, so nobody sees this.
            return Err(Problem::PlaceFailed);
        }
        let outcome = installer::install(&self.machine, app, from, version, &package)?;
        Ok(outcome)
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

    #[cfg(target_os = "macos")]
    {
        let launcher = launcher.clone();
        quitting::ask_first(move || launcher.may_quit());
    }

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
        // It may be closed right after an install, before the thread has saved it.
        RunEvent::Exit => launcher.save_avoided(),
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
pub fn install_version(launcher: State<'_, Current>, id: String, version: String) {
    // Only versions that can be read are ever offered.
    if let Ok(version) = Version::parse(&version) {
        in_background(&launcher, move |launcher| launcher.install(&id, &version));
    }
}

#[tauri::command]
pub fn open_app(launcher: State<'_, Current>, id: String) {
    in_background(&launcher, move |launcher| launcher.open(&id));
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

/// ⌘Q, the Dock and a logout send `terminate:` to the application. Tauri has no event for
/// that before it is too late (`RunEvent::ExitRequested` does not come), so the delegate that
/// Tauri made gets the method with which macOS asks first.
#[cfg(target_os = "macos")]
mod quitting {
    use std::ffi::CStr;
    use std::sync::OnceLock;

    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{MainThreadMarker, sel};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};

    static MAY_QUIT: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

    /// An unsigned integer; the object, the selector and the sender.
    const TYPES: &CStr = c"Q@:@";

    /// Must run in the main thread, after Tauri has made the application.
    pub fn ask_first(may_quit: impl Fn() -> bool + Send + Sync + 'static) {
        let _ = MAY_QUIT.set(Box::new(may_quit));
        let added = MainThreadMarker::new()
            .and_then(|main_thread| NSApplication::sharedApplication(main_thread).delegate())
            .is_some_and(|delegate| {
                let delegate: &AnyObject = (*delegate).as_ref();
                add_to(delegate.class())
            });
        if !added {
            eprintln!("quitting cannot be stopped while an app is being replaced");
        }
    }

    type ShouldTerminate =
        extern "C-unwind" fn(&AnyObject, Sel, *const AnyObject) -> NSApplicationTerminateReply;

    /// `false` when the class has the method already.
    fn add_to(class: &AnyClass) -> bool {
        // SAFETY: The function has the signature that `TYPES` says, which is the one of
        // `applicationShouldTerminate:`. The runtime locks the class while it changes it.
        unsafe {
            class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                std::mem::transmute::<ShouldTerminate, Imp>(should_terminate),
                TYPES.as_ptr(),
            )
            .as_bool()
        }
    }

    extern "C-unwind" fn should_terminate(
        _: &AnyObject,
        _: Sel,
        _: *const AnyObject,
    ) -> NSApplicationTerminateReply {
        if MAY_QUIT.get().is_none_or(|may_quit| may_quit()) {
            NSApplicationTerminateReply::TerminateNow
        } else {
            NSApplicationTerminateReply::TerminateCancel
        }
    }

    #[cfg(test)]
    mod tests {
        use std::sync::atomic::{AtomicBool, Ordering};

        use objc2::runtime::{ClassBuilder, NSObject};
        use objc2::{ClassType, msg_send, rc::Retained};

        use super::*;

        #[test]
        fn macos_gets_the_answer_of_the_launcher() {
            static ALLOWED: AtomicBool = AtomicBool::new(false);
            let class = ClassBuilder::new(c"DelegateForTest", NSObject::class())
                .unwrap()
                .register();
            assert!(add_to(class));
            assert!(!add_to(class), "only once");
            let _ = MAY_QUIT.set(Box::new(|| ALLOWED.load(Ordering::SeqCst)));

            // SAFETY: The class has no state, and `new` and the method have these signatures.
            let answer = || unsafe {
                let delegate: Retained<NSObject> = msg_send![class, new];
                let sender: *const AnyObject = std::ptr::null();
                let answer: NSApplicationTerminateReply =
                    msg_send![&delegate, applicationShouldTerminate: sender];
                answer
            };
            assert_eq!(answer(), NSApplicationTerminateReply::TerminateCancel);
            ALLOWED.store(true, Ordering::SeqCst);
            assert_eq!(answer(), NSApplicationTerminateReply::TerminateNow);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Barrier;
    use std::sync::mpsc::Receiver;

    use tempfile::{TempDir, tempdir};

    use super::book::Job;
    use super::*;
    use crate::installer::{Closing, InstallProblem};
    use crate::status::Situation;

    const ID: &str = "display-control";

    type Progress<'a> = &'a mut dyn FnMut(u64, Option<u64>);
    type Download = Box<dyn Fn(Progress) -> Result<Vec<u8>, FetchProblem> + Send + Sync>;
    type Place = Box<dyn Fn() -> Result<(), InstallProblem> + Send + Sync>;

    /// 0.2.0 is the latest version, and 0.1.1 and 0.1.0 can be picked too.
    struct FakeSource {
        check_panics: bool,
        download: Download,
    }

    impl Source for FakeSource {
        fn latest(&self, _: &ManagedApp) -> Result<Latest, FetchProblem> {
            assert!(!self.check_panics, "a panic for the test");
            Ok(Latest::Known(version("0.2.0")))
        }

        fn versions(&self, _: &ManagedApp) -> Result<Vec<Version>, FetchProblem> {
            Ok(["0.2.0", "0.1.1", "0.1.0"].map(version).into())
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

    /// An app that is never running.
    struct FakeMachine {
        installed: Mutex<Option<Version>>,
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
            false
        }

        fn close(&self, _: &Installed) -> Closing {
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
        _folder: TempDir,
    }

    impl Trial {
        fn new(installed: Option<&str>) -> Self {
            let folder = tempdir().unwrap();
            let settings = folder.path().join("settings.json");
            let (sender, window) = mpsc::channel();
            let source = FakeSource {
                check_panics: false,
                download: Box::new(|_| Ok(Vec::new())),
            };
            let machine = FakeMachine {
                installed: Mutex::new(installed.map(version)),
                place: Box::new(|| Ok(())),
                opens: true,
                opened: Mutex::default(),
            };
            let avoided = Avoided::load(settings.clone());
            Self {
                launcher: Launcher::new(CATALOG, "0.1.0".into(), avoided, source, machine, sender),
                window,
                settings,
                _folder: folder,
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

        /// Checks first, because only a version that is known can be installed.
        fn checked(self) -> Self {
            self.launcher.check(false);
            self.sent();
            self
        }

        fn install(&self, number: &str) {
            self.launcher.install(ID, &version(number));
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
            scope.spawn(|| launcher.install(ID, &version("0.2.0")));
            barrier.wait();
            let job = launcher.state().apps[0].job;
            let may_quit = launcher.may_quit();
            // Both return at once and change nothing.
            launcher.install(ID, &version("0.1.0"));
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
            scope.spawn(|| launcher.install(ID, &version("0.2.0")));
            barrier.wait();
            let may_quit = launcher.may_quit();
            barrier.wait();

            assert!(may_quit);
        });

        assert_eq!(*lock(&launcher.machine.installed), Some(version("0.1.1")));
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
