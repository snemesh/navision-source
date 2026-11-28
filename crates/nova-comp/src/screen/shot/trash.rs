// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a screenshot thrown away from its thumbnail's menu goes: into the
//! trash as Files does it (`nova_files::ops::trash`: the XDG trash with a
//! `.trashinfo`, so it can be restored). The bin is a trait: another one
//! can stand in. The thumbnail throws on a thread of its own and says the
//! outcome ([`super::thumb`]).

use std::path::{Path, PathBuf};

/// Where thrown-away screenshots go.
pub trait Bin: Send + Sync {
    fn throw(&self, path: &Path) -> Result<(), String>;
}

/// The XDG trash, as Files uses it.
pub struct XdgTrash;

impl Bin for XdgTrash {
    fn throw(&self, path: &Path) -> Result<(), String> {
        let report = nova_files::ops::trash(&[path.to_owned()], &nova_files::ops::Progress::default());
        match report.failed.first() {
            Some((_, err)) => Err(err.to_string()),
            None => Ok(()),
        }
    }
}

/// How throwing a file away went.
pub struct Trashed {
    pub path: PathBuf,
    pub result: Result<(), String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_there_is_an_error_in_words() {
        // Moving into the trash itself is nova-files' (and tested there);
        // this one touches no trash at all.
        let missing = std::env::temp_dir().join(format!("nova-shot-gone-{}.png", std::process::id()));
        assert!(XdgTrash.throw(&missing).is_err_and(|e| !e.is_empty()));
    }
}
