//! Finds, closes, replaces and opens apps on macOS.

use std::collections::HashSet;
use std::ffi::{CString, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use objc2_app_kit::NSRunningApplication;
use semver::Version;
use serde::Deserialize;
use tempfile::TempDir;

use super::place_failed;
use super::processes::{may_be_running, pids_of};
use crate::catalog::ManagedApp;
use crate::installer::{Closing, InstallProblem, Installed, Machine};

const QUIT_LIMIT: Duration = Duration::from_secs(10);
const QUIT_INTERVAL: Duration = Duration::from_millis(100);

pub struct MacMachine {
    /// Where the apps are.
    folder: PathBuf,
    /// Where files can be put for a while.
    temp: PathBuf,
}

/// An app that was unpacked and checked.
pub struct Prepared {
    app: PathBuf,
    /// Holds `app`, and after an update the replaced version. Deleted when dropped.
    staging: TempDir,
}

/// The part of `Info.plist` that is read here.
#[derive(Deserialize)]
struct Info {
    #[serde(rename = "CFBundleIdentifier")]
    id: String,
    #[serde(rename = "CFBundleShortVersionString")]
    version: Version,
    #[serde(rename = "CFBundleExecutable")]
    executable: String,
}

impl MacMachine {
    pub fn new() -> Self {
        Self::in_folder("/Applications".into())
    }

    /// Uses another folder in place of `/Applications`.
    pub fn in_folder(folder: PathBuf) -> Self {
        Self {
            folder,
            temp: std::env::temp_dir(),
        }
    }

    fn staging(&self) -> io::Result<TempDir> {
        // Hidden, for when it has to be in `/Applications`.
        tempfile::Builder::new()
            .prefix(".app-launcher-")
            .tempdir_in(staging_parent(&self.folder, &self.temp)?)
    }
}

impl Default for MacMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine for MacMachine {
    type Prepared = Prepared;

    fn installed(&self, app: &ManagedApp) -> Option<Installed> {
        let found: Vec<Installed> = apps_in(&self.folder)
            .ok()?
            .into_iter()
            .filter_map(|path| {
                let info = info(&path)?;
                (info.id == app.mac.bundle_id).then_some(Installed {
                    version: info.version,
                    path,
                })
            })
            .collect();
        preferred(found, app.mac.bundle_name)
    }

    fn prepare(
        &self,
        app: &ManagedApp,
        version: &Version,
        package: &[u8],
    ) -> Result<Prepared, InstallProblem> {
        let staging = self.staging().map_err(place_failed)?;
        unpack(staging, app, version, package).map_err(place_failed)
    }

    fn wait_for_other_installer(&self, _: &ManagedApp) -> bool {
        true
    }

    fn is_running(&self, installed: &Installed) -> bool {
        executable(&installed.path).is_some_and(|exe| may_be_running(&exe))
    }

    fn close(&self, installed: &Installed) -> Closing {
        match executable(&installed.path) {
            Some(exe) => quit(&exe, QUIT_LIMIT),
            None => Closing::Closed,
        }
    }

    fn place(
        &self,
        app: &ManagedApp,
        installed: Option<&Installed>,
        prepared: Prepared,
    ) -> Result<(), InstallProblem> {
        let moved = match installed {
            // At no moment is there no app, and the replaced version ends up in `staging`.
            Some(installed) => rename(&prepared.app, &installed.path, libc::RENAME_SWAP),
            // Fails when something has that name already.
            None => {
                let new = self.folder.join(app.mac.bundle_name);
                rename(&prepared.app, &new, libc::RENAME_EXCL)
            }
        };
        moved.map_err(refused_or_failed)?;
        if let Err(error) = prepared.staging.close() {
            eprintln!("cannot delete the replaced version: {error}");
        }
        Ok(())
    }

    fn open(&self, installed: &Installed, in_background: bool) -> io::Result<()> {
        let status = Command::new("/usr/bin/open")
            .args(open_arguments(&installed.path, in_background))
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("`open` ended with {status}")))
        }
    }
}

