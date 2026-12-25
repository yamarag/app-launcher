//! Finds, replaces and opens apps on Windows, with the installers that Tauri makes.
//!
//! The product name of an app is the name of its uninstall entry, of its installer, and of
//! the installer it runs itself to update.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use semver::Version;
use tempfile::TempDir;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows_sys::w;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use super::place_failed;
use super::processes::{Unknown, is_any_running, may_be_running, without_case};
use crate::catalog::ManagedApp;
use crate::installer::{Closing, InstallProblem, Installed, Machine};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const OTHER_INSTALLER_LIMIT: Duration = Duration::from_secs(60);
const INSTALLER_LIMIT: Duration = Duration::from_secs(5 * 60);
const INTERVAL: Duration = Duration::from_millis(200);
/// `CREATE_NO_WINDOW`: no console window appears, whatever is started.
const NO_CONSOLE: u32 = 0x0800_0000;

#[derive(Default)]
pub struct WindowsMachine;

/// An installer that was written to a temporary folder.
pub struct Prepared {
    installer: PathBuf,
    /// Deleted when dropped.
    folder: TempDir,
}

impl WindowsMachine {
    pub fn new() -> Self {
        Self
    }
}

impl Machine for WindowsMachine {
    type Prepared = Prepared;

    fn installed(&self, app: &ManagedApp) -> Option<Installed> {
        let folder = install_folder(app.windows.uninstall_key)?;
        let path = folder.join(app.windows.exe_name);
        let version = program_version(&path)?;
        Some(Installed { version, path })
    }

    fn prepare(
        &self,
        app: &ManagedApp,
        version: &Version,
        package: &[u8],
    ) -> Result<Prepared, InstallProblem> {
        let write = || {
            let folder = tempfile::Builder::new().prefix("app-launcher-").tempdir()?;
            let name = installer_name(app.windows.uninstall_key, version);
            let installer = folder.path().join(name);
            fs::write(&installer, package)?;
            Ok(Prepared { installer, folder })
        };
        write().map_err(place_failed)
    }

    fn wait_for_other_installer(&self, app: &ManagedApp) -> bool {
        wait_for_installer(app.windows.uninstall_key, OTHER_INSTALLER_LIMIT)
    }

    fn is_running(&self, installed: &Installed) -> bool {
        may_be_running(&installed.path)
    }

    fn close(&self, _: &Installed) -> Closing {
        Closing::ByInstaller
    }

    fn place(
        &self,
        _: &ManagedApp,
        installed: Option<&Installed>,
        prepared: Prepared,
    ) -> Result<(), InstallProblem> {
        let mut installer = command(&prepared.installer);
        installer.args(arguments(installed.is_some()));
        match run(installer, INSTALLER_LIMIT).map_err(place_failed)? {
            Ended::Well => Ok(()),
            Ended::Badly => Err(InstallProblem::PlaceFailed),
            Ended::NotYet => {
                // It still runs from there.
                let _ = prepared.folder.keep();
                Err(InstallProblem::PlaceFailed)
            }
        }
    }

    /// An app on Windows decides itself whether its window comes to the front.
    fn open(&self, installed: &Installed, _: bool) -> io::Result<()> {
        let products = products_at(&installed.path, uninstall_entries());
        if products.is_empty() {
            let path = installed.path.display();
            eprintln!("no uninstall entry for {path}, so its installer may be running unseen");
        }
        open_unless_installing(&installed.path, &products)
    }
}

/// Refuses while an installer of one of the products runs, or when that is unknown: the files
/// of the program may be half replaced.
fn open_unless_installing(program: &Path, products: &[String]) -> io::Result<()> {
    for product in products {
        match installer_runs(product) {
            Ok(false) => {}
            Ok(true) => return Err(io::Error::other(format!("{product} is being installed"))),
            Err(Unknown) => return Err(io::Error::other("its installer may be running")),
        }
    }
    let mut app = command(program);
    if let Some(folder) = program.parent() {
        app.current_dir(folder);
    }
    app.spawn().map(drop)
}

