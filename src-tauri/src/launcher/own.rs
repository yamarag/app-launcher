//! The update of the launcher itself: its state, and what it needs from the updater.

use semver::Version;
use serde::Serialize;

use super::book::Job;
use crate::releases::FetchProblem;

/// What the window shows about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnState {
    /// The version that can be installed, newer than the running one.
    pub new_version: Option<String>,
    pub job: Option<Job>,
    pub problem: Option<OwnProblem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OwnProblem {
    CheckFailed,
    UpdateFailed,
}

/// Where the launcher gets its own update, and how it replaces itself. The tests have one that
/// does neither.
pub trait SelfUpdater: Send + Sync {
    type Update: Send;

    /// `None` when nothing is newer than the running launcher.
    fn find_own(&self) -> Result<Option<(Version, Self::Update)>, FetchProblem>;

    /// `progress` gets the bytes received so far and the size of the file, if it is known.
    fn download_own(
        &self,
        update: &Self::Update,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, FetchProblem>;

    /// On Windows it does not return when it works: the launcher ends, and the installer opens
    /// it again.
    fn install_own(
        &self,
        update: Self::Update,
        package: Vec<u8>,
    ) -> Result<(), tauri_plugin_updater::Error>;

    fn restart(&self);
}

/// The state behind `OwnState`. `Book` makes sure that no app is installed at the same time.
#[derive(Default)]
pub(super) struct OwnUpdate {
    newer: Option<Version>,
    job: Option<Job>,
    /// The new version is in place. The job stays until the launcher starts again.
    placed: bool,
    problem: Option<OwnProblem>,
}

impl OwnUpdate {
    pub fn state(&self) -> OwnState {
        OwnState {
            new_version: self.newer.as_ref().map(Version::to_string),
            job: self.job,
            problem: self.problem,
        }
    }

    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }

    pub fn is_placing(&self) -> bool {
        self.job == Some(Job::Placing) && !self.placed
    }

    /// The answer of a check. An update that is running has looked for itself.
    pub fn checked(&mut self, newer: Option<Version>) {
        if self.is_running() {
            return;
        }
        // A failed update stays told as long as it can be tried again.
        if self.problem == Some(OwnProblem::CheckFailed) || self.newer != newer {
            self.problem = None;
        }
        self.newer = newer;
    }

    pub fn check_failed(&mut self) {
        if !self.is_running() && self.problem.is_none() {
            self.problem = Some(OwnProblem::CheckFailed);
        }
    }

    pub fn begin(&mut self) -> bool {
        if self.is_running() || self.newer.is_none() {
            return false;
        }
        self.job = Some(Job::Downloading { percent: None });
        self.problem = None;
        true
    }

    /// What is the newest now. `false` ends the update, because nothing is newer any more.
    pub fn found(&mut self, newer: Option<Version>) -> bool {
        self.newer = newer;
        if self.newer.is_none() {
            self.job = None;
        }
        self.is_running()
    }

    pub fn received(&mut self, percent: Option<u8>) {
        self.job = Some(Job::Downloading { percent });
    }

    pub fn start_placing(&mut self) {
        self.job = Some(Job::Placing);
    }

    pub fn placed(&mut self) {
        self.placed = true;
    }

    pub fn failed(&mut self) {
        self.job = None;
        self.placed = false;
        self.problem = Some(OwnProblem::UpdateFailed);
    }
}
