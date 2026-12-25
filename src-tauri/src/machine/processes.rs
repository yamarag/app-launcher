//! Looks at the processes that run on this computer.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const ATTEMPTS: u32 = 3;
const PAUSE: Duration = Duration::from_millis(100);

/// The processes could not be listed, so nothing can be said about any of them. Whoever asks
/// has to go on as if the answer were the one that stops an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unknown;

/// The processes of this executable, not of another one of the same name.
pub fn pids_of(exe: &Path) -> Result<Vec<u32>, Unknown> {
    let wanted = comparable(exe);
    let Some(name) = wanted.file_name() else {
        return Ok(Vec::new());
    };
    let system = list(ProcessRefreshKind::nothing().with_exe(UpdateKind::Always))?;
    let candidates = system.processes().values();
    let running = candidates.filter(|process| {
        process.exe().is_some_and(|exe| {
            // The names are compared first, so that few paths have to be looked up.
            without_case(exe).file_name() == Some(name)
                && (comparable(exe) == wanted || runs_file(process.pid(), &wanted))
        })
    });
    Ok(running.map(|process| process.pid().as_u32()).collect())
}

/// Whether a process of this executable runs. `true` when that is unknown.
pub fn may_be_running(exe: &Path) -> bool {
    pids_of(exe) != Ok(Vec::new())
}

/// Whether a process has a name for which `name` says yes. A name is that of the executable,
/// without its folder.
pub fn is_any_running(name: impl Fn(&str) -> bool) -> Result<bool, Unknown> {
    let system = list(ProcessRefreshKind::nothing())?;
    let mut processes = system.processes().values();
    Ok(processes.any(|process| name(&process.name().to_string_lossy())))
}

/// Whether the process runs this very file, wherever it was when the process started. On macOS
/// `sysinfo` gives only the path at that time. It still counts too: an app that has just
/// updated itself runs from a file that is no longer there.
#[cfg(target_os = "macos")]
fn runs_file(pid: Pid, wanted: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let Some(path) = current_path(pid) else {
        return false;
    };
    let (Ok(running), Ok(wanted)) = (path.metadata(), wanted.metadata()) else {
        return false;
    };
    // The numbers of the files are unique only within one volume.
    let volume = translocated_from(&path).unwrap_or(running.dev());
    running.ino() == wanted.ino() && volume == wanted.dev()
}

#[cfg(not(target_os = "macos"))]
fn runs_file(_: Pid, _: &Path) -> bool {
    false
}

/// Where the executable of the process is now.
#[cfg(target_os = "macos")]
fn current_path(pid: Pid) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let pid = libc::pid_t::try_from(pid.as_u32()).ok()?;
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the pointer is to `path`, which is as long as the call is told.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(length).ok()?);
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

