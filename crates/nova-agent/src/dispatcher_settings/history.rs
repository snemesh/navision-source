// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Audit pages bounded by the caller's byte budget, with an explicit revision cursor.
use serde::{Deserialize, Serialize};

/// The newest changes a scope's audit keeps (#1722): each holds the whole text before and after, and the
/// file is read whole on every start of a project's agent, so an unbounded audit grew that read without
/// end. A hundred edits of the rules is months of the person's work; what goes is counted ([`keep`]).
pub const KEPT: usize = 100;

/// Bound `items` to the newest [`KEPT`], adding what went to `dropped`.
pub fn keep<T>(items: &mut Vec<T>, dropped: &mut u64) {
    let over = items.len().saturating_sub(KEPT);
    if over > 0 {
        items.drain(..over);
        *dropped = dropped.saturating_add(over as u64);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_revision: Option<u64>,
}

/// `budget` is encoded JSON bytes, not an arbitrary number of changes. A single
/// change too large for that budget is an error: audit is never silently dropped.
pub fn page<T: Serialize + Clone>(items: &[T], after: u64, revision: impl Fn(&T) -> u64, budget: usize) -> Result<Page<T>, String> {
    let mut out = Page { items: Vec::new(), next_revision: None };
    let empty = serde_json::to_vec(&out).map_err(|e| e.to_string())?.len();
    if empty > budget { return Err("Размер страницы меньше служебных данных. Увеличьте max_bytes.".into()); }
    let mut bytes = empty;
    for item in items.iter().filter(|item| revision(item) > after) {
        let size = serde_json::to_vec(item).map_err(|e| e.to_string())?.len();
        // Cursor decimal digits replace `null`; charge their exact extra size.
        let cursor = revision(item).to_string().len().saturating_sub(4);
        let needed = bytes.saturating_add(size).saturating_add(usize::from(!out.items.is_empty()));
        if needed.saturating_add(cursor) > budget {
            let Some(last) = out.items.last() else {
                return Err("Одна запись истории не помещается в страницу. Увеличьте max_bytes в пределах протокола.".into());
            };
            out.next_revision = Some(revision(last));
            return Ok(out);
        }
        bytes = needed;
        out.items.push(item.clone());
    }
    Ok(out)
}
