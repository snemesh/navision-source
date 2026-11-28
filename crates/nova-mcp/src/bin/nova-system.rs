// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-system`: the dispatcher's `nova` — the machine's summaries and the
//! user's desktop (eyes, windows, programs, hands), served under the same
//! `nova` MCP name as the task agents' full desktop tools.

fn main() {
    nova_panic::install_default();
    // The dispatcher is the voice of the user's own desktop: it looks at
    // what the user sees and opens things there, never on a testing
    // desktop of its own (the full server's default, `host::Target`).
    nova_mcp::host::set_target(nova_mcp::host::Target::User);
    nova_mcp::main("nova-system", nova_mcp::tools::Registry::system());
}
