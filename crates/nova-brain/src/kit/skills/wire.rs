// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the tab's jobs work with: the net, the catalogs' cache, the stage,
//! the user's `.claude`, the trash and the GitHub token — real ones by
//! default, stand-ins in tests — and what a job's thread is handed.

use super::catalog::Ctx;
use super::net::{github_token, Curl, Net};
use super::run::Cancel;
use super::stage::Stage;
use super::Skills;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// The net, the cache and the user's `.claude` the jobs use (replaced in tests).
pub struct Wiring {
    pub net: Arc<dyn Net>,
    /// The catalogs' indexes.
    pub cache: PathBuf,
    /// Where skills are staged on their way in.
    pub stage: PathBuf,
    pub home: Option<PathBuf>,
    /// Where a removed skill goes: the trash, as Files puts things there.
    pub trash: fn(&Path) -> Result<(), String>,
    /// The person's GitHub token, if any.
    pub token: fn(&Cancel) -> Option<String>,
}

impl Default for Wiring {
    fn default() -> Self {
        Wiring {
            net: Arc::new(Curl),
            cache: nova_paths::xdg::cache_home().join("nova/skills"),
            stage: Stage::root(),
            home: crate::complete::skills::user_home(),
            trash: to_trash,
            token: github_token,
        }
    }
}

/// `path` to the trash (freedesktop.org's, `.trashinfo` and all).
fn to_trash(path: &Path) -> Result<(), String> {
    let report = nova_files::ops::trash(&[path.to_path_buf()], &nova_files::ops::Progress::default());
    match report.failed.first() {
        Some((p, err)) => Err(format!("{}: {err}", nova_paths::xdg::tilde(p))),
        None => Ok(()),
    }
}

/// What a job's thread gets.
pub(super) struct Job {
    pub net: Arc<dyn Net>,
    /// Stops this job (its «Отмена»), or the page's searches.
    pub cancel: Cancel,
    /// Stops what lives as long as the page (the token's question).
    pub page: Cancel,
    pub cache: PathBuf,
    pub stage: PathBuf,
    pub token: Arc<OnceLock<Option<String>>>,
    pub find_token: fn(&Cancel) -> Option<String>,
}

impl Job {
    /// The catalogs' context; the GitHub token is asked once per page, and
    /// only when a catalog talks to GitHub.
    pub fn with<T>(&self, f: impl FnOnce(&Ctx) -> T) -> T {
        let token = || self.token.get_or_init(|| (self.find_token)(&self.page)).clone();
        f(&Ctx { net: self.net.as_ref(), cancel: &self.cancel, cache: &self.cache, token: &token })
    }
}

impl Skills {
    /// What a job's thread gets: `cancel` stops it.
    pub(super) fn job_with(&self, cancel: &Cancel) -> Job {
        let w = &self.wiring;
        Job {
            net: w.net.clone(),
            cancel: cancel.clone(),
            page: self.page.clone(),
            cache: w.cache.clone(),
            stage: w.stage.clone(),
            token: self.token.clone(),
            find_token: w.token,
        }
    }
}