/// "App Management" of macOS refuses with `EPERM`. `EACCES`, which has the same `kind`, comes
/// from the permissions of the files, and no setting of macOS changes those.
fn refused_or_failed(error: io::Error) -> InstallProblem {
    match error.raw_os_error() {
        Some(libc::EPERM) => InstallProblem::NotAllowed,
        _ => place_failed(error),
    }
}

/// The apps directly in a folder, by name. A symbolic link is not one of them: replacing it
/// would leave the app it points to as it is.
fn apps_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut apps = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "app")
            && entry.file_type()?.is_dir()
        {
            apps.push(path);
        }
    }
    apps.sort();
    Ok(apps)
}

/// The one with the usual name, else the first. The names are compared byte for byte, so a
/// name that is stored in decomposed form (`か` and its mark instead of `が`) is not the usual
/// one. That matters only when two apps have the same identifier.
fn preferred(mut found: Vec<Installed>, usual_name: &str) -> Option<Installed> {
    let usual = found
        .iter()
        .position(|installed| installed.path.ends_with(usual_name));
    (!found.is_empty()).then(|| found.swap_remove(usual.unwrap_or(0)))
}

fn info(app: &Path) -> Option<Info> {
    plist::from_file(app.join("Contents/Info.plist")).ok()
}

fn executable(app: &Path) -> Option<PathBuf> {
    Some(app.join("Contents/MacOS").join(info(app)?.executable))
}

/// Where to unpack an app so that it can be renamed into `folder`, which works only within
/// one volume.
fn staging_parent<'a>(folder: &'a Path, temp: &'a Path) -> io::Result<&'a Path> {
    let same_volume = fs::metadata(folder)?.dev() == fs::metadata(temp)?.dev();
    Ok(if same_volume { temp } else { folder })
}

/// Unpacks and checks the package.
fn unpack(
    staging: TempDir,
    app: &ManagedApp,
    version: &Version,
    package: &[u8],
) -> io::Result<Prepared> {
    unpack_into(staging.path(), package)?;

    let mut apps = apps_in(staging.path())?;
    let (Some(unpacked), None) = (apps.pop(), apps.pop()) else {
        return Err(io::Error::other(
            "the package does not hold exactly one app",
        ));
    };
    let info = info(&unpacked).ok_or_else(|| io::Error::other("`Info.plist` is unreadable"))?;
    if info.id != app.mac.bundle_id || info.version != *version {
        let found = format!("the package holds {} {}", info.id, info.version);
        return Err(io::Error::other(found));
    }
    // Everyone who uses this computer can open it, whatever the package says.
    fs::set_permissions(&unpacked, fs::Permissions::from_mode(0o755))?;
    Ok(Prepared {
        app: unpacked,
        staging,
    })
}

/// Unpacks a `.tar.gz`. Refuses it when a path in it leads out of the folder.
fn unpack_into(folder: &Path, package: &[u8]) -> io::Result<()> {
    for entry in tar::Archive::new(GzDecoder::new(package)).entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        // `unpack_in` would leave out `..` and a leading `/` without saying so.
        let stays_inside = path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        // It fails by itself when a symbolic link in the package leads outside.
        if !stays_inside || !entry.unpack_in(folder)? {
            let outside = format!("{} is outside of the package", path.display());
            return Err(io::Error::other(outside));
        }
    }
    Ok(())
}

fn rename(from: &Path, to: &Path, flags: libc::c_uint) -> io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both pointers are to strings that end with NUL and live until the call returns,
    // and the call only reads them.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), flags) };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Asks every process of the program to quit, and never forces one.
