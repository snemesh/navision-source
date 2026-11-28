// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Статус проекта» of a project's menu: its dispatcher shown — made on
//! first use, as «Диспетчер проекта» does — and asked at once, in the
//! user's name, for a brief of every task of the project
//! ([`crate::words::status::ask`], the request's only words). The
//! dispatcher answers from its `project_status` tool (`nova-mcp`), which
//! nova-agentd fills from git and GitHub on a thread of its own; the window
//! only sends a message, as the user's Enter would.

use crate::{io::Req, BrainApp};

impl BrainApp {
    /// «Статус проекта» of project `id`.
    pub fn project_status(&mut self, id: &str) {
        self.projects.status_for = Some(id.to_string());
        self.show_project_dispatcher(id, true);
    }

    /// Show and ask only the dispatcher for the pending status request.
    pub(super) fn project_status_found(&mut self, project: &str, dispatcher: Option<u64>) {
        if self.projects.status_for.as_deref() != Some(project) {
            return;
        }
        self.projects.status_for = None;
        let Some(d) = dispatcher else { return };
        self.project_dispatcher_found(d);
        self.scroll.stick = true;
        let follow = self.follow_in(d, false);
        let text = crate::words::status::ask().to_string();
        self.ask(Req::Say { id: d, text, attachments: Vec::new(), follow, aside: None, look: None });
    }
}