/// A program that shares neither a console nor the input and output with the launcher.
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .creation_flags(NO_CONSOLE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn arguments(is_installed: bool) -> &'static [&'static str] {
    if is_installed {
        // Keeps the shortcuts as they are.
        &["/S", "/UPDATE"]
    } else {
        &["/S"]
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Ended {
    Well,
    Badly,
    NotYet,
}

/// Waits for a program, but does not stop it when it takes too long.
fn run(mut command: Command, limit: Duration) -> io::Result<Ended> {
    let start = Instant::now();
    let mut program = command.spawn()?;
    loop {
        if let Some(status) = program.try_wait()? {
            if status.success() {
                return Ok(Ended::Well);
            }
            eprintln!("the installer ended with {status}");
            return Ok(Ended::Badly);
        }
        if start.elapsed() >= limit {
            eprintln!("the installer did not end in time");
            return Ok(Ended::NotYet);
        }
        thread::sleep(INTERVAL);
    }
}

/// The name that the app's own update gives to its installer, so that one that still runs is
/// found, whoever started it.
fn installer_name(product: &str, version: &Version) -> String {
    format!("{product}-{version}-installer.exe")
}

fn is_installer_of(product: &str, process: &str) -> bool {
    let process = process.to_lowercase();
    process
        .strip_prefix(&product.to_lowercase())
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix("-installer.exe"))
        // Otherwise the installer of `App-Tool` would count as one of `App`.
        .is_some_and(|version| Version::parse(version).is_ok())
}

fn installer_runs(product: &str) -> Result<bool, Unknown> {
    is_any_running(|process| is_installer_of(product, process))
}

/// Whether no installer of the product runs any more, as far as that is known.
fn wait_for_installer(product: &str, limit: Duration) -> bool {
    let start = Instant::now();
    loop {
        match installer_runs(product) {
            Ok(false) => return true,
            Ok(true) if start.elapsed() < limit => thread::sleep(INTERVAL),
            Ok(true) | Err(Unknown) => return false,
        }
    }
}

/// Where the uninstall entry says that the app is.
fn install_folder(uninstall_key: &str) -> Option<PathBuf> {
    let entry = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(format!(r"{UNINSTALL}\{uninstall_key}"))
        .ok()?;
    let folder: String = entry.get_value("InstallLocation").ok()?;
    Some(without_quotes(&folder).into())
}

/// Every uninstall entry that names a folder: the product and the folder.
fn uninstall_entries() -> Vec<(String, PathBuf)> {
    let Ok(entries) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL) else {
        return Vec::new();
    };
    let products = entries.enum_keys().filter_map(Result::ok);
    products
        .filter_map(|product| {
            let folder = install_folder(&product)?;
            Some((product, folder))
        })
        .collect()
}

/// The products that were installed into the folder of the program. More than one when an
/// entry was left behind, and then any of them may be the right one.
fn products_at(program: &Path, entries: Vec<(String, PathBuf)>) -> Vec<String> {
    let Some(wanted) = program.parent().map(without_case) else {
        return Vec::new();
    };
    let here = entries
        .into_iter()
        .filter(|(_, folder)| without_case(folder) == wanted);
    here.map(|(product, _)| product).collect()
}

fn without_quotes(text: &str) -> &str {
    text.strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text)
}

