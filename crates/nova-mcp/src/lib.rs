// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS as tools for AI agents, over MCP (JSON-RPC 2.0 on stdin/stdout).
//! MCP servers are built from it:
//!
//! - `nova-mcp` — the desktop: nova-agentd gives it to every Claude Code
//!   and Codex session of System Brain, and `scripts/install-mcp` to the
//!   user's own Claude Code and Codex. Desktop tools go through the
//!   compositor's control socket (`nova_ipc`); projects and system state
//!   are read here.
//! - `nova-system` — the dispatcher's `nova`: system and project summaries and
//!   the user's desktop (eyes, windows, programs, hands), under the same name.
//! - `nova-dispatch` — the dispatcher's tools ([`tools::dispatch`]): start
//!   background tasks in nova-agentd, see how they go, answer them.
//!
//! They print a line per tool with `--describe` instead of serving.
//!
//! - [`rpc`]: the server loop — requests in, tool calls in parallel,
//!   replies out through one writer.
//! - [`tools`]: the [`tools::ToolSet`]s and their [`tools::Registry`].
//! - [`host`]: how tools reach this desktop.
//! - [`mod@line`]: request lines, read with a limit.

pub mod host;
pub mod process;
pub mod line;
pub mod rpc;
pub mod tools;
mod words;

use std::io;

/// Serve `registry` on stdin/stdout, or describe it (`--describe`); the
/// `main` of both servers. `name`: the program, for its errors.
pub fn main(name: &str, registry: tools::Registry) {
    // Speak as Помощник does: the marks its dispatcher's tools name are the service's.
    nova_agent::roles::RoleModels::read(&nova_agent::roles::settings_path()).speak();
    match std::env::args().nth(1).as_deref() {
        Some("--describe") => println!("{}", registry.describe()),
        Some(other) => {
            eprintln!("{name}: unknown argument {other}; run without arguments to serve MCP on stdin/stdout, or --describe");
            std::process::exit(2);
        }
        None => rpc::serve(registry, io::stdin().lock(), io::stdout(), Some(rpc::EXIT_WAIT)),
    }
}
