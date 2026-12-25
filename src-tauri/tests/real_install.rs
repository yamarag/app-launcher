//! Installs, closes and opens real apps. That happens only on the computers that GitHub itself
//! runs for GitHub Actions, because they are thrown away afterwards: anywhere else, also on a
//! self-hosted runner, the test says so and ends before it touches anything.
//!
//! Only one test for each system touches apps, so that nothing happens at the same time.

#![cfg(any(target_os = "macos", target_os = "windows"))]

use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

use app_launcher_lib::catalog::{self, ManagedApp};
use app_launcher_lib::installer::{self, Installed, Machine, Outcome};
use app_launcher_lib::machine::ThisMachine;
use app_launcher_lib::releases;
use semver::Version;
use tauri::test::mock_builder;

const APPEAR_LIMIT: Duration = Duration::from_secs(60);
/// Long enough to finish starting, or to crash while doing so.
const START_TIME: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_millis(100);

/// `variable` reads an environment variable. `GITHUB_ACTIONS` is also set on self-hosted
/// runners, which stay.
fn is_thrown_away(variable: impl Fn(&str) -> Option<String>) -> bool {
    variable("GITHUB_ACTIONS").as_deref() == Some("true")
        && variable("RUNNER_ENVIRONMENT").as_deref() == Some("github-hosted")
}

/// Whether the real apps may be touched here. Says so when not.
fn may_run() -> bool {
    let may_run = is_thrown_away(|name| std::env::var(name).ok());
    if !may_run {
        say("skipped, nothing is touched: not a computer that GitHub throws away");
    }
    may_run
}

/// Written to the stream itself: the test runner hides what `println!` prints when a test
/// passes, and the log has to show that it ran.
fn say(text: &str) {
    writeln!(std::io::stderr(), "real install: {text}").unwrap();
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// The published file, which is returned only when its signature and version are right.
fn download(app: &ManagedApp, number: &str) -> Vec<u8> {
    let tauri_app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        // `test`: without the `Info.plist` that the library already embeds.
        .build(tauri::generate_context!(test = true))
        .unwrap();
    let wanted = version(number);
    let file = releases::download(tauri_app.handle(), app, &wanted, |_, _| {});
    let file = tauri::async_runtime::block_on(file).unwrap();
    say(&format!("downloaded {number}, {} bytes", file.len()));
    file
}

struct Trial<'a> {
    machine: ThisMachine,
    app: &'a ManagedApp,
}

impl<'a> Trial<'a> {
    /// On a computer that does not have the app yet.
    fn new(app: &'a ManagedApp) -> Self {
        let machine = ThisMachine::new();
        assert_eq!(machine.installed(app), None);
        say(&format!("{} is not installed", app.name));
        Self { machine, app }
    }

    /// Reads what is installed now, whatever the step before said.
    fn check(&self, step: &str, number: &str, running: bool) -> Installed {
        let installed = self.machine.installed(self.app).unwrap();
        let is_running = self.machine.is_running(&installed);
        say(&format!(
            "{step}: found {} at {}, {}",
            installed.version,
            installed.path.display(),
            if is_running { "running" } else { "not running" }
        ));
        assert_eq!(installed.version, version(number), "{step}");
        assert_eq!(is_running, running, "{step}");
        installed
    }

    /// Goes through all the steps of the launcher.
    fn install(&self, from: Option<&str>, to: &str, package: &[u8]) {
        let from = from.map(version);
        let start = Instant::now();
        let report = installer::install(
            &self.machine,
            self.app,
            from.as_ref(),
            &version(to),
            package,
        );
        say(&format!(
            "asked for {to}: {report:?} after {:.1?}",
            start.elapsed()
        ));
        assert_eq!(report.result, Ok(Outcome::Placed));
        assert!(!report.left_closed);
    }

    /// Waits for the app to appear and sees that it stays, so that the next step meets an
    /// app that has started and not one that is still starting.
    fn wait_until_started(&self) {
        let installed = self.machine.installed(self.app).unwrap();
        let start = Instant::now();
        while !self.machine.is_running(&installed) {
            assert!(start.elapsed() < APPEAR_LIMIT, "it does not appear");
            thread::sleep(INTERVAL);
        }
        say(&format!("it appeared after {:.1?}", start.elapsed()));
        let appeared = Instant::now();
        while appeared.elapsed() < START_TIME {
            assert!(self.machine.is_running(&installed), "it does not stay");
            thread::sleep(INTERVAL);
        }
    }

