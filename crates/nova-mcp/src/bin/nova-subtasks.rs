// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-subtasks`: a task's tools over MCP to start subtasks under itself
//! in nova-agentd and look after them ([`nova_mcp::tools::subtasks`]).
//! nova-agentd gives it to a task's agent that may start them, with the
//! tasks' door (`NOVA_TASK_SOCKET`) and the task's id (`NOVA_TASK_ID`).

fn main() {
    nova_panic::install_default();
    nova_mcp::main("nova-subtasks", nova_mcp::tools::Registry::subtasks());
}
