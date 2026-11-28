// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить навсегда»: a chat or task erased for good
//! ([`Request::Delete`], `nova-agentd`'s `hub/erase`) and what became of
//! what it left — the conversation, its files and the CLI's own session
//! the Помощник started go; a worktree and a branch `nova/sNNN` go by the
//! rules of «Освободить место» ([`crate::reclaim`]): one that holds work
//! found nowhere else stays, and [`Erased::kept`] says why.
//!
//! [`Request::Delete`]: crate::wire::Request::Delete

use crate::reclaim::Spared;
use serde::{Deserialize, Serialize};

/// The answer to [`crate::wire::Request::Delete`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Erased {
    pub id: u64,
    /// Its name as it was, for the note that says it is gone.
    pub title: String,
    /// What went: the session's own files, the CLI's session, the
    /// worktree's folder, the branch (`repo#branch`).
    pub removed: Vec<String>,
    /// What stays, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Spared>,
    /// What the erasing freed, in bytes.
    pub freed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reclaim::Kind;

    #[test]
    fn an_answer_reads_back_and_a_bare_one_is_whole() {
        let e = Erased {
            id: 7,
            title: "Логи".into(),
            removed: vec!["/s/7.jsonl".into()],
            kept: vec![Spared { kind: Kind::Worktree, path: "/r/.nova/worktrees/s7".into(), branch: Some("nova/s7".into()), why: "1 коммит есть только здесь".into() }],
            freed: 42,
        };
        let back: Erased = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        assert_eq!(serde_json::from_str::<Erased>(r#"{"id":3}"#).unwrap(), Erased { id: 3, ..Erased::default() });
    }
}
