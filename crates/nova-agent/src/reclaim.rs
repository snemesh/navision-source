// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Освободить место»: what sessions and tasks leave on the disk that can
//! go, as the service finds it ([`crate::wire::Request::Reclaim`],
//! `nova-agentd`'s `hub/reclaim`), and what became of it.
//!
//! A look ([`Request::Reclaim`] with `dry_run`) lists [`Item`]s — each with
//! its size and why it may go — and what was [`Spared`] with why not. Only
//! the items the user chose (by [`Item::id`]) are then removed, each looked
//! at again first: what changed since the look stays.
//!
//! [`Request::Reclaim`]: crate::wire::Request::Reclaim

use serde::{Deserialize, Serialize};

/// What kind of leftover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A worktree `nova/sNNN` of a closed session or task that holds
    /// nothing a removal would lose.
    Worktree,
    /// A branch `nova/…` no worktree has, all of whose commits are on the
    /// server or in the main checkout.
    Branch,
    /// A Cargo `target/` in a worktree no one works in: it is built again.
    Target,
    /// A stopped copy of NovaOS (`scripts/nova-sandbox`), its homes and logs.
    Sandbox,
    /// A kind a newer service knows.
    #[default]
    #[serde(other)]
    Other,
}

/// Something that can go.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// What the removal names it by: kind and place, the same from one
    /// look to the next.
    pub id: String,
    pub kind: Kind,
    /// Its folder; a branch's repository.
    pub path: String,
    /// A worktree's or branch's branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// On the disk (a branch: 0, its commits are the repository's).
    pub bytes: u64,
    /// Why it may go, in the user's language.
    pub why: String,
}

/// Something looked at and left, and why.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spared {
    pub kind: Kind,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub why: String,
}

/// The answer to a look or a removal.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// What can go (after a removal: what is still there), the biggest first.
    pub found: Vec<Item>,
    pub spared: Vec<Spared>,
    /// The ids removed now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// What the removal freed, in bytes.
    pub freed: u64,
    /// Ids chosen and not removed, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<(String, String)>,
}

impl Report {
    /// What all that was found takes.
    pub fn bytes(&self) -> u64 {
        self.found.iter().map(|i| i.bytes).sum()
    }
}

/// The id of an item: its kind, place and branch.
pub fn id(kind: Kind, path: &str, branch: Option<&str>) -> String {
    let kind = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    match branch {
        Some(b) => format!("{kind}:{path}#{b}"),
        None => format!("{kind}:{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_reads_back_and_a_newer_kind_is_other() {
        let item = Item { id: id(Kind::Branch, "/r", Some("nova/s3")), kind: Kind::Branch, path: "/r".into(), branch: Some("nova/s3".into()), bytes: 0, why: "на сервере".into() };
        assert_eq!(item.id, "branch:/r#nova/s3");
        let report = Report { found: vec![item], freed: 5, failed: vec![("target:/x".into(), "нет".into())], ..Default::default() };
        let line = serde_json::to_string(&report).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&line).unwrap(), report);
        let newer: Item = serde_json::from_str(r#"{"id":"cache:/c","kind":"cache","path":"/c","bytes":7,"why":"","colour":"red"}"#).unwrap();
        assert_eq!((newer.kind, newer.bytes), (Kind::Other, 7));
        assert_eq!(id(Kind::Target, "/r/.nova/worktrees/s1/target", None), "target:/r/.nova/worktrees/s1/target");
    }
}