fn quit(exe: &Path, limit: Duration) -> Closing {
    let start = Instant::now();
    let mut asked = HashSet::new();
    loop {
        let running = pids_of(exe);
        if running == Ok(Vec::new()) {
            return Closing::Closed;
        }
        if start.elapsed() >= limit {
            return Closing::Refused;
        }
        for pid in running.unwrap_or_default() {
            // One that cannot be asked yet, because it has just started, is asked again.
            if !asked.contains(&pid) && ask_to_quit(pid) {
                asked.insert(pid);
            }
        }
        thread::sleep(QUIT_INTERVAL);
    }
}

fn ask_to_quit(pid: u32) -> bool {
    libc::pid_t::try_from(pid)
        .ok()
        .and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
        .is_some_and(|app| app.terminate())
}

fn open_arguments(app: &Path, in_background: bool) -> Vec<OsString> {
    let mut arguments = Vec::new();
    if in_background {
        arguments.push("-g".into());
    }
    arguments.push(app.into());
    arguments
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::{Child, Command, Stdio};

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tempfile::tempdir;

    use super::super::processes::next_lists_fail;
    use super::*;
    use crate::catalog::CATALOG;

    const APP: &ManagedApp = &CATALOG[0];
    const USUAL: &str = "ディスプレイ切り替え.app";
    const OTHER_ID: &str = "com.example.other";
    /// Set for the copy of the tests that stands in for an app.
    const STAND_IN: &str = "APP_LAUNCHER_STAND_IN";

    /// Temporary folders in place of `/Applications` and of the temporary folder.
    struct Computer {
        machine: MacMachine,
        _folders: [TempDir; 2],
    }

    impl Computer {
        fn new() -> Self {
            let folders = [tempdir().unwrap(), tempdir().unwrap()];
            let mut machine = MacMachine::in_folder(folders[0].path().into());
            machine.temp = folders[1].path().into();
            Self {
                machine,
                _folders: folders,
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.machine.folder.join(name)
        }

        fn add(&self, name: &str, id: &str, number: &str) -> PathBuf {
            let app = self.path(name);
            write_app(&app, id, number);
            app
        }

        fn installed(&self) -> Option<Installed> {
            self.machine.installed(APP)
        }

        fn prepare(&self, number: &str, package: &[u8]) -> Result<Prepared, InstallProblem> {
            self.machine.prepare(APP, &version(number), package)
        }

        fn names(&self) -> Vec<String> {
            names(&self.machine.folder)
        }

        /// What is left in the temporary folder.
        fn left_over(&self) -> Vec<String> {
            names(&self.machine.temp)
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn at(number: &str, path: PathBuf) -> Option<Installed> {
        Some(Installed {
            version: version(number),
            path,
        })
    }

    fn info_plist(id: &str, number: &str) -> Vec<u8> {
        let info = plist::Dictionary::from_iter([
            ("CFBundleIdentifier", id),
            ("CFBundleShortVersionString", number),
            ("CFBundleExecutable", "program"),
        ]);
        let mut file = Vec::new();
        plist::to_writer_xml(&mut file, &info).unwrap();
        file
    }

    /// `Contents/version` tells whose files are there, whatever `Info.plist` says.
    fn write_app(app: &Path, id: &str, number: &str) {
        fs::create_dir_all(app.join("Contents")).unwrap();
        fs::write(app.join("Contents/Info.plist"), info_plist(id, number)).unwrap();
        fs::write(app.join("Contents/version"), number).unwrap();
    }

    fn files_of(app: &Path) -> String {
        fs::read_to_string(app.join("Contents/version")).unwrap()
    }

    type Tar = tar::Builder<GzEncoder<Vec<u8>>>;

    fn tar() -> Tar {
        tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()))
    }

    fn finish(tar: Tar) -> Vec<u8> {
        tar.into_inner().unwrap().finish().unwrap()
    }

    fn add_app(tar: &mut Tar, name: &str, id: &str, number: &str) {
        let folder = tempdir().unwrap();
        write_app(folder.path(), id, number);
        // Nobody else could open it with this mode.
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o700)).unwrap();
        tar.append_dir_all(name, folder.path()).unwrap();
    }

    fn package(id: &str, number: &str) -> Vec<u8> {
        let mut tar = tar();
        add_app(&mut tar, USUAL, id, number);
        finish(tar)
    }

    fn own_package(number: &str) -> Vec<u8> {
        package(APP.mac.bundle_id, number)
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn finds_the_app_even_when_renamed() {
        let computer = Computer::new();
        assert_eq!(computer.installed(), None);

        let renamed = computer.add("Screens.app", APP.mac.bundle_id, "0.1.1");
        computer.add("Another.app", OTHER_ID, "9.0.0");

        assert_eq!(computer.installed(), at("0.1.1", renamed));
    }

    #[test]
    fn ignores_apps_with_another_identifier() {
        let computer = Computer::new();
        computer.add(USUAL, OTHER_ID, "0.1.1");

        assert_eq!(computer.installed(), None);
    }

    #[test]
    fn looks_only_at_apps_directly_in_the_folder() {
        let computer = Computer::new();
        computer.add("Utilities/Screens.app", APP.mac.bundle_id, "0.1.1");
        computer.add("Screens.backup", APP.mac.bundle_id, "0.1.1");
        // Replacing a link would leave the app it points to as it is.
        let elsewhere = tempdir().unwrap();
        write_app(elsewhere.path(), APP.mac.bundle_id, "0.1.1");
        symlink(elsewhere.path(), computer.path("Link.app")).unwrap();

        assert_eq!(computer.installed(), None);
    }

    #[test]
    fn prefers_the_usual_name() {
        let computer = Computer::new();
        let second = computer.add("B.app", APP.mac.bundle_id, "0.0.2");
        let first = computer.add("A.app", APP.mac.bundle_id, "0.0.1");
        assert_eq!(computer.installed(), at("0.0.1", first.clone()));

        let usual = computer.add(USUAL, APP.mac.bundle_id, "0.1.1");
        assert_eq!(computer.installed(), at("0.1.1", usual.clone()));

        // Not when it is another app.
        write_app(&usual, OTHER_ID, "0.1.1");
        fs::remove_dir_all(first).unwrap();
        assert_eq!(computer.installed(), at("0.0.2", second));
    }

    #[test]
    fn ignores_a_broken_info_plist() {
        let computer = Computer::new();
        let broken = computer.add("A.app", APP.mac.bundle_id, "0.1.0");
        fs::write(broken.join("Contents/Info.plist"), "<plist><dict>").unwrap();
        computer.add("B.app", APP.mac.bundle_id, "not a version");
        fs::create_dir(computer.path("C.app")).unwrap();
        assert_eq!(computer.installed(), None);

        let sound = computer.add("D.app", APP.mac.bundle_id, "0.1.1");
        assert_eq!(computer.installed(), at("0.1.1", sound));
    }

    #[test]
    fn places_a_new_app_under_its_usual_name() {
        let computer = Computer::new();

        let prepared = computer.prepare("0.2.0", &own_package("0.2.0")).unwrap();
        assert_eq!(computer.names(), [""; 0], "nothing is placed yet");
        assert_eq!(computer.machine.place(APP, None, prepared), Ok(()));

        let app = computer.path(USUAL);
        assert_eq!(computer.installed(), at("0.2.0", app.clone()));
        assert_eq!(mode(&app), 0o755);
        assert_eq!(computer.names(), [USUAL]);
        assert_eq!(computer.left_over(), [""; 0]);
    }

    #[test]
    fn replaces_the_app_where_it_was_found() {
        let computer = Computer::new();
        let app = computer.add("Screens.app", APP.mac.bundle_id, "0.1.1");
        fs::write(app.join("Contents/old"), "").unwrap();

        let prepared = computer.prepare("0.2.0", &own_package("0.2.0")).unwrap();
        assert_eq!(files_of(&app), "0.1.1", "untouched until it is replaced");
        let installed = computer.installed();
        let placed = computer.machine.place(APP, installed.as_ref(), prepared);

        assert_eq!(placed, Ok(()));
        assert_eq!(computer.installed(), at("0.2.0", app.clone()));
        assert_eq!(files_of(&app), "0.2.0");
        assert_eq!(names(&app.join("Contents")), ["Info.plist", "version"]);
        assert_eq!(mode(&app), 0o755);
        assert_eq!(computer.names(), ["Screens.app"]);
        assert_eq!(computer.left_over(), [""; 0]);
    }

    #[test]
    fn does_not_overwrite_another_app_with_the_same_name() {
        let computer = Computer::new();
        let other = computer.add(USUAL, OTHER_ID, "9.0.0");

        let prepared = computer.prepare("0.2.0", &own_package("0.2.0")).unwrap();
        let placed = computer.machine.place(APP, None, prepared);

        assert_eq!(placed, Err(InstallProblem::PlaceFailed));
        assert_eq!(files_of(&other), "9.0.0");
        assert_eq!(computer.names(), [USUAL]);
        assert_eq!(computer.left_over(), [""; 0]);
    }

    #[test]
    fn says_when_macos_does_not_let_the_app_be_changed() {
        let computer = Computer::new();
        let app = computer.add(USUAL, APP.mac.bundle_id, "0.1.1");
        let installed = computer.installed();
        let prepared = computer.prepare("0.2.0", &own_package("0.2.0")).unwrap();

        // The same error as for an app that "App Management" protects.
        let lock = |flag| {
            let changed = Command::new("/usr/bin/chflags")
                .arg(flag)
                .arg(&app)
                .status();
            assert!(changed.unwrap().success());
        };
        lock("uchg");
        let placed = computer.machine.place(APP, installed.as_ref(), prepared);
        lock("nouchg");

        assert_eq!(placed, Err(InstallProblem::NotAllowed));
        assert_eq!(files_of(&app), "0.1.1");
        assert_eq!(computer.left_over(), [""; 0]);
    }

    /// As for a user who is not an administrator. Allowing the launcher in the settings of
    /// macOS would not help.
    #[test]
    fn a_folder_without_permission_is_only_a_failure() {
        for number in [None, Some("0.1.1")] {
            let computer = Computer::new();
            let app = number.map(|number| computer.add(USUAL, APP.mac.bundle_id, number));
            let installed = computer.installed();
            let prepared = computer.prepare("0.2.0", &own_package("0.2.0")).unwrap();

            let allow = |mode| {
                let permissions = fs::Permissions::from_mode(mode);
                fs::set_permissions(&computer.machine.folder, permissions).unwrap();
            };
            allow(0o555);
            let placed = computer.machine.place(APP, installed.as_ref(), prepared);
            allow(0o755);

            assert_eq!(placed, Err(InstallProblem::PlaceFailed));
            assert_eq!(app.as_deref().map(files_of).as_deref(), number);
            assert_eq!(computer.left_over(), [""; 0]);
        }
    }

    #[test]
    fn says_when_nothing_may_be_unpacked() {
        let computer = Computer::new();
        let allow = |mode| {
            let permissions = fs::Permissions::from_mode(mode);
            fs::set_permissions(&computer.machine.temp, permissions).unwrap();
        };
        allow(0o555);
        let problem = computer.prepare("0.2.0", &own_package("0.2.0")).err();
        allow(0o755);

        assert_eq!(problem, Some(InstallProblem::PlaceFailed));
        assert_eq!(computer.names(), [""; 0]);
        assert_eq!(computer.left_over(), [""; 0]);
    }

    fn assert_refused(number: &str, package: &[u8]) {
        let computer = Computer::new();
        let problem = computer.prepare(number, package).err();

        assert_eq!(problem, Some(InstallProblem::PlaceFailed));
        assert_eq!(computer.names(), [""; 0]);
        assert_eq!(computer.left_over(), [""; 0]);
    }

    #[test]
    fn refuses_a_package_with_another_identifier_or_version() {
        assert_refused("0.2.0", &package(OTHER_ID, "0.2.0"));
        assert_refused("0.2.0", &own_package("0.1.1"));
    }

    #[test]
    fn refuses_a_package_with_two_apps() {
        let mut two = tar();
        add_app(&mut two, USUAL, APP.mac.bundle_id, "0.2.0");
        add_app(&mut two, "Another.app", OTHER_ID, "0.2.0");

        assert_refused("0.2.0", &finish(two));
    }

    #[test]
    fn refuses_a_package_without_an_app() {
        let mut deeper = tar();
        add_app(
            &mut deeper,
            "Folder/Screens.app",
            APP.mac.bundle_id,
            "0.2.0",
        );

        assert_refused("0.2.0", &finish(deeper));
        assert_refused("0.2.0", &finish(tar()));
        assert_refused("0.2.0", b"not an archive");
    }

    /// `tar::Builder` does not write such a path itself.
    fn append_raw(tar: &mut Tar, path: &str, content: &[u8]) {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, content).unwrap();
    }

    #[test]
    fn refuses_a_package_that_escapes_its_folder() {
        let outside = tempdir().unwrap();
        let absolute = outside.path().join("absolute");
        for path in [
            "../escaped",
            "X.app/../../escaped",
            absolute.to_str().unwrap(),
        ] {
            let mut escaping = tar();
            add_app(&mut escaping, USUAL, APP.mac.bundle_id, "0.2.0");
            append_raw(&mut escaping, path, b"escaped");

            assert_refused("0.2.0", &finish(escaping));
        }

        let mut linked = tar();
        add_app(&mut linked, USUAL, APP.mac.bundle_id, "0.2.0");
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        let name = format!("{USUAL}/link");
        linked
            .append_link(&mut link, &name, outside.path())
            .unwrap();
        append_raw(&mut linked, &format!("{name}/escaped"), b"escaped");
        assert_refused("0.2.0", &finish(linked));

        assert_eq!(names(outside.path()), [""; 0]);
    }

    #[test]
    fn refuses_a_hard_link_to_a_file_outside() {
        let outside = tempdir().unwrap();
        let file = outside.path().join("file");
        fs::write(&file, "outside").unwrap();
        // From the staging folder, which is in a temporary folder next to `outside`.
        let relative = Path::new("../..")
            .join(outside.path().file_name().unwrap())
            .join("file");

        for target in [&file, &relative] {
            let mut linked = tar();
            add_app(&mut linked, USUAL, APP.mac.bundle_id, "0.2.0");
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Link);
            link.set_size(0);
            let name = format!("{USUAL}/link");
            linked.append_link(&mut link, name, target).unwrap();

            assert_refused("0.2.0", &finish(linked));
        }
        assert_eq!(fs::metadata(&file).unwrap().nlink(), 1);
    }

    #[test]
    fn unpacks_where_the_app_can_be_moved_from() {
        let folder = tempdir().unwrap();
        let temp = tempdir().unwrap();
        assert_eq!(
            staging_parent(folder.path(), temp.path()).unwrap(),
            temp.path()
        );
        // `/dev` is always a volume of its own.
        let dev = Path::new("/dev");
        assert_eq!(staging_parent(dev, temp.path()).unwrap(), dev);
    }

    #[test]
    fn an_app_that_does_not_run_is_closed() {
        let computer = Computer::new();
        computer.add(USUAL, APP.mac.bundle_id, "0.1.1");
        let installed = computer.installed().unwrap();

        assert!(!computer.machine.is_running(&installed));
        assert_eq!(computer.machine.close(&installed), Closing::Closed);
    }

    #[test]
    fn an_app_is_not_closed_while_the_processes_are_unknown() {
        let computer = Computer::new();
        let app = computer.add(USUAL, APP.mac.bundle_id, "0.1.1");
        let installed = computer.installed().unwrap();
        let program = app.join("Contents/MacOS/program");

        next_lists_fail(u32::MAX);
        assert!(computer.machine.is_running(&installed));
        assert_eq!(quit(&program, Duration::ZERO), Closing::Refused);

        // It is asked again until the time is up.
        next_lists_fail(10);
        assert_eq!(quit(&program, QUIT_LIMIT), Closing::Closed);
    }

    /// Starts a copy of the tests as the program of the app. Nothing can ask it to quit,
    /// because it is not an app. It ends when its input does.
    fn start(app: &Path) -> Child {
        let program = app.join("Contents/MacOS/program");
        fs::create_dir(program.parent().unwrap()).unwrap();
        fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let mut running = Command::new(&program)
            .args(["--exact", "machine::mac::tests::stands_in_for_an_app"])
            .env(STAND_IN, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // macOS kills a program whose file is moved while it is still starting.
        let started = running.stderr.as_mut().unwrap();
        started.read_exact(&mut [0]).unwrap();
        running
    }

    #[test]
    fn a_program_that_does_not_quit_is_not_forced() {
        let computer = Computer::new();
        let app = computer.add(USUAL, APP.mac.bundle_id, "0.1.1");
        let program = app.join("Contents/MacOS/program");
        let mut running = start(&app);
        let installed = computer.installed().unwrap();

        assert!(computer.machine.is_running(&installed));
        let closing = quit(&program, Duration::from_millis(300));
        let still_running = running.try_wait().unwrap().is_none();
        drop(running.stdin.take());
        assert!(running.wait().unwrap().success());

        assert_eq!(closing, Closing::Refused);
        assert!(still_running);
        assert!(!computer.machine.is_running(&installed));
    }

    #[test]
    fn an_app_that_was_moved_while_running_is_still_running() {
        let computer = Computer::new();
        let app = computer.add(USUAL, APP.mac.bundle_id, "0.1.1");
        let mut running = start(&app);

        let renamed = computer.path("Renamed.app");
        fs::rename(&app, &renamed).unwrap();
        let found = computer.installed().unwrap();
        let renamed_runs = computer.machine.is_running(&found);
        // As when the app updates itself: the old program still runs from elsewhere.
        fs::rename(&renamed, computer.machine.temp.join("old")).unwrap();
        let new = computer.add(USUAL, APP.mac.bundle_id, "0.2.0");
        fs::create_dir(new.join("Contents/MacOS")).unwrap();
        fs::write(new.join("Contents/MacOS/program"), "").unwrap();
        let replaced_runs = computer.machine.is_running(&computer.installed().unwrap());
        // A copy that nobody started.
        let copy = computer.add("Copy.app", APP.mac.bundle_id, "0.1.1");
        fs::create_dir(copy.join("Contents/MacOS")).unwrap();
        fs::write(copy.join("Contents/MacOS/program"), "").unwrap();
        let copy_runs = computer.machine.is_running(&at("0.1.1", copy).unwrap());
        drop(running.stdin.take());
        assert!(running.wait().unwrap().success());

        assert_eq!(found.path, renamed);
        assert!(renamed_runs);
        assert!(replaced_runs);
        assert!(!copy_runs);
        assert!(!computer.machine.is_running(&found));
    }

    /// Does nothing unless a test above starts it.
    #[test]
    fn stands_in_for_an_app() {
        if std::env::var_os(STAND_IN).is_some() {
            io::stderr().write_all(b".").unwrap();
            io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
        }
    }

    #[test]
    fn opens_in_the_background_only_when_asked() {
        let app = Path::new("/Applications/a b.app");
        assert_eq!(open_arguments(app, false), ["/Applications/a b.app"]);
        assert_eq!(open_arguments(app, true), ["-g", "/Applications/a b.app"]);
    }

    #[test]
    fn a_missing_app_cannot_be_opened() {
        let missing = at("0.1.1", tempdir().unwrap().path().join("Missing.app")).unwrap();

        assert!(MacMachine::new().open(&missing, true).is_err());
    }
}
