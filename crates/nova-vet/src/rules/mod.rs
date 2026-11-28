// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The static rules: what a package's files say they will do, read without
//! running anything — downloads run at once, decoded payloads, the network
//! and secrets sent out ([`exec`]); keys, the agents' settings, what starts
//! by itself, root, writes outside, destruction, protections off
//! ([`system`]); obfuscation and secrets in the files ([`hidden`]); whole
//! files nobody can read ([`files`]); hooks, MCP servers and tools the
//! manifests and a skill's header ask for ([`manifest`]).

mod exec;
mod files;
mod hidden;
mod manifest;
mod system;

use crate::scan::{Rule, Table};
use crate::{Checker, Finding, Package};
use std::sync::OnceLock;

/// The tables, compiled once per process.
fn tables() -> &'static [Table; 3] {
    static TABLES: OnceLock<[Table; 3]> = OnceLock::new();
    TABLES.get_or_init(|| [Table::softened(&exec::RULES), Table::softened(&system::RULES), Table::softened(&hidden::RULES)])
}

/// Every line rule, for the list of what is checked.
pub fn ids() -> Vec<&'static str> {
    tables().iter().flat_map(|t| t.rules()).map(|r: &Rule| r.id).collect()
}

/// The static rules as a [`Checker`].
pub struct Rules;

impl Checker for Rules {
    fn name(&self) -> &'static str {
        "rules"
    }

    fn check(&self, package: &Package) -> Result<Vec<Finding>, String> {
        let entries = crate::files::walk(&package.root).map_err(|e| crate::words::unreadable(&e.to_string()))?;
        Ok(over(package, &entries))
    }
}

/// What the static rules find in `entries` of `package`.
pub(crate) fn over(package: &Package, entries: &[crate::files::Entry]) -> Vec<Finding> {
    let mut out: Vec<Finding> = tables().iter().flat_map(|t| t.scan(entries)).collect();
    out.extend(files::findings(package, entries));
    out.extend(manifest::findings(entries));
    out
}

#[cfg(test)]
mod tests;