/// The volume the app is really on, when macOS shows it at a temporary place (App
/// Translocation), as it does with one that was downloaded and not moved in Finder. That place
/// is a volume of its own, in which the files keep their numbers.
#[cfg(target_os = "macos")]
fn translocated_from(path: &Path) -> Option<u64> {
    use std::ffi::{CStr, CString, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: every field is a number or an array of numbers, for which zero is a value.
    let mut place: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` ends with NUL, and both live until the call returns.
    if unsafe { libc::statfs(path.as_ptr(), &mut place) } != 0 {
        return None;
    }
    // SAFETY: the system ends both names with NUL.
    let (kind, app) = unsafe {
        (
            CStr::from_ptr(place.f_fstypename.as_ptr()),
            CStr::from_ptr(place.f_mntfromname.as_ptr()),
        )
    };
    if kind != c"nullfs" {
        return None;
    }
    // The app may have been renamed since then, but its folder is still there.
    let app = Path::new(OsStr::from_bytes(app.to_bytes()));
    let found = app.ancestors().find_map(|path| path.metadata().ok())?;
    Some(found.dev())
}

fn list(kind: ProcessRefreshKind) -> Result<System, Unknown> {
    let own = Pid::from_u32(std::process::id());
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            thread::sleep(PAUSE);
        }
        let Ok(mut system) = System::new() else {
            continue;
        };
        refresh(&mut system, kind);
        // `sysinfo` does not say why it failed. A list without the launcher itself is not
        // complete, and an empty one least of all.
        if system.process(own).is_some() {
            return Ok(system);
        }
    }
    eprintln!("cannot list the processes");
    Err(Unknown)
}

fn refresh(system: &mut System, kind: ProcessRefreshKind) {
    #[cfg(test)]
    if fails_now() {
        return;
    }
    // Only processes: on Linux their threads would be listed too.
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind.without_tasks());
}

#[cfg(test)]
thread_local! {
    static FAILURES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Leaves the next lists of this thread empty, as when the system refuses to give one.
#[cfg(test)]
pub(super) fn next_lists_fail(count: u32) {
    FAILURES.set(count);
}

#[cfg(test)]
fn fails_now() -> bool {
    let left = FAILURES.get();
    FAILURES.set(left.saturating_sub(1));
    left > 0
}

/// The same for every way to write the path of a file: through symbolic links, with `\\?\`
/// in front, or with other capital letters on Windows.
fn comparable(path: &Path) -> PathBuf {
    without_case(&path.canonicalize().unwrap_or_else(|_| path.into()))
}

#[cfg(not(target_os = "windows"))]
fn without_case(path: &Path) -> PathBuf {
    path.into()
}

/// Also without `\\?\`, which `canonicalize` adds but a path that cannot be looked up lacks.
#[cfg(target_os = "windows")]
pub(super) fn without_case(path: &Path) -> PathBuf {
    let path = path.to_string_lossy().to_lowercase();
    path.strip_prefix(r"\\?\").unwrap_or(&path).into()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::*;

    // The only process the tests can count on is their own.
    fn this_program() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    #[test]
    fn finds_the_processes_of_a_program() {
        assert!(
            pids_of(&this_program())
                .unwrap()
                .contains(&std::process::id())
        );
    }

    #[test]
    fn a_program_with_the_same_name_elsewhere_does_not_count() {
        let folder = tempdir().unwrap();
        let other = folder.path().join(this_program().file_name().unwrap());

        assert_eq!(pids_of(&other), Ok(vec![]), "a missing file");
        fs::write(&other, "").unwrap();
        assert_eq!(pids_of(&other), Ok(vec![]));
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_followed() {
        let program = this_program();
        let folder = tempdir().unwrap();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(program.parent().unwrap(), &link).unwrap();

        let linked = link.join(program.file_name().unwrap());
        assert!(pids_of(&linked).unwrap().contains(&std::process::id()));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_path_can_be_written_in_several_ways() {
        let program = this_program();
        let upper = PathBuf::from(program.to_str().unwrap().to_uppercase());
        // Starts with `\\?\`.
        let verbatim = program.canonicalize().unwrap();

        for path in [upper, verbatim] {
            let pids = pids_of(&path).unwrap();
            assert!(pids.contains(&std::process::id()), "{}", path.display());
        }
    }

    #[test]
    fn finds_a_process_by_its_name() {
        let program = this_program();
        let own = program.file_name().unwrap().to_str().unwrap();

        // Linux cuts long names.
        let is_own = |name: &str| !name.is_empty() && own.starts_with(name);
        assert_eq!(is_any_running(is_own), Ok(true));
        let is_other = |name: &str| name == "no-such-program-0.0.0";
        assert_eq!(is_any_running(is_other), Ok(false));
    }

    #[test]
    fn a_failed_list_is_not_an_empty_one() {
        let missing = Path::new("/no such program");
        assert_eq!(pids_of(missing), Ok(vec![]));
        assert!(!may_be_running(missing));

        next_lists_fail(u32::MAX);
        assert_eq!(pids_of(missing), Err(Unknown));
        assert_eq!(is_any_running(|_| true), Err(Unknown));
        assert!(may_be_running(missing));
    }

    #[test]
    fn a_list_is_asked_for_again() {
        next_lists_fail(ATTEMPTS - 1);
        let running = pids_of(&this_program()).unwrap();
        assert!(running.contains(&std::process::id()));

        next_lists_fail(ATTEMPTS);
        assert_eq!(pids_of(&this_program()), Err(Unknown));
        // It used up the failures, so it did not give up early.
        assert!(pids_of(&this_program()).is_ok());
    }
}
