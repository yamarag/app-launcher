//! The steps of an install. What touches the operating system is behind `Machine`.

use std::io;
use std::path::PathBuf;

use semver::Version;

use crate::catalog::ManagedApp;

/// The app as it is on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub version: Version,
    /// The `.app` on macOS, the executable on Windows.
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallProblem {
    CloseFailed,
    /// macOS did not let the launcher change the app.
    NotAllowed,
    PlaceFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Placed,
    /// What is installed is no longer what it was when the button was pressed.
    ChangedMeanwhile,
}

/// How an install ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub result: Result<Outcome, InstallProblem>,
    /// The app was running and is not any more, because it could not be opened again.
    pub left_closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    Closed,
    /// The installer closes the app when it replaces it.
    ByInstaller,
    Refused,
}

pub trait Machine: Send + Sync {
    /// A package that is ready to be placed.
    type Prepared: Send;

    fn installed(&self, app: &ManagedApp) -> Option<Installed>;

    fn prepare(
        &self,
        app: &ManagedApp,
        version: &Version,
        package: &[u8],
    ) -> Result<Self::Prepared, InstallProblem>;

    /// Waits while the app's own installer runs; `false` when it does not end in time.
    /// Always `true` on macOS.
    fn wait_for_other_installer(&self, app: &ManagedApp) -> bool;

    fn is_running(&self, installed: &Installed) -> bool;

    /// macOS asks the app to quit and waits. Windows does nothing and says `ByInstaller`.
    fn close(&self, installed: &Installed) -> Closing;

    fn place(
        &self,
        app: &ManagedApp,
        installed: Option<&Installed>,
        prepared: Self::Prepared,
    ) -> Result<(), InstallProblem>;

    fn open(&self, installed: &Installed, in_background: bool) -> io::Result<()>;
}

/// Installs `version` of the app from a package whose signature has been verified.
/// `from` is the version that was installed when the button was pressed.
///
/// The app may be running, and may update itself at any moment.
pub fn install<M: Machine>(
    machine: &M,
    app: &ManagedApp,
    from: Option<&Version>,
    version: &Version,
    package: &[u8],
) -> Report {
    let mut left_closed = false;
    let result = replace(machine, app, from, version, package, &mut left_closed);
    Report {
        result,
        left_closed,
    }
}

fn replace<M: Machine>(
    machine: &M,
    app: &ManagedApp,
    from: Option<&Version>,
    version: &Version,
    package: &[u8],
    left_closed: &mut bool,
) -> Result<Outcome, InstallProblem> {
    // While the app is still running, so that a bad package interrupts nothing.
    let prepared = machine.prepare(app, version, package)?;

    if !machine.wait_for_other_installer(app) {
        return Err(InstallProblem::PlaceFailed);
    }

    let mut current = machine.installed(app);
    if version_of(&current) != from {
        return Ok(Outcome::ChangedMeanwhile);
    }

    // Read once: only an app that was running is ever opened.
    let running = current
        .clone()
        .filter(|installed| machine.is_running(installed));
    if let Some(running) = &running {
        let closing = machine.close(running);
        if closing == Closing::Refused {
            // It may have quit after the wait ended.
            *left_closed = !open_if_closed(machine, running);
            return Err(InstallProblem::CloseFailed);
        }

        // Closing takes time, and the app may have finished an update of its own.
        current = machine.installed(app);
        if version_of(&current) != from {
            if let Some(changed) = &current {
                *left_closed = !open_if_closed(machine, changed);
            }
            return Ok(Outcome::ChangedMeanwhile);
        }

        // The same version is running again, so it was not really closed. When the installer
        // is the one to close it, it is expected to be running still.
        if closing == Closing::Closed
            && current
                .as_ref()
                .is_some_and(|installed| machine.is_running(installed))
        {
            return Err(InstallProblem::CloseFailed);
        }
    }

    let placed = machine.place(app, current.as_ref(), prepared);
    // A Windows installer can report success without having replaced anything.
    let after = machine.installed(app);
    let result = placed.and_then(|()| {
        if version_of(&after) == Some(version) {
            Ok(Outcome::Placed)
        } else {
            Err(InstallProblem::PlaceFailed)
        }
    });

    if running.is_some()
        && let Some(installed) = after.or(current)
    {
        *left_closed = !if result.is_ok() {
            open(machine, &installed)
        } else {
            open_if_closed(machine, &installed)
        };
    }
    result
}

