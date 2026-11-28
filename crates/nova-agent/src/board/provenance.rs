// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A board's editable texts may have different authors. Store only the origin for each edited field
//! and the profile a goal and judgment returned from, so replacing a title never changes who can read a criterion.

use super::{Author, Item};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Writers {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Author>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<Author>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_when: Option<Author>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owns: Option<Author>,
}

impl Writers {
    pub(super) fn empty(&self) -> bool {
        self.title.is_none() && self.goal.is_none() && self.done_when.is_none() && self.owns.is_none()
    }
}

pub struct Visible {
    pub title: bool,
    pub goal: bool,
    pub done_when: bool,
    pub owns: bool,
    pub judgment: bool,
}

impl Item {
    pub fn visible(&self, user: bool, reads: impl Fn(&Author) -> bool) -> Visible {
        let authored = |writer: &Option<Author>| reads(writer.as_ref().unwrap_or(&self.author));
        let returned = self.session.is_some() && self.end.is_some();
        let from_ledger = self.returned_by.as_ref().map_or(user, &reads);
        let goal = |writer: &Option<Author>| {
            if returned && writer.is_none() { from_ledger } else { authored(writer) }
        };
        Visible { title: authored(&self.writers.title), goal: goal(&self.writers.goal),
            done_when: goal(&self.writers.done_when), owns: authored(&self.writers.owns), judgment: from_ledger }
    }
}
