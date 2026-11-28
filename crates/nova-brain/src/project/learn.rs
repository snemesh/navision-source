// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Projects the window learns while it is open: a session names a project
//! the window has not listed — one made after it opened, by `nova-ctl
//! project create` (an agent's test), another window or the dispatcher —
//! and the service is asked for the list once for it.
//!
//! 2026-11-14: task 370's test made the project «s370 тест неуслышанного»
//! with `nova-ctl`; the window had read the projects when it opened, did
//! not know that one, and its dispatcher stood at the top of the sidebar as
//! a second «Диспетчер» beside the system's, as if it were no project's
//! (`tree/list.rs`: a project's dispatcher whose group is unknown stands at
//! the top).

use super::Ask;
use crate::BrainApp;

impl BrainApp {
    /// The list of sessions is new: a project it names that the window has
    /// not listed is asked for, once per project (a session may name one
    /// deleted since: it is not asked for at every list).
    pub(crate) fn learn_projects(&mut self) {
        let unknown = |id: &String| self.projects.known.get(id).is_none() && !self.projects.asked_for.contains(id);
        let new: Vec<String> = self.sessions.iter().filter_map(|s| s.project.clone()).filter(unknown).collect();
        if new.is_empty() {
            return;
        }
        self.projects.asked_for.extend(new);
        if !self.projects.listing {
            self.projects.listing = true;
            self.ask_projects(Ask::List);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::io::Res;
    use crate::{Autonomy, Provider, Role, SessionInfo, State};

    fn dispatcher(id: u64, project: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id, provider: Provider::CLAUDE, cwd: "/srv/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(),
            state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Dispatcher, parent: None, voice_of: None, project: Some(project.into()),
            rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn a_project_made_while_the_window_is_open_is_asked_for_once() {
        let mut a = crate::tests::app();
        a.on_res(Res::Sessions(vec![dispatcher(5, "pnew")], Vec::new()));
        assert!(a.projects.listing && a.projects.asked_for.contains("pnew"), "its dispatcher names a project the window has not listed");
        // The list came without it (deleted since): not asked for again.
        a.projects.listing = false;
        a.on_res(Res::Sessions(vec![dispatcher(5, "pnew")], Vec::new()));
        assert!(!a.projects.listing, "asked once, not at every list");
        a.projects.know(vec![nova_agent::projects::Project { id: "pknown".into(), ..Default::default() }]);
        a.on_res(Res::Sessions(vec![dispatcher(6, "pknown")], Vec::new()));
        assert!(!a.projects.listing, "a project the window knows is not asked for");
    }
}
