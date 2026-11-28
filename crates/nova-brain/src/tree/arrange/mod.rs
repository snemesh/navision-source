// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the user arranged the sidebar's groups: their own order, set by
//! dragging a head or «Переместить выше / ниже», and the groups hidden
//! from the list ([`Arrange`]). A group is named by its head's key
//! ([`super::Group::key`]), as its fold is: two groups of one title are two (#1133).
//! Until the user moves one, the groups keep the grouping's order (the
//! latest chat first, «Система» last); once moved, the order is theirs,
//! and a group it does not name yet (a new project) stands first, where it
//! is seen. Archived (hidden) groups go under a folded «Архив · N» at the
//! end ([`Side::Hidden`]): their heads alone, to show them again. A search
//! shows everything it finds, hidden or not: the caller applies this only
//! without a query. Where it is kept is [`store`].
//!
//! A file an older window kept names groups by title. Such a word still
//! names the group of that title ([`names`]) — groups of none but history
//! come after the list, so it is not turned into a key when the window
//! opens — and becomes the key of the one group that has it when the user
//! next moves, hides or shows a group, every group known then
//! ([`Arrange::rekey`]). The file is written only on such a change.

pub mod store;

use super::{GroupId, Side, SideRow};
use serde_json::{json, Value};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arrange {
    /// The groups in the user's order, by key (or an older window's
    /// title, [`names`]); empty: the grouping's.
    pub order: Vec<String>,
    /// The hidden groups, as `order` names them.
    pub hidden: Vec<String>,
}

/// A group's lines: its head and what follows it up to the next head.
struct Block {
    head: GroupId,
    lines: Vec<Side>,
}

/// Whether `word` of the file names a key ([`super::Group::key`]) and not
/// an older window's title: a project's, a folder's or «Система». A day's
/// key is its title.
fn keyed(word: &str) -> bool {
    word.starts_with("project:") || word.starts_with("folder:") || word == "system"
}

/// Whether `word` of the file names `group`: its key, or its title as an
/// older window kept it.
pub fn names(word: &str, group: &GroupId) -> bool {
    word == group.key || (!keyed(word) && word == group.title)
}

impl Arrange {
    /// As kept in its file: `{"order": [...], "hidden": [...]}`; what is
    /// missing or not a list of words is empty, other keys are left alone.
    pub fn from_json(v: &Value) -> Self {
        let words = |key: &str| v.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default();
        Self { order: words("order"), hidden: words("hidden") }
    }

    pub fn to_json(&self) -> Value {
        json!({ "order": self.order, "hidden": self.hidden })
    }

    /// An older window's titles become the keys of `all` (every group): a
    /// title one group has is its key; one of several or of none stays.
    fn rekey(&mut self, all: &[GroupId]) {
        let key = |word: &mut String| {
            if keyed(word) {
                return;
            }
            let mut of = all.iter().filter(|g| g.title == *word);
            if let (Some(one), None) = (of.next(), of.next()) {
                *word = one.key.clone();
            }
        };
        self.order.iter_mut().for_each(key);
        self.hidden.iter_mut().for_each(key);
        let mut seen = std::collections::HashSet::new();
        self.order.retain(|w| seen.insert(w.clone()));
        let mut seen = std::collections::HashSet::new();
        self.hidden.retain(|w| seen.insert(w.clone()));
    }

    pub fn is_hidden(&self, group: &GroupId) -> bool {
        self.hidden.iter().any(|h| names(h, group))
    }

    /// Where the user's order puts `group`: 0 when it does not name it.
    fn rank(&self, group: &GroupId) -> usize {
        self.order.iter().position(|w| names(w, group)).map_or(0, |at| at + 1)
    }

    /// `lines` in the user's order, the hidden groups under «Архив»
    /// (`open`: with their heads shown). `waiting` tells whether a row's
    /// session waits for the user: «Архив» then says so.
    pub fn apply(&self, lines: Vec<Side>, open: bool, waiting: impl Fn(SideRow) -> bool) -> Vec<Side> {
        if self.order.is_empty() && self.hidden.is_empty() {
            return lines;
        }
        let (mut out, blocks) = split(lines);
        let (hidden, mut shown): (Vec<_>, Vec<_>) = blocks.into_iter().partition(|(_, b)| self.is_hidden(&b.head));
        // Stable: groups the order does not name keep their places, first.
        shown.sort_by_key(|(_, b)| self.rank(&b.head));
        for (head, b) in shown {
            out.push(Side::Head(head));
            out.extend(b.lines);
        }
        if !hidden.is_empty() {
            let waits = hidden.iter().flat_map(|(_, b)| &b.lines).any(|l| matches!(l, Side::Row(r) if waiting(*r)));
            out.push(Side::Hidden { count: hidden.len(), open, waiting: waits });
            if open {
                out.extend(hidden.into_iter().map(|(head, _)| Side::HiddenHead(head)));
            }
        }
        out
    }

