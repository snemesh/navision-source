// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-mcp`: NovaOS's desktop as tools for AI agents, over MCP. See the
//! library ([`nova_mcp`]); `nova-mcp --describe` prints a line per tool.

fn main() {
    nova_panic::install_default();
    // A catalog for a CLI that would carry every tool whole (nova_agent::tool_catalog).
    nova_mcp::main("nova-mcp", nova_mcp::tools::Registry::nova().catalog(nova_agent::tool_catalog::wanted()));
}
