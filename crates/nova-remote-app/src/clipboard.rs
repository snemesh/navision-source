// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Mac's clipboard for the app's own fields: `pbcopy` and `pbpaste`,
//! the system's tools, run on a press (a few milliseconds, only when the
//! person copies or pastes). Elsewhere (a Linux build) there is none.

use std::io::Write;
use std::process::{Command, Stdio};

/// Put `text` on the clipboard.
pub fn set(text: &str) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let copied = Command::new("pbcopy").stdin(Stdio::piped()).spawn().and_then(|mut child| {
        if let Some(mut input) = child.stdin.take() {
            input.write_all(text.as_bytes())?;
        }
        child.wait()
    });
    if let Err(err) = copied {
        tracing::warn!(%err, "remote: pbcopy failed");
    }
}

/// The clipboard's text, if it holds any.
pub fn get() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = Command::new("pbpaste").stdin(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned()).filter(|t| !t.is_empty())
}
