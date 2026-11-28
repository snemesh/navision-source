// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agents' service and the agent's own desk: `nova-agentd` restarted
//! (the reply comes once the new service answers), «Стол агента» opened,
//! closed or looked at, the user's own desktop lent to an agent (by the
//! time it gets here the user has allowed it, `crate::agent::ask`).

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{DeskAction, DeskInfo, Message, Request};

/// What the agents' requests need of the compositor.
pub(crate) trait AgentService {
    /// Restart `nova-agentd`; the reply comes with `NovaState::ipc_reply`,
    /// maybe before this returns (a restart that cannot start).
    fn restart_agents(&mut self, asker: Asker);
    fn agent_desk(&mut self, action: DeskAction, width: Option<u32>, height: Option<u32>) -> Result<DeskInfo, String>;
}

pub(crate) struct Agents;

impl<S: AgentService> Handler<S> for Agents {
    fn name(&self) -> &'static str {
        "agents"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::RestartAgents | Request::AgentDesk { .. } | Request::UserDesk { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match req {
            Request::RestartAgents => {
                state.restart_agents(asker);
                Answer::Later
            }
            Request::AgentDesk { action, width, height } => Answer::of(state.agent_desk(action, width, height).map(Message::AgentDesk)),
            Request::UserDesk { why, .. } => {
                tracing::info!(client = asker.id, door = ?asker.door, why, "agents: the user's own desktop is lent to an agent");
                Answer::Now(Message::Ok)
            }
            _ => Answer::error("not a request about agents"),
        }
    }
}

impl AgentService for NovaState {
    fn restart_agents(&mut self, asker: Asker) {
        self.agents_restart_request(asker.id);
    }

    fn agent_desk(&mut self, action: DeskAction, width: Option<u32>, height: Option<u32>) -> Result<DeskInfo, String> {
        NovaState::agent_desk(self, action, width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    #[derive(Default)]
    struct Fake {
        restarts: usize,
    }

    impl AgentService for Fake {
        fn restart_agents(&mut self, _: Asker) {
            self.restarts += 1;
        }
        fn agent_desk(&mut self, _: DeskAction, _: Option<u32>, _: Option<u32>) -> Result<DeskInfo, String> {
            Err("no desk".into())
        }
    }

    #[test]
    fn a_restart_answers_once_the_service_does() {
        let (mut fake, asker) = (Fake::default(), Asker { id: 1, door: Door::Own });
        assert_eq!(Agents.handle(&mut fake, asker, Request::RestartAgents), Answer::Later);
        assert_eq!(fake.restarts, 1);
        assert_eq!(Agents.handle(&mut fake, asker, Request::AgentDesk { action: DeskAction::Status, width: None, height: None }), Answer::error("no desk"));
        assert_eq!(Agents.handle(&mut fake, asker, Request::UserDesk { why: "a".into(), lent: false }), Answer::Now(Message::Ok), "allowed by the time it is handled");
    }
}
