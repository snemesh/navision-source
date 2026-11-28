// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! History page navigation without overwriting unsaved settings drafts.
use nova_agent::dispatcher_settings::{history::Page, project::InstructionChange, Change};

#[derive(Default)]
pub struct History {
    pub role: Option<Page<Change>>,
    pub project: Option<Page<InstructionChange>>,
}

impl History {
    pub fn next_role(&self) -> Option<u64> { self.role.as_ref().and_then(|page| page.next_revision) }
    pub fn next_project(&self) -> Option<u64> { self.project.as_ref().and_then(|page| page.next_revision) }
}
