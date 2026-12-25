//! Looks at the processes that run on this computer.

use std::path::{Path, PathBuf};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// The processes that were started from this executable, not from another one of the same
/// name.
pub fn pids_of(exe: &Path) -> Vec<u32> {
    let wanted = comparable(exe);
    let Some(name) = wanted.file_name() else {
        return Vec::new();
    };
    let kind = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
    let Some(system) = processes(kind) else {
        return Vec::new();
    };
    let candidates = system.processes().values();
    candidates
        .filter(|process| {
            process.exe().is_some_and(|exe| {
                // The names are compared first, so that few paths have to be looked up.
                without_case(exe).file_name() == Some(name) && comparable(exe) == wanted
            })
        })
        .map(|process| process.pid().as_u32())
        .collect()
}

/// Whether a process has a name for which `name` says yes. A name is that of the executable,
/// without its folder.
pub fn is_any_running(name: impl Fn(&str) -> bool) -> bool {
    processes(ProcessRefreshKind::nothing()).is_some_and(|system| {
        let mut processes = system.processes().values();
        processes.any(|process| name(&process.name().to_string_lossy()))
    })
}

fn processes(kind: ProcessRefreshKind) -> Option<System> {
    match System::new() {
        Ok(mut system) => {
            // Only processes: on Linux their threads would be listed too.
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind.without_tasks());
            Some(system)
        }
        Err(error) => {
            eprintln!("cannot look at the processes: {error:?}");
            None
        }
    }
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
fn without_case(path: &Path) -> PathBuf {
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
        assert!(pids_of(&this_program()).contains(&std::process::id()));
    }

    #[test]
    fn a_program_with_the_same_name_elsewhere_does_not_count() {
        let folder = tempdir().unwrap();
        let other = folder.path().join(this_program().file_name().unwrap());

        assert_eq!(pids_of(&other), [0; 0], "a missing file");
        fs::write(&other, "").unwrap();
        assert_eq!(pids_of(&other), [0; 0]);
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_followed() {
        let program = this_program();
        let folder = tempdir().unwrap();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(program.parent().unwrap(), &link).unwrap();

        let linked = link.join(program.file_name().unwrap());
        assert!(pids_of(&linked).contains(&std::process::id()));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_path_can_be_written_in_several_ways() {
        let program = this_program();
        let upper = PathBuf::from(program.to_str().unwrap().to_uppercase());
        // Starts with `\\?\`.
        let verbatim = program.canonicalize().unwrap();

        for path in [upper, verbatim] {
            let pids = pids_of(&path);
            assert!(pids.contains(&std::process::id()), "{}", path.display());
        }
    }

    #[test]
    fn finds_a_process_by_its_name() {
        let program = this_program();
        let own = program.file_name().unwrap().to_str().unwrap();

        // Linux cuts long names.
        assert!(is_any_running(
            |name| !name.is_empty() && own.starts_with(name)
        ));
        assert!(!is_any_running(|name| name == "no-such-program-0.0.0"));
    }
}
