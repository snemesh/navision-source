// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The person's edit of the Dispatcher's built-in text (Settings → Диспетчер → «Встроенные»). The service
//! still builds that text from its code at every start (`nova-agentd`'s `dispatcher`), so tests, evals and a
//! reset always have the build's own; the edit lies over it as replacements of whole sentences, each tied to the
//! sentences around it. When a newer build rewrote a sentence the person edited, that edit stays unapplied
//! (the build's text stands there) and Settings asks the person; everything else of the build passes through.
use crate::diff::{ops, Op};
use serde::{Deserialize, Serialize};

/// The built-in text of the Dispatcher the person edits: its sentences differ when its autopilot is on
/// ([`crate::autopilot`]) and when it has hands («Без вопросов» with full access).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Variant {
    pub autopilot: bool,
    pub hands: bool,
}

/// The person's edits of a scope's built-in text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Wording {
    /// The built-in text the edits were last saved on, in variant `seen`: Settings shows from it what a newer
    /// build changed. Never compared when the edits are laid over a text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base: String,
    pub seen: Variant,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
}

/// One place of the text: the sentences that stood there and what stands there now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Edit {
    /// The sentences replaced, in order; empty: `now` goes in between `before` and `after`.
    pub was: Vec<String>,
    /// What stands there instead, a sentence (or a few) a line; empty: the sentences are taken out.
    pub now: Vec<String>,
    /// The sentences around the place in the text it was made on (`None`: its start or end): where it goes.
    pub before: Option<String>,
    pub after: Option<String>,
    /// The variant it was made in: missing from another one is no change of the build.
    pub variant: Variant,
}

/// What the Dispatcher's line about the machine starts with: the service fills it in, it is not an edit's.
pub const MACHINE: &str = "This machine:";

/// A text as its sentences, each with the gap before it (the first one's is empty), put back together exactly.
struct Doc {
    lead: String,
    items: Vec<(String, String)>,
    tail: String,
}

/// The sentences of `text`: a sentence ends at `.`, `!` or `?` followed by spaces and a capital letter or an opening
/// quote, and at every line break. Quotes and lists inside a sentence («стоп», «хватит») keep it whole.
pub fn sentences(text: &str) -> Vec<String> { doc(text).parts() }

fn doc(text: &str) -> Doc {
    let trimmed = text.trim_start();
    let lead = text[..text.len() - trimmed.len()].to_string();
    let body = trimmed.trim_end();
    let tail = trimmed[body.len()..].to_string();
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    let (mut items, mut gap, mut start, mut i) = (Vec::new(), String::new(), 0, 0);
    while i < chars.len() {
        let (at, ch) = chars[i];
        if !ch.is_whitespace() { i += 1; continue; }
        let mut j = i;
        while j < chars.len() && chars[j].1.is_whitespace() { j += 1; }
        let space = &body[at..chars.get(j).map_or(body.len(), |c| c.0)];
        let ends = i > 0 && matches!(chars[i - 1].1, '.' | '!' | '?')
            && chars.get(j).is_some_and(|(_, next)| next.is_uppercase() || matches!(next, '«' | '(' | '[' | '"'));
        if j < chars.len() && (ends || space.contains('\n')) {
            items.push((std::mem::replace(&mut gap, space.to_string()), body[start..at].to_string()));
            start = chars[j].0;
        }
        i = j;
    }
    if !body.is_empty() { items.push((gap, body[start..].to_string())); }
    Doc { lead, items, tail }
}

impl Doc {
    fn parts(&self) -> Vec<String> { self.items.iter().map(|(_, p)| p.clone()).collect() }

    fn text(&self) -> String {
        let mut out = self.lead.clone();
        for (gap, part) in &self.items { out.push_str(gap); out.push_str(part); }
        out.push_str(&self.tail);
        out
    }

    /// Puts `now` in place of `n` sentences from `p`: the first takes the gap of the first replaced (a space when
    /// none was replaced), the others a space; the sentence after the place keeps its own gap.
    fn replace(&mut self, p: usize, n: usize, now: &[String]) {
        let gap = if n > 0 { self.items[p].0.clone() } else if p == 0 { String::new() } else { " ".into() };
        let new: Vec<(String, String)> = now.iter().enumerate()
            .map(|(k, s)| (if k == 0 { gap.clone() } else { " ".into() }, s.clone())).collect();
        let inserted = new.len();
        self.items.splice(p..p + n, new);
        // At the very start the first sentence has no gap, and the one it pushed on gets a space.
        if p == 0 {
            if let Some(first) = self.items.first_mut() { first.0.clear(); }
            if inserted > 0 && n == 0 {
                if let Some(next) = self.items.get_mut(inserted) { if next.0.is_empty() { next.0 = " ".into(); } }
            }
        }
    }
}

