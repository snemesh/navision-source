// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which agent CLIs are installed and signed in, and the models they
//! offer: what Settings shows. Each CLI answers through its adapter
//! ([`crate::providers::CliAdapter`]).

use crate::{providers, Provider};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub provider: Provider,
    /// The CLI; `None` when it is not installed.
    pub program: Option<PathBuf>,
    pub signed_in: bool,
    /// Plan and account as the CLI reports them ("max · me@example.com",
    /// "ChatGPT"); empty when not signed in.
    pub account: String,
    /// Why it could not be asked ([`providers::STATUS_WAIT`] passed, it did
    /// not start); `None` when it answered.
    pub error: Option<String>,
}

/// Every provider's status, in [`providers::all`]'s order. Runs each CLI
/// once, all at the same time, so call it off the shell's thread.
pub fn all() -> Vec<Status> {
    let asked: Vec<_> = providers::all().into_iter().map(|a| a.id()).map(|p| (p, std::thread::Builder::new().name("nova-agent-status".into()).spawn(move || status(p)))).collect();
    asked
        .into_iter()
        .map(|(p, thread)| match thread {
            Ok(thread) => thread.join().unwrap_or_else(|_| Status { provider: p, program: None, signed_in: false, account: String::new(), error: Some("the check failed".into()) }),
            // No thread: asked here.
            Err(_) => status(p),
        })
        .collect()
}

pub fn status(provider: Provider) -> Status {
    let (Some(adapter), Some(program)) = (provider.adapter(), find(provider)) else {
        return Status { provider, program: None, signed_in: false, account: String::new(), error: None };
    };
    let sign_in = adapter.sign_in(&program);
    Status { provider, program: Some(program), signed_in: sign_in.signed_in, account: sign_in.account, error: sign_in.error }
}

/// [`status`] of `provider`'s CLI keeping its settings in `folder`: a
/// subscription of its own ([`crate::accounts`]).
pub fn status_in(provider: Provider, folder: &Path) -> Status {
    let (Some(adapter), Some(program)) = (provider.adapter(), find(provider)) else {
        return Status { provider, program: None, signed_in: false, account: String::new(), error: None };
    };
    let sign_in = adapter.sign_in_in(&program, folder);
    Status { provider, program: Some(program), signed_in: sign_in.signed_in, account: sign_in.account, error: sign_in.error }
}

/// A model the CLI offers: what to pass (`--model`, `model`) and its name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Model {
    pub id: String,
    pub label: String,
    /// Effort ids it takes, least first; empty: the CLI's common list
    /// ([`crate::effort::levels`]).
    pub efforts: Vec<String>,
}

/// What a CLI lists: the models the menus offer and those an agent's page
/// offers to add (older pinned versions). Only what the CLI itself listed
/// (or takes whatever the subscription, as Claude Code's aliases).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalog {
    pub models: Vec<Model>,
    pub more: Vec<Model>,
}

/// Models the subscription offers, the CLI's default first where it says.
/// It may start the CLI for a moment, so call this off the shell's thread.
pub fn models(provider: Provider) -> Vec<Model> {
    provider.adapter().map(|a| a.models()).unwrap_or_default()
}

/// [`models`] with the ones to add; the same CLI run.
pub fn catalog(provider: Provider) -> Catalog {
    provider.adapter().map(|a| a.catalog()).unwrap_or_default()
}

/// The CLI on `PATH`, else where its installer puts it (`~/.local/bin`),
/// which a systemd service's `PATH` does not include.
pub fn find(provider: Provider) -> Option<PathBuf> {
    find_program(provider.adapter()?.program())
}

/// Program `name` on `PATH`, else in `~/.local/bin`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::env::split_paths(&path)
        .chain(home.map(|h| h.join(".local/bin")))
        .map(|dir| dir.join(name))
        .find(|p| is_executable(p))
}

/// Where Anthropic's package puts Claude Desktop.
const CLAUDE_DESKTOP: &str = "/usr/lib/claude-desktop/claude-desktop";

/// Claude Desktop is installed: its package's program, or `claude-desktop`
/// on `PATH`. Reads the disk, so call it off the shell's thread.
pub fn claude_desktop() -> bool {
    is_executable(Path::new(CLAUDE_DESKTOP)) || find_program("claude-desktop").is_some()
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_with_no_adapter_is_not_installed() {
        let gone = Provider::named("no-such-cli");
        assert_eq!(status(gone), Status { provider: gone, program: None, signed_in: false, account: String::new(), error: None });
        assert!(models(gone).is_empty() && catalog(gone) == Catalog::default() && find(gone).is_none());
    }
}