    fn open(&self, installed: &Installed) {
        self.machine.open(installed, true).unwrap();
        self.wait_until_started();
    }

    /// Installs the old version, updates it while it runs, and goes back.
    fn update_and_roll_back(&self, old: (&str, &[u8]), new: (&str, &[u8])) {
        self.install(None, old.0, old.1);
        let installed = self.check("installed", old.0, false);
        self.open(&installed);
        self.check("opened", old.0, true);

        self.install(Some(old.0), new.0, new.1);
        self.wait_until_started();
        self.check("updated and opened again", new.0, true);

        self.install(Some(new.0), old.0, old.1);
        self.wait_until_started();
        self.check("rolled back and opened again", old.0, true);
    }
}

/// Touches nothing.
#[test]
fn only_a_computer_of_github_is_thrown_away() {
    for (actions, runner, thrown_away) in [
        (Some("true"), Some("github-hosted"), true),
        (Some("true"), Some("self-hosted"), false),
        (Some("true"), Some("GitHub-hosted"), false),
        (Some("true"), None, false),
        (Some("1"), Some("github-hosted"), false),
        (None, Some("github-hosted"), false),
        (None, None, false),
    ] {
        let variable = |name: &str| {
            let value = match name {
                "GITHUB_ACTIONS" => actions,
                "RUNNER_ENVIRONMENT" => runner,
                _ => None,
            };
            value.map(str::to_string)
        };
        assert_eq!(
            is_thrown_away(variable),
            thrown_away,
            "{actions:?} {runner:?}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_published_app_is_installed_updated_and_rolled_back() {
    if !may_run() {
        return;
    }
    let app = catalog::find("display-control").unwrap();
    let old = download(app, "0.1.1");
    let new = download(app, "0.2.0");

    Trial::new(app).update_and_roll_back(("0.1.1", &old), ("0.2.0", &new));
}

#[cfg(target_os = "windows")]
#[test]
fn real_apps_are_installed_and_replaced() {
    if !may_run() {
        return;
    }
    a_published_app_is_installed_twice();
    // Only the job that is started by hand builds them.
    match std::env::var_os("TEST_INSTALLERS") {
        Some(folder) => a_test_app_is_updated_and_rolled_back(folder.as_ref()),
        None => say("no installers of the test app"),
    }
}

/// display-control has only one version for Windows so far.
#[cfg(target_os = "windows")]
fn a_published_app_is_installed_twice() {
    let app = catalog::find("display-control").unwrap();
    let package = download(app, "0.2.0");
    let trial = Trial::new(app);

    trial.install(None, "0.2.0", &package);
    let installed = trial.check("installed", "0.2.0", false);
    trial.open(&installed);
    let installed = trial.check("opened", "0.2.0", true);

    // Without the step that opens it again, to see that the installer closes it.
    let machine = &trial.machine;
    let prepared = machine.prepare(app, &version("0.2.0"), &package).unwrap();
    let placed = machine.place(app, Some(&installed), prepared);
    say(&format!("placed 0.2.0 over a running 0.2.0: {placed:?}"));
    assert_eq!(placed, Ok(()));
    trial.check("placed again", "0.2.0", false);
}

/// The launcher itself, built under another name with two versions. The installers are not
/// signed, so they do not go through `releases`.
#[cfg(target_os = "windows")]
fn a_test_app_is_updated_and_rolled_back(installers: &std::path::Path) {
    const APP: ManagedApp = ManagedApp {
        id: "test",
        name: "AppLauncherTest",
        repo: "",
        pubkey: "",
        mac: catalog::MacApp {
            bundle_id: "",
            bundle_name: "",
        },
        windows: catalog::WindowsApp {
            uninstall_key: "AppLauncherTest",
            exe_name: "app-launcher.exe",
        },
    };
    let read = |number: &str| {
        let name = format!("AppLauncherTest_{number}_x64-setup.exe");
        std::fs::read(installers.join(name)).unwrap()
    };
    let (old, new) = (read("0.0.1"), read("0.0.2"));

    Trial::new(&APP).update_and_roll_back(("0.0.1", &old), ("0.0.2", &new));
}