    /// `all` (every group, hidden too, in the grouping's order) in the
    /// user's order: hidden groups keep their places among the rest.
    pub fn ranked(&self, all: &[GroupId]) -> Vec<GroupId> {
        let mut out = all.to_vec();
        // Stable: groups the order does not name keep their places, first.
        out.sort_by_key(|g| self.rank(g));
        out
    }

    /// Move the group of key `key` before the group of key `before` (none:
    /// to the end); `all` as for [`Self::ranked`]. A hidden group keeps its
    /// place, so «Вернуть» brings it back where it was. From then on the
    /// order is the user's.
    pub fn move_before(&mut self, key: &str, before: Option<&str>, all: &[GroupId]) {
        if before == Some(key) {
            return;
        }
        self.rekey(all);
        let mut order: Vec<String> = self.ranked(all).into_iter().map(|g| g.key).filter(|k| k != key).collect();
        let at = before.and_then(|b| order.iter().position(|k| k == b)).unwrap_or(order.len());
        order.insert(at, key.to_string());
        // Groups with no chat now stay in it, after the rest.
        for w in &self.order {
            if !order.contains(w) && !all.iter().any(|g| names(w, g)) {
                order.push(w.clone());
            }
        }
        self.order = order;
    }

    /// The keys of the groups shown, in the user's order.
    fn shown(&self, all: &[GroupId]) -> Vec<String> {
        self.ranked(all).into_iter().filter(|g| !self.is_hidden(g)).map(|g| g.key).collect()
    }

    /// «Переместить выше» (`up`) or «ниже»: one place among the groups
    /// shown, `all` as for [`Self::ranked`].
    pub fn step(&mut self, key: &str, up: bool, all: &[GroupId]) {
        let shown = self.shown(all);
        let Some(at) = shown.iter().position(|k| k == key) else { return };
        let before = match (up, at) {
            (true, 0) => return,
            (true, at) => shown.get(at - 1).map(String::as_str),
            (false, at) if at + 1 >= shown.len() => return,
            (false, at) => shown.get(at + 2).map(String::as_str),
        };
        self.move_before(key, before, all);
    }

    /// Whether the group of key `key` can go up (`up`) or down a place
    /// among the groups shown: the menu leaves out what would do nothing.
    pub fn can_step(&self, key: &str, up: bool, all: &[GroupId]) -> bool {
        let shown = self.shown(all);
        match shown.iter().position(|k| k == key) {
            Some(at) if up => at > 0,
            Some(at) => at + 1 < shown.len(),
            None => false,
        }
    }

    /// Hide the group of key `key`, or show it again (`hide` false); `all`
    /// as for [`Self::ranked`].
    pub fn hide(&mut self, key: &str, hide: bool, all: &[GroupId]) {
        self.rekey(all);
        let group = all.iter().find(|g| g.key == key).cloned().unwrap_or_else(|| GroupId { key: key.into(), title: String::new() });
        self.hidden.retain(|h| !names(h, &group));
        if hide {
            self.hidden.push(key.to_string());
        }
    }
}

/// The groups `lines` shows, in order (not the hidden ones; of the
/// grouping's lines, before [`Arrange::apply`]: every group).
pub fn shown_groups(lines: &[Side]) -> Vec<GroupId> {
    lines.iter().filter_map(|l| if let Side::Head(h) = l { Some(h.id()) } else { None }).collect()
}