/// Where `edit` goes in `parts`: with both its neighbours, else with the one that is found there alone, else
/// (for sentences it replaces) where those sentences are found once.
fn place(parts: &[String], edit: &Edit) -> Option<usize> {
    let n = edit.was.len();
    let fits = |p: usize| p + n <= parts.len() && parts[p..p + n] == edit.was[..];
    let before = |p: usize| match &edit.before { None => p == 0, Some(b) => p > 0 && &parts[p - 1] == b };
    let after = |p: usize| match &edit.after { None => p + n == parts.len(), Some(a) => parts.get(p + n) == Some(a) };
    let all: Vec<usize> = (0..=parts.len()).filter(|p| fits(*p)).collect();
    if let Some(p) = all.iter().find(|p| before(**p) && after(**p)) { return Some(*p); }
    let one: Vec<usize> = all.iter().copied().filter(|p| before(*p) || after(*p)).collect();
    if one.len() == 1 && (n > 0 || edit.before.is_some() && edit.after.is_some()) { return Some(one[0]); }
    (n > 0 && all.len() == 1).then(|| all[0])
}

impl Wording {
    pub fn is_empty(&self) -> bool { self.edits.is_empty() }

    /// `text` with the edits laid over it, and the indexes of the edits whose place it no longer has.
    pub fn apply(&self, text: &str) -> (String, Vec<usize>) {
        let mut doc = doc(text);
        let mut missed = Vec::new();
        for (i, edit) in self.edits.iter().enumerate() {
            match place(&doc.parts(), edit) {
                Some(p) => doc.replace(p, edit.was.len(), &edit.now),
                None => missed.push(i),
            }
        }
        if self.edits.is_empty() { return (text.to_string(), missed); }
        (doc.text(), missed)
    }

    /// The edits that turn `base` into `edited` (one sentence a line, as [`lines`] shows it), made in `variant`;
    /// an edit already saved keeps the variant it was made in.
    pub fn between(base: &str, edited: &str, variant: Variant, saved: &[Edit]) -> Vec<Edit> {
        let a = sentences(base);
        let b: Vec<String> = edited.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
        let (a_ref, b_ref): (Vec<&str>, Vec<&str>) = (a.iter().map(String::as_str).collect(), b.iter().map(String::as_str).collect());
        let mut edits = Vec::new();
        let (mut at, mut open): (usize, Option<(usize, Edit)>) = (0, None);
        let close = |open: &mut Option<(usize, Edit)>, edits: &mut Vec<Edit>| {
            let Some((start, edit)) = open.take() else { return };
            // Sentences rewritten one for one are an edit each: a newer build that rewrites one of them leaves the others.
            let pieces: Vec<(usize, Edit)> = if edit.was.len() > 1 && edit.was.len() == edit.now.len() {
                edit.was.iter().zip(&edit.now).enumerate()
                    .map(|(k, (w, n))| (start + k, Edit { was: vec![w.clone()], now: vec![n.clone()], ..Default::default() })).collect()
            } else { vec![(start, edit)] };
            for (from, mut piece) in pieces {
                piece.before = from.checked_sub(1).map(|i| a[i].clone());
                piece.after = a.get(from + piece.was.len()).cloned();
                piece.variant = saved.iter().find(|s| s.was == piece.was && s.now == piece.now).map_or(variant, |s| s.variant);
                edits.push(piece);
            }
        };
        for (op, line) in ops(&a_ref, &b_ref) {
            match op {
                Op::Same => { close(&mut open, &mut edits); at += 1; }
                Op::Del => { open.get_or_insert_with(|| (at, Edit::default())).1.was.push(line.into()); at += 1; }
                Op::Ins => open.get_or_insert_with(|| (at, Edit::default())).1.now.push(line.into()),
            }
        }
        close(&mut open, &mut edits);
        edits
    }

    /// Where a missed edit's place is in `text` now, found by its neighbours: the edit made anew there, or `None`
    /// when its neighbours are gone too (then the person puts it in by hand).
    pub fn relocate(text: &str, edit: &Edit) -> Option<Edit> {
        let parts = sentences(text);
        let find = |s: &Option<String>| s.as_ref().map(|s| parts.iter().position(|p| p == s));
        let start = match find(&edit.before) { None => 0, Some(Some(i)) => i + 1, Some(None) => return None };
        let end = match find(&edit.after) { None => parts.len(), Some(Some(i)) => i, Some(None) => return None };
        (start <= end).then(|| Edit { was: parts[start..end].to_vec(), ..edit.clone() })
    }

    /// Whether an edit touches the line the service fills in about the machine (an unchanged line is no edit's).
    pub fn touches_machine(&self) -> bool {
        self.edits.iter().any(|e| e.was.iter().chain(&e.now).any(|s| s.starts_with(MACHINE)))
    }
}

/// `text` as Settings shows it for reading and editing: a sentence a line, a blank line where it has a paragraph.
pub fn lines(text: &str) -> String {
    let mut out = String::new();
    for (gap, part) in doc(text).items {
        if !out.is_empty() { out.push_str(if gap.contains("\n\n") { "\n\n" } else { "\n" }); }
        out.push_str(&part);
    }
    out
}

#[cfg(test)]
mod tests;
