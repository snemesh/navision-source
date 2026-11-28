// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the page asks of the shown chat's running Claude Code about its MCP
//! servers: reconnect one, turn one on or off (Claude Code's own `/mcp`,
//! as its `control_request`s, [`nova_agent::Control::Mcp`]), so the chat
//! gets it without a restart. The outcome comes into the transcript as an
//! [`crate::Event::McpDone`], then the servers' states as an
//! [`crate::Event::Mcp`] ([`BrainApp::kit_states`] reads them; the page
//! reads the outcome in `kit::servers`).

use crate::{BrainApp, Provider};
use nova_agent::{wire::Request, McpAction};

/// What to do with an MCP server of the running chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpControl {
    Reconnect,
    /// On (`true`) or off.
    Turn(bool),
}

impl McpControl {
    fn action(&self) -> McpAction {
        match self {
            McpControl::Reconnect => McpAction::Reconnect,
            McpControl::Turn(true) => McpAction::Enable,
            McpControl::Turn(false) => McpAction::Disable,
        }
    }
}

impl BrainApp {
    /// Ask the shown chat's CLI to do `control` with server `name` (as the
    /// CLI names it: `plugin:engineering:slack`, `claude.ai Gmail`). False
    /// when there is no running Claude Code chat to ask: then what is
    /// turned on or off goes into the CLI's files and works in the next start.
    pub fn mcp_control(&mut self, name: &str, control: McpControl) -> bool {
        let Some(id) = self.current else { return false };
        let running = self
            .sessions
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| s.provider == Provider::CLAUDE && !matches!(s.state, nova_agent::wire::State::Asleep | nova_agent::wire::State::Unknown));
        if !running {
            return false;
        }
        self.ask(crate::io::Req::Plain(Request::Mcp { id, server: name.into(), action: control.action() }));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(a: &mut BrainApp, state: &str) {
        let chat = serde_json::json!({ "id": 7, "provider": Provider::CLAUDE, "cwd": "/srv/none", "title": "чат", "state": state });
        a.sessions = vec![serde_json::from_value(chat).unwrap()];
        a.current = Some(7);
    }

    #[test]
    fn only_a_running_claude_chat_is_asked() {
        let mut a = crate::tests::app();
        a.current = None;
        assert!(!a.mcp_control("slack", McpControl::Reconnect), "no chat");
        chat(&mut a, "asleep");
        assert!(!a.mcp_control("slack", McpControl::Turn(false)), "asleep: not woken for it");
        chat(&mut a, "idle");
        assert!(a.mcp_control("slack", McpControl::Turn(false)));
    }
}
