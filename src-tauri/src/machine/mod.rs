//! Finds, closes, replaces and opens the apps on this computer.

pub mod processes;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub use elsewhere::NoMachine as ThisMachine;
#[cfg(target_os = "macos")]
pub use mac::MacMachine as ThisMachine;
#[cfg(target_os = "windows")]
pub use windows::WindowsMachine as ThisMachine;

/// The screen says only that it failed. The reason goes to standard error.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn place_failed(error: std::io::Error) -> crate::installer::InstallProblem {
    eprintln!("cannot install: {error}");
    crate::installer::InstallProblem::PlaceFailed
}

/// The launcher is built on Linux only by CI. Nothing is installed there and nothing can be.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod elsewhere {
    use std::io;

    use semver::Version;

    use crate::catalog::ManagedApp;
    use crate::installer::{Closing, InstallProblem, Installed, Machine};

    #[derive(Default)]
    pub struct NoMachine;

    impl NoMachine {
        pub fn new() -> Self {
            Self
        }
    }

    impl Machine for NoMachine {
        type Prepared = ();

        fn installed(&self, _: &ManagedApp) -> Option<Installed> {
            None
        }

        fn prepare(&self, _: &ManagedApp, _: &Version, _: &[u8]) -> Result<(), InstallProblem> {
            Err(InstallProblem::PlaceFailed)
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
            _: (),
        ) -> Result<(), InstallProblem> {
            Err(InstallProblem::PlaceFailed)
        }

        fn open(&self, _: &Installed, _: bool) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::catalog::CATALOG;
        use crate::installer::install;

        #[test]
        fn nothing_can_be_installed() {
            let app = &CATALOG[0];
            let machine = NoMachine::new();

            assert_eq!(machine.installed(app), None);
            assert_eq!(
                install(&machine, app, None, &Version::new(0, 2, 0), b"package").result,
                Err(InstallProblem::PlaceFailed)
            );
        }
    }
}