/// `lines` as what comes before the first head (the dispatcher and its
/// tasks) and the groups, each with its head's id.
fn split(lines: Vec<Side>) -> (Vec<Side>, Vec<(super::Group, Block)>) {
    let mut lead = Vec::new();
    let mut blocks: Vec<(super::Group, Block)> = Vec::new();
    for line in lines {
        match (line, blocks.last_mut()) {
            (Side::Head(head), _) => {
                let id = head.id();
                blocks.push((head, Block { head: id, lines: Vec::new() }));
            }
            (line, Some((_, b))) => b.lines.push(line),
            (line, None) => lead.push(line),
        }
    }
    (lead, blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Group;

    fn head(title: &str) -> Side {
        Side::Head(Group { title: title.into(), detail: String::new(), project: None, remote: false })
    }

    fn row(index: usize) -> Side {
        Side::Row(SideRow { index, task: false })
    }

    fn ids(titles: &[&str]) -> Vec<GroupId> {
        titles.iter().map(|t| GroupId { key: t.to_string(), title: t.to_string() }).collect()
    }

    fn lines() -> Vec<Side> {
        vec![row(0), head("NovaOS"), row(1), row(2), head("site"), row(3), head("Система"), row(4)]
    }

    fn titles(lines: &[Side]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Side::Head(h) => h.title.clone(),
                Side::HiddenHead(h) => format!("({})", h.title),
                Side::Hidden { count, open, waiting } => format!("Архив {count} {open} {waiting}"),
                Side::Row(r) => r.index.to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn keys(lines: &[Side]) -> Vec<String> {
        shown_groups(lines).into_iter().map(|g| g.key).collect()
    }

    #[test]
    fn untouched_it_keeps_the_grouping_s_order() {
        assert_eq!(Arrange::default().apply(lines(), false, |_| false), lines());
    }

    #[test]
    fn a_moved_group_takes_its_rows_and_new_groups_stand_first() {
        let mut a = Arrange::default();
        let shown = shown_groups(&lines());
        a.move_before("site", Some("NovaOS"), &shown);
        assert_eq!(a.order, ["site", "NovaOS", "Система"]);
        assert_eq!(titles(&a.apply(lines(), false, |_| false)), ["0", "site", "3", "NovaOS", "1", "2", "Система", "4"], "the dispatcher stays first");
        let mut more = lines();
        more.extend([head("web"), row(5)]);
        assert_eq!(titles(&a.apply(more, false, |_| false))[1], "web", "a group the order does not name yet: first");
        a.move_before("site", None, &shown_groups(&a.apply(lines(), false, |_| false)));
        assert_eq!(a.order, ["NovaOS", "Система", "site"], "to the end");
    }

    #[test]
    fn steps_go_one_place_and_stop_at_the_ends() {
        let mut a = Arrange::default();
        let shown = ids(&["NovaOS", "site", "Система"]);
        a.step("Система", true, &shown);
        assert_eq!(a.order, ["NovaOS", "Система", "site"]);
        a.step("NovaOS", false, &ids(&["NovaOS", "Система", "site"]));
        assert_eq!(a.order, ["Система", "NovaOS", "site"]);
        let before = a.clone();
        let order = ids(&["Система", "NovaOS", "site"]);
        a.step("Система", true, &order);
        a.step("site", false, &order);
        assert_eq!(a, before, "nothing above the first, nothing below the last");
    }

    #[test]
    fn hidden_groups_go_under_their_line_and_say_who_waits() {
        let mut a = Arrange::default();
        a.hide("site", true, &shown_groups(&lines()));
        assert_eq!(titles(&a.apply(lines(), false, |_| false)), ["0", "NovaOS", "1", "2", "Система", "4", "Архив 1 false false"]);
        assert_eq!(titles(&a.apply(lines(), true, |r| r.index == 3)), ["0", "NovaOS", "1", "2", "Система", "4", "Архив 1 true true", "(site)"], "open: the heads alone");
        a.hide("site", false, &shown_groups(&lines()));
        assert_eq!(a.apply(lines(), false, |_| false), lines(), "shown again where it was");
    }

    #[test]
    fn a_hidden_group_keeps_its_place_while_others_move() {
        let all = shown_groups(&lines());
        let mut a = Arrange::default();
        a.hide("site", true, &shown_groups(&lines()));
        a.move_before("Система", Some("NovaOS"), &all);
        assert_eq!(a.order, ["Система", "NovaOS", "site"], "site stays after NovaOS, not at the end");
        a.step("NovaOS", true, &all);
        assert_eq!(a.order, ["NovaOS", "Система", "site"]);
        a.hide("site", false, &shown_groups(&lines()));
        assert_eq!(keys(&a.apply(lines(), false, |_| false)), ["NovaOS", "Система", "site"]);
        a.hide("Система", true, &shown_groups(&lines()));
        a.move_before("site", Some("NovaOS"), &all);
        a.hide("Система", false, &shown_groups(&lines()));
        assert_eq!(keys(&a.apply(lines(), false, |_| false)), ["site", "NovaOS", "Система"], "back after NovaOS");
    }

    #[test]
    fn the_menu_steps_only_where_there_is_a_place() {
        let all = shown_groups(&lines());
        let mut a = Arrange::default();
        assert!(!a.can_step("NovaOS", true, &all) && a.can_step("NovaOS", false, &all));
        assert!(a.can_step("Система", true, &all) && !a.can_step("Система", false, &all));
        a.hide("Система", true, &shown_groups(&lines()));
        assert!(!a.can_step("site", false, &all), "nothing shown below it");
        assert!(!a.can_step("Система", true, &all), "a hidden group has no menu place");
    }

    #[test]
    fn it_reads_an_older_or_partial_file() {
        let a = Arrange::from_json(&serde_json::from_str(r#"{"hidden":["site", 3],"order":"no","later":1}"#).unwrap());
        assert_eq!(a, Arrange { order: Vec::new(), hidden: vec!["site".into()] });
        let b = Arrange { order: vec!["a".into(), "b".into()], hidden: vec!["c".into()] };
        assert_eq!(Arrange::from_json(&b.to_json()), b);
    }

    fn folder(title: &str, detail: &str) -> Group {
        Group { title: title.into(), detail: detail.into(), project: None, remote: false }
    }

    #[test]
    fn two_groups_of_one_title_are_two() {
        // /srv/www and /var/www (#1133).
        let lines = vec![Side::Head(folder("www", "/srv/www")), row(0), Side::Head(folder("www", "/var/www")), row(1)];
        let all = shown_groups(&lines);
        assert_eq!(all.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(), ["folder:/srv/www", "folder:/var/www"]);
        let mut a = Arrange::default();
        a.hide(&all[1].key, true, &all);
        let out = a.apply(lines.clone(), true, |_| false);
        assert_eq!(out[..2], lines[..2], "the other www stays");
        assert!(matches!(&out[3], Side::HiddenHead(h) if h.detail == "/var/www"), "{out:?}");
        a.hide(&all[1].key, false, &all);
        a.move_before(&all[1].key, Some(&all[0].key), &all);
        assert_eq!(keys(&a.apply(lines, false, |_| false)), ["folder:/var/www", "folder:/srv/www"]);
    }

    #[test]
    fn an_older_window_s_titles_still_name_their_groups_and_become_keys_on_a_change() {
        let heads = [folder("NovaOS", "~/projects/NovaOS"), folder("shot", "~/projects/shot"), folder("Сегодня", "")];
        let lines: Vec<Side> = heads.iter().cloned().flat_map(|h| [Side::Head(h), row(0)]).collect();
        let mut a = Arrange::from_json(&serde_json::json!({ "order": ["shot", "NovaOS", "gone"], "hidden": ["shot"] }));
        let kept = a.clone();
        // Read as titles: shot is hidden, NovaOS first; nothing is rewritten.
        assert_eq!(keys(&a.apply(lines.clone(), false, |_| false)), ["Сегодня", "folder:~/projects/NovaOS"], "one the order does not name first");
        assert_eq!(a, kept, "opening the window writes nothing");
        // A group of none but history, listed later, is still hidden by its title.
        let all = shown_groups(&lines);
        a.move_before("Сегодня", Some("folder:~/projects/NovaOS"), &all);
        assert_eq!(a.order, ["folder:~/projects/shot", "Сегодня", "folder:~/projects/NovaOS", "gone"], "a change turns titles into keys");
        assert_eq!(a.hidden, ["folder:~/projects/shot"]);
        a.hide("folder:~/projects/shot", false, &all);
        assert!(a.hidden.is_empty(), "shown again");
        // A title of two groups names both, as it did: «Вернуть» on one brings both back.
        let www = [folder("www", "/srv/www"), folder("www", "/var/www")].map(|g| g.id());
        let mut old = Arrange { order: vec![], hidden: vec!["www".into()] };
        assert!(old.is_hidden(&www[0]) && old.is_hidden(&www[1]) && !names("folder:/srv/www", &www[1]));
        old.hide("folder:/srv/www", false, &www);
        assert!(old.hidden.is_empty());
    }
}