/// The version in the file of a program, which is there only if the file is.
fn program_version(program: &Path) -> Option<Version> {
    let path: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `path` ends with NUL and lives until the call returns. The second pointer may
    // be null.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut()) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `path` is as above, and `data` has room for the `size` bytes that are written.
    let read = unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) };
    if read == 0 {
        return None;
    }
    let mut found: *mut c_void = ptr::null_mut();
    let mut length = 0;
    // SAFETY: `data` was filled by `GetFileVersionInfoW`, and the other pointers are to
    // variables that live until the call returns.
    let has_info =
        unsafe { VerQueryValueW(data.as_ptr().cast(), w!(r"\"), &mut found, &mut length) };
    if has_info == 0 || found.is_null() || (length as usize) < size_of::<VS_FIXEDFILEINFO>() {
        return None;
    }
    // SAFETY: `found` points to `length` bytes inside `data`, which is still alive, and that
    // is enough for the structure. It holds only numbers, and need not be aligned.
    let info = unsafe { found.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    Some(Version::new(
        (info.dwFileVersionMS >> 16).into(),
        (info.dwFileVersionMS & 0xffff).into(),
        (info.dwFileVersionLS >> 16).into(),
    ))
}

#[cfg(test)]
mod tests {
    use std::process::Child;

    use tempfile::tempdir;

    use super::super::processes::next_lists_fail;
    use super::*;
    use crate::catalog::CATALOG;

    fn system_program(name: &str) -> PathBuf {
        let windows = std::env::var_os("SystemRoot").unwrap();
        Path::new(&windows).join("System32").join(name)
    }

    #[test]
    fn the_quotes_around_the_folder_are_removed() {
        assert_eq!(without_quotes(r#""C:\a b""#), r"C:\a b");
        assert_eq!(without_quotes(r"C:\a b"), r"C:\a b");
        assert_eq!(without_quotes(r#"""#), r#"""#);
        assert_eq!(without_quotes(""), "");
    }

    #[test]
    fn reads_the_version_of_a_program() {
        let version = program_version(&system_program("notepad.exe")).unwrap();
        // Its first two numbers can be 6.2 even on Windows 11, but the third is the build of
        // Windows, and 22000 is the first one of Windows 11.
        assert!(version.patch >= 22000, "{version}");

        let folder = tempdir().unwrap();
        let file = folder.path().join("ディスプレイ.exe");
        assert_eq!(program_version(&file), None);
        fs::write(&file, "not a program").unwrap();
        assert_eq!(program_version(&file), None);
    }

    #[test]
    fn arguments_depend_on_whether_it_is_installed() {
        assert_eq!(arguments(false), ["/S"]);
        assert_eq!(arguments(true), ["/S", "/UPDATE"]);
    }

    #[test]
    fn knows_the_apps_own_installer() {
        let app = "ディスプレイ切り替え";
        assert!(is_installer_of(
            app,
            "ディスプレイ切り替え-0.2.0-installer.exe"
        ));
        assert!(!is_installer_of(app, "display-control_0.2.0_x64-setup.exe"));
        assert!(!is_installer_of(app, "別のアプリ-0.2.0-installer.exe"));

        assert!(is_installer_of("App", "aPP-0.2.0-Installer.EXE"));
        assert!(!is_installer_of("App", "App-Tool-0.2.0-installer.exe"));
        assert!(!is_installer_of("App", "App.exe"));
    }

    #[test]
    fn an_installer_is_written_under_a_name_that_is_found() {
        let app = &CATALOG[0];
        let prepared = WindowsMachine::new()
            .prepare(app, &Version::new(0, 2, 0), b"package")
            .unwrap();

        assert_eq!(fs::read(&prepared.installer).unwrap(), b"package");
        let name = prepared.installer.file_name().unwrap().to_str().unwrap();
        assert_eq!(name, "ディスプレイ切り替え-0.2.0-installer.exe");
        assert!(is_installer_of(app.windows.uninstall_key, name));

        let folder = prepared.folder.path().to_path_buf();
        drop(prepared);
        assert!(!folder.exists());
    }

    #[test]
    fn a_failed_installer_is_told_apart() {
        let shell = |arguments: &str| {
            let mut command = command(&system_program("cmd.exe"));
            command.args(["/D", "/C"]).arg(arguments);
            command
        };
        let limit = Duration::from_secs(30);
        assert_eq!(run(shell("exit 0"), limit).unwrap(), Ended::Well);
        assert_eq!(run(shell("exit 2"), limit).unwrap(), Ended::Badly);
        assert!(run(command(Path::new(r"C:\no such.exe")), limit).is_err());
    }

    #[test]
    fn a_slow_installer_is_not_stopped() {
        let folder = tempdir().unwrap();
        let done = folder.path().join("done");
        let mut slow = command(&system_program("cmd.exe"));
        // `ping` waits a second between two tries.
        slow.args(["/D", "/C", "ping -n 3 127.0.0.1 & echo done> done"])
            .current_dir(folder.path());

        assert_eq!(run(slow, Duration::ZERO).unwrap(), Ended::NotYet);

        assert!(!done.exists());
        let start = Instant::now();
        while !done.exists() {
            assert!(start.elapsed() < Duration::from_secs(30), "it was stopped");
            thread::sleep(INTERVAL);
        }
        // Until the shell has left the folder, it cannot be deleted.
        thread::sleep(INTERVAL);
    }

    #[test]
    fn the_product_is_found_by_the_folder_of_the_program() {
        let entries = || {
            let entry = |product: &str, folder: &str| (product.to_string(), folder.into());
            vec![
                entry("Other", r"C:\Apps\Other"),
                entry("ディスプレイ切り替え", r"C:\Apps\Screens\"),
                entry("Without a folder", ""),
                entry("Inside", r"C:\Apps\Screens\Tool"),
                entry("Left behind", r"c:\apps\SCREENS"),
            ]
        };
        let products = |program: &str| products_at(Path::new(program), entries());

        assert_eq!(products(r"C:\Apps\Other\app.exe"), ["Other"]);
        assert_eq!(
            products(r"C:\Apps\Screens\app.exe"),
            ["ディスプレイ切り替え", "Left behind"]
        );
        assert_eq!(products(r"C:\Apps\app.exe"), [""; 0]);
    }

    /// Set for the copy of the tests that stands in for an installer.
    const STAND_IN: &str = "APP_LAUNCHER_STAND_IN";

    /// A harmless program with the name of an installer. It ends when its input does.
    struct StandIn {
        program: Child,
        _folder: TempDir,
    }

    impl StandIn {
        fn start(product: &str) -> Self {
            let folder = tempdir().unwrap();
            let name = installer_name(product, &Version::new(0, 0, 1));
            let copy = folder.path().join(name);
            fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
            let program = command(&copy)
                .args([
                    "--exact",
                    "machine::windows::tests::stands_in_for_an_installer",
                ])
                .env(STAND_IN, "1")
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            Self {
                program,
                _folder: folder,
            }
        }

        fn end(mut self) {
            drop(self.program.stdin.take());
            assert!(self.program.wait().unwrap().success());
        }
    }

    /// Does nothing unless a test here starts it.
    #[test]
    fn stands_in_for_an_installer() {
        if std::env::var_os(STAND_IN).is_some() {
            io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
        }
    }

    #[test]
    fn an_app_is_not_opened_while_its_installer_runs() {
        let product = "AppLauncherOpenTest";
        let products = ["Another".to_string(), product.to_string()];
        // Prints a name and ends.
        let program = system_program("hostname.exe");

        let installer = StandIn::start(product);
        let refused = open_unless_installing(&program, &products).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "AppLauncherOpenTest is being installed"
        );
        assert!(open_unless_installing(&program, &products[..1]).is_ok());

        installer.end();
        assert!(open_unless_installing(&program, &products).is_ok());
    }

    #[test]
    fn waiting_for_another_installer_has_a_limit() {
        let product = "AppLauncherWaitTest";
        let installer = StandIn::start(product);
        let start = Instant::now();
        assert!(!wait_for_installer(product, Duration::from_millis(500)));
        assert!(start.elapsed() >= Duration::from_millis(500));

        installer.end();
        assert!(wait_for_installer(product, Duration::ZERO));
    }

    #[test]
    fn nothing_is_replaced_or_opened_while_the_processes_are_unknown() {
        let machine = WindowsMachine::new();
        let program = system_program("hostname.exe");
        let installed = Installed {
            version: Version::new(0, 1, 0),
            path: program.clone(),
        };

        next_lists_fail(u32::MAX);
        assert!(!machine.wait_for_other_installer(&CATALOG[0]));
        assert!(machine.is_running(&installed));
        let refused = open_unless_installing(&program, &["Product".to_string()]).unwrap_err();
        assert_eq!(refused.to_string(), "its installer may be running");
    }
}
