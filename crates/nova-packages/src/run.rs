// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Asking a package manager something: a program run to its end with no
//! input, its output kept even when it fails (dpkg-query exits 1 when one
//! of many files is nobody's).

use std::process::{Command, Stdio};

/// What `program` printed, and whether it succeeded; `None` when it could
/// not start (not installed).
pub fn ask(program: &str, args: &[&str]) -> Option<(bool, String)> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).env("LC_ALL", "C").output().ok()?;
    Some((out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_kept_when_the_program_fails() {
        assert_eq!(ask("sh", &["-c", "echo found; exit 1"]), Some((false, "found\n".into())));
        assert_eq!(ask("/nonexistent/dpkg-query", &[]), None);
    }
}
