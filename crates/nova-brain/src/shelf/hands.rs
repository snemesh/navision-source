// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What putting sessions away does outside the window, behind [`Hands`]:
//! sets the app's own archive of a session (Claude Desktop's files,
//! [`nova_agent::history::shelve`]). [`Local`] does it on this computer;
//! tests give their own.
//!
//! Everything here blocks — hundreds of the app's files —
//! and runs on the shelf's thread ([`super::tell`]), as long as it takes.

use nova_agent::history::ClaudeDesktop;
use nova_agent::Provider;

/// What putting sessions away needs of the world.
pub trait Hands: Send + Sync {
    /// Put session `id` of `provider` in its app's own archive (`archived`) or take it out.
    fn archive(&self, provider: Provider, id: &str, archived: bool) -> Result<(), String>;
}

/// No hands: a model without a window (tests of other parts) touches
/// nothing outside: no app is told.
pub struct Away;

impl Hands for Away {
    fn archive(&self, _: Provider, _: &str, _: bool) -> Result<(), String> {
        Ok(())
    }
}

/// This computer.
#[derive(Default)]
pub struct Local;

impl Hands for Local {
    fn archive(&self, provider: Provider, id: &str, archived: bool) -> Result<(), String> {
        // Claude Desktop's is the one app archive known; another CLI's session is put away here only.
        if provider != Provider::CLAUDE {
            return Ok(());
        }
        let app = ClaudeDesktop::in_config(&nova_paths::xdg::config_home());
        app.set_archived(id, archived).map(drop).map_err(|e| e.to_string())
    }
}