fn version_of(installed: &Option<Installed>) -> Option<&Version> {
    installed.as_ref().map(|installed| &installed.version)
}

/// `false` when it is closed and cannot be opened.
fn open_if_closed<M: Machine>(machine: &M, installed: &Installed) -> bool {
    machine.is_running(installed) || open(machine, installed)
}

/// In the background. `false` is a failure, which does not change what was installed.
fn open<M: Machine>(machine: &M, installed: &Installed) -> bool {
    let opened = machine.open(installed, true);
    if let Err(error) = &opened {
        eprintln!("cannot open {}: {error}", installed.path.display());
    }
    opened.is_ok()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;
    use crate::catalog::CATALOG;

    const PACKAGE: &[u8] = b"package";
    const PATH: &str = "/Applications/App.app";

    #[derive(Debug, PartialEq)]
    enum Call {
        Prepare(Version, Vec<u8>),
        Wait,
        Installed,
        IsRunning(Installed),
        Close(Installed),
        /// What was installed, and the version of the prepared package.
        Place(Option<Installed>, Version),
        Open {
            app: Installed,
            in_background: bool,
        },
    }

    /// Answers from a script and records every call. A question the script has no
    /// answer for panics, so an extra call cannot pass unnoticed.
    struct Script {
        installed: VecDeque<Option<Installed>>,
        running: VecDeque<bool>,
        calls: Vec<Call>,
    }

    struct Fake {
        script: Mutex<Script>,
        prepare: Result<(), InstallProblem>,
        other_installer_ends: bool,
        closing: Closing,
        place: Result<(), InstallProblem>,
        opens: bool,
    }

    impl Fake {
        fn new<const I: usize, const R: usize>(
            installed: [Option<Installed>; I],
            running: [bool; R],
        ) -> Self {
            Fake {
                script: Mutex::new(Script {
                    installed: installed.into(),
                    running: running.into(),
                    calls: Vec::new(),
                }),
                prepare: Ok(()),
                other_installer_ends: true,
                closing: Closing::Closed,
                place: Ok(()),
                opens: true,
            }
        }

        fn record(&self, call: Call) {
            self.script.lock().unwrap().calls.push(call);
        }

        fn calls(&self) -> Vec<Call> {
            std::mem::take(&mut self.script.lock().unwrap().calls)
        }

        /// From 0.1.0, or from nothing, to 0.2.0.
        fn report(&self, from: Option<&str>) -> Report {
            let from = from.map(version);
            install(self, &CATALOG[0], from.as_ref(), &version("0.2.0"), PACKAGE)
        }

        /// When no app is left closed.
        fn update(&self, from: Option<&str>) -> Result<Outcome, InstallProblem> {
            let report = self.report(from);
            assert!(!report.left_closed);
            report.result
        }
    }

    impl Machine for Fake {
        type Prepared = Version;

        fn installed(&self, _: &ManagedApp) -> Option<Installed> {
            self.record(Call::Installed);
            let answer = self.script.lock().unwrap().installed.pop_front();
            answer.expect("an unexpected call of `installed`")
        }

        fn prepare(
            &self,
            _: &ManagedApp,
            version: &Version,
            package: &[u8],
        ) -> Result<Version, InstallProblem> {
            self.record(Call::Prepare(version.clone(), package.to_vec()));
            self.prepare.map(|()| version.clone())
        }

        fn wait_for_other_installer(&self, _: &ManagedApp) -> bool {
            self.record(Call::Wait);
            self.other_installer_ends
        }

        fn is_running(&self, installed: &Installed) -> bool {
            self.record(Call::IsRunning(installed.clone()));
            let answer = self.script.lock().unwrap().running.pop_front();
            answer.expect("an unexpected call of `is_running`")
        }

        fn close(&self, installed: &Installed) -> Closing {
            self.record(Call::Close(installed.clone()));
            self.closing
        }

        fn place(
            &self,
            _: &ManagedApp,
            installed: Option<&Installed>,
            prepared: Version,
        ) -> Result<(), InstallProblem> {
            self.record(Call::Place(installed.cloned(), prepared));
            self.place
        }

        fn open(&self, installed: &Installed, in_background: bool) -> io::Result<()> {
            self.record(Call::Open {
                app: installed.clone(),
                in_background,
            });
            if self.opens {
                Ok(())
            } else {
                Err(io::Error::other("cannot open"))
            }
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    fn at(number: &str) -> Installed {
        moved(number, PATH)
    }

    fn moved(number: &str, path: &str) -> Installed {
        Installed {
            version: version(number),
            path: path.into(),
        }
    }

    fn prepare() -> Call {
        Call::Prepare(version("0.2.0"), PACKAGE.to_vec())
    }

    fn place(installed: Option<Installed>) -> Call {
        Call::Place(installed, version("0.2.0"))
    }

    fn open(app: Installed) -> Call {
        Call::Open {
            app,
            in_background: true,
        }
    }

    /// The calls up to closing a running 0.1.0.
    fn until_close() -> Vec<Call> {
        vec![
            prepare(),
            Call::Wait,
            Call::Installed,
            Call::IsRunning(at("0.1.0")),
            Call::Close(at("0.1.0")),
        ]
    }

    fn then(mut calls: Vec<Call>, rest: impl IntoIterator<Item = Call>) -> Vec<Call> {
        calls.extend(rest);
        calls
    }

    #[test]
    fn a_running_app_is_closed_replaced_and_opened_again() {
        let machine = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.2.0"))],
            [true, false],
        );

        assert_eq!(machine.update(Some("0.1.0")), Ok(Outcome::Placed));
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    Call::IsRunning(at("0.1.0")),
                    place(Some(at("0.1.0"))),
                    Call::Installed,
                    open(at("0.2.0")),
                ]
            )
        );
    }

    #[test]
    fn an_app_that_was_not_running_stays_closed() {
        let machine = Fake::new([Some(at("0.1.0")), Some(at("0.2.0"))], [false]);

        assert_eq!(machine.update(Some("0.1.0")), Ok(Outcome::Placed));
        assert_eq!(
            machine.calls(),
            [
                prepare(),
                Call::Wait,
                Call::Installed,
                Call::IsRunning(at("0.1.0")),
                place(Some(at("0.1.0"))),
                Call::Installed,
            ]
        );
    }

    #[test]
    fn a_new_app_is_placed_without_closing_anything() {
        let machine = Fake::new([None, Some(at("0.2.0"))], []);

        assert_eq!(machine.update(None), Ok(Outcome::Placed));
        assert_eq!(
            machine.calls(),
            [
                prepare(),
                Call::Wait,
                Call::Installed,
                place(None),
                Call::Installed,
            ]
        );
    }

    #[test]
    fn nothing_is_closed_when_the_file_is_not_usable() {
        let mut machine = Fake::new([], []);
        machine.prepare = Err(InstallProblem::PlaceFailed);

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(machine.calls(), [prepare()]);
    }

    #[test]
    fn an_app_that_updated_itself_is_left_alone() {
        let machine = Fake::new([Some(at("0.2.0"))], []);

        assert_eq!(machine.update(Some("0.1.1")), Ok(Outcome::ChangedMeanwhile));
        assert_eq!(machine.calls(), [prepare(), Call::Wait, Call::Installed]);
    }

    #[test]
    fn an_app_older_than_expected_is_left_alone() {
        let machine = Fake::new([Some(at("0.1.0"))], []);

        assert_eq!(machine.update(Some("0.1.1")), Ok(Outcome::ChangedMeanwhile));
        assert_eq!(machine.calls(), [prepare(), Call::Wait, Call::Installed]);
    }

    #[test]
    fn an_app_that_appeared_or_disappeared_is_left_alone() {
        for (from, now) in [(None, Some(at("0.1.0"))), (Some("0.1.0"), None)] {
            let machine = Fake::new([now], []);

            assert_eq!(machine.update(from), Ok(Outcome::ChangedMeanwhile));
            assert_eq!(machine.calls(), [prepare(), Call::Wait, Call::Installed]);
        }
    }

    #[test]
    fn an_update_that_finished_while_closing_is_kept() {
        let machine = Fake::new([Some(at("0.1.0")), Some(at("0.2.0"))], [true, false]);

        assert_eq!(machine.update(Some("0.1.0")), Ok(Outcome::ChangedMeanwhile));
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    Call::IsRunning(at("0.2.0")),
                    open(at("0.2.0")),
                ]
            )
        );
    }

    #[test]
    fn an_app_that_disappeared_while_closing_is_not_opened() {
        let machine = Fake::new([Some(at("0.1.0")), None], [true]);

        assert_eq!(machine.update(Some("0.1.0")), Ok(Outcome::ChangedMeanwhile));
        assert_eq!(machine.calls(), then(until_close(), [Call::Installed]));
    }

    #[test]
    fn an_app_that_comes_back_is_not_replaced() {
        let machine = Fake::new([Some(at("0.1.0")), Some(at("0.1.0"))], [true, true]);

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::CloseFailed)
        );
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [Call::Installed, Call::IsRunning(at("0.1.0"))]
            )
        );
    }

    #[test]
    fn an_app_that_does_not_close_is_left_alone() {
        let mut machine = Fake::new([Some(at("0.1.0"))], [true, true]);
        machine.closing = Closing::Refused;

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::CloseFailed)
        );
        assert_eq!(
            machine.calls(),
            then(until_close(), [Call::IsRunning(at("0.1.0"))])
        );
    }

    #[test]
    fn an_app_that_quits_too_late_is_opened_again() {
        let mut machine = Fake::new([Some(at("0.1.0"))], [true, false]);
        machine.closing = Closing::Refused;

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::CloseFailed)
        );
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [Call::IsRunning(at("0.1.0")), open(at("0.1.0"))]
            )
        );
    }

    #[test]
    fn an_app_its_installer_closes_is_replaced_while_running() {
        let mut machine = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.2.0"))],
            [true],
        );
        machine.closing = Closing::ByInstaller;

        assert_eq!(machine.update(Some("0.1.0")), Ok(Outcome::Placed));
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    place(Some(at("0.1.0"))),
                    Call::Installed,
                    open(at("0.2.0")),
                ]
            )
        );
    }

    #[test]
    fn an_app_that_is_still_running_is_not_opened_twice() {
        let mut machine = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.1.0"))],
            [true, true],
        );
        machine.closing = Closing::ByInstaller;
        machine.place = Err(InstallProblem::PlaceFailed);

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    place(Some(at("0.1.0"))),
                    Call::Installed,
                    Call::IsRunning(at("0.1.0")),
                ]
            )
        );
    }

    #[test]
    fn an_installer_that_changes_nothing_is_a_failure() {
        let machine = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.1.0"))],
            [true, false, false],
        );

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    Call::IsRunning(at("0.1.0")),
                    place(Some(at("0.1.0"))),
                    Call::Installed,
                    Call::IsRunning(at("0.1.0")),
                    open(at("0.1.0")),
                ]
            )
        );
    }

    #[test]
    fn a_windows_installer_that_changes_nothing_is_a_failure() {
        let mut machine = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.1.0"))],
            [true, false],
        );
        machine.closing = Closing::ByInstaller;

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    place(Some(at("0.1.0"))),
                    Call::Installed,
                    Call::IsRunning(at("0.1.0")),
                    open(at("0.1.0")),
                ]
            )
        );
    }

    #[test]
    fn a_version_that_changed_before_the_windows_installer_runs_is_kept() {
        let mut machine = Fake::new([Some(at("0.1.0")), Some(at("0.2.0"))], [true, true]);
        machine.closing = Closing::ByInstaller;

        assert_eq!(machine.update(Some("0.1.0")), Ok(Outcome::ChangedMeanwhile));
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [Call::Installed, Call::IsRunning(at("0.2.0"))]
            )
        );
    }

    #[test]
    fn a_third_version_found_afterwards_is_a_failure() {
        let machine = Fake::new([Some(at("0.1.0")), Some(at("0.3.0"))], [false]);

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(
            machine.calls(),
            [
                prepare(),
                Call::Wait,
                Call::Installed,
                Call::IsRunning(at("0.1.0")),
                place(Some(at("0.1.0"))),
                Call::Installed,
            ]
        );
    }

    #[test]
    fn a_failed_replacement_opens_the_app_again() {
        for problem in [InstallProblem::PlaceFailed, InstallProblem::NotAllowed] {
            let mut machine = Fake::new(
                [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.1.0"))],
                [true, false, false],
            );
            machine.place = Err(problem);

            assert_eq!(machine.update(Some("0.1.0")), Err(problem));
            assert_eq!(
                machine.calls(),
                then(
                    until_close(),
                    [
                        Call::Installed,
                        Call::IsRunning(at("0.1.0")),
                        place(Some(at("0.1.0"))),
                        Call::Installed,
                        Call::IsRunning(at("0.1.0")),
                        open(at("0.1.0")),
                    ]
                )
            );
        }
    }

    #[test]
    fn what_was_there_before_is_opened_when_nothing_is_found_afterwards() {
        // The last read before replacing is the one that counts.
        let renamed = moved("0.1.0", "/Applications/Renamed.app");
        let machine = Fake::new(
            [Some(at("0.1.0")), Some(renamed.clone()), None],
            [true, false, false],
        );

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(
            machine.calls(),
            then(
                until_close(),
                [
                    Call::Installed,
                    Call::IsRunning(renamed.clone()),
                    place(Some(renamed.clone())),
                    Call::Installed,
                    Call::IsRunning(renamed.clone()),
                    open(renamed),
                ]
            )
        );
    }

    #[test]
    fn another_installer_that_never_ends_stops_here() {
        let mut machine = Fake::new([], []);
        machine.other_installer_ends = false;

        assert_eq!(
            machine.update(Some("0.1.0")),
            Err(InstallProblem::PlaceFailed)
        );
        assert_eq!(machine.calls(), [prepare(), Call::Wait]);
    }

    #[test]
    fn an_app_that_cannot_be_opened_is_still_placed() {
        let mut machine = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.2.0"))],
            [true, false],
        );
        machine.opens = false;

        let report = machine.report(Some("0.1.0"));

        assert_eq!(report.result, Ok(Outcome::Placed));
        assert!(report.left_closed);
        assert_eq!(machine.calls().last(), Some(&open(at("0.2.0"))));
    }

    #[test]
    fn an_app_that_cannot_be_opened_is_left_closed_whatever_happened() {
        // It updated itself while closing.
        let changed = Fake::new([Some(at("0.1.0")), Some(at("0.2.0"))], [true, false]);
        // It quit after the wait had ended.
        let mut refused = Fake::new([Some(at("0.1.0"))], [true, false]);
        refused.closing = Closing::Refused;
        let mut failed = Fake::new(
            [Some(at("0.1.0")), Some(at("0.1.0")), Some(at("0.1.0"))],
            [true, false, false],
        );
        failed.place = Err(InstallProblem::PlaceFailed);

        for (mut machine, result) in [
            (changed, Ok(Outcome::ChangedMeanwhile)),
            (refused, Err(InstallProblem::CloseFailed)),
            (failed, Err(InstallProblem::PlaceFailed)),
        ] {
            machine.opens = false;
            let report = machine.report(Some("0.1.0"));

            assert_eq!(report.result, result);
            assert!(report.left_closed, "{result:?}");
        }
    }
}
