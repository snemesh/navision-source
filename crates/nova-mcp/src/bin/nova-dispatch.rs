// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-dispatch`: the tools of System Brain's dispatcher, the voice of
//! NovaOS, over MCP — start background tasks in nova-agentd, see how they
//! go, tell and answer them ([`nova_mcp::tools::dispatch`]). nova-agentd
//! gives it to the dispatcher's agent with the service's socket
//! (`NOVA_AGENT_SOCKET`) and the dispatcher's id (`NOVA_DISPATCHER_ID`).

fn main() {
    nova_panic::install_default();
    nova_mcp::main("nova-dispatch", nova_mcp::tools::Registry::dispatch());
}
