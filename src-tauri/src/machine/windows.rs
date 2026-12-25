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
use super::processes::{is_any_running, pids_of};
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
        let start = Instant::now();
        while installer_runs(app.windows.uninstall_key) {
            if start.elapsed() >= OTHER_INSTALLER_LIMIT {
                return false;
            }
            thread::sleep(INTERVAL);
        }
        true
    }

    fn is_running(&self, installed: &Installed) -> bool {
        !pids_of(&installed.path).is_empty()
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
        // Its files may be half replaced.
        if product_of(&installed.path).is_some_and(|product| installer_runs(&product)) {
            return Err(io::Error::other("the app is being installed"));
        }
        let mut app = command(&installed.path);
        if let Some(folder) = installed.path.parent() {
            app.current_dir(folder);
        }
        app.spawn().map(drop)
    }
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

fn installer_runs(product: &str) -> bool {
    is_any_running(|process| is_installer_of(product, process))
}

/// Where the uninstall entry says that the app is.
fn install_folder(uninstall_key: &str) -> Option<PathBuf> {
    let entry = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(format!(r"{UNINSTALL}\{uninstall_key}"))
        .ok()?;
    let folder: String = entry.get_value("InstallLocation").ok()?;
    Some(without_quotes(&folder).into())
}

/// The product that was installed into the folder of the program.
fn product_of(program: &Path) -> Option<String> {
    let entries = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(UNINSTALL)
        .ok()?;
    let mut products = entries.enum_keys().filter_map(Result::ok);
    products.find(|product| install_folder(product).as_deref() == program.parent())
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
    use tempfile::tempdir;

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
}
