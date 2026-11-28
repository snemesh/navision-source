// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tests' paths that surely are not there: a name inside a folder of this test
//! process that it has just removed. A system path the test hopes is absent is not one —
//! `/nonexistent` appeared on the build server as a root-only home folder and
//! a missing program there failed with «permission denied», not «not found» (#2116).
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// `name` inside a folder of this test process that is not there: nothing runs
/// or opens at it, and nothing is left behind in the temporary folder.
pub(crate) fn path(name: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nova-voxd-missing-{}-{n}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("a folder left by an earlier process of this id");
    }
    dir.join(name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_path_is_in_a_folder_of_its_own_that_is_not_there() {
        let (a, b) = (super::path("pw-play"), super::path("pw-play"));
        assert_ne!(a.parent(), b.parent());
        assert!(!a.parent().unwrap().exists());
        let err = std::process::Command::new(&a).spawn().unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }
}
