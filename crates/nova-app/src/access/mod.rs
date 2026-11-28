// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window shows, for screen readers and agents: the app describes
//! its controls as [`Node`]s (role, label, value, place, state) and the
//! toolkit hands them to a [`Publisher`] — AccessKit's AT-SPI adapter
//! ([`kit`]) in a session, nothing in tests. What an assistive client does
//! to a node ([`Act`]) comes back to the app as its own action
//! ([`crate::App::access_act`]), or as a click at the node's centre.
//!
//! Nothing is built while nobody listens: the publisher says whether an
//! assistive client is there ([`Publisher::listening`]), and only then does
//! the toolkit ask the app for nodes after a frame.
//!
//! An app makes its nodes from what it already has: the places it hit-tests
//! with their actions, a table saying what each action is ([`Spec`]), and
//! the words drawn in each place ([`from_hits`]). A new button is a new row
//! of that table.

pub mod kit;

pub use nova_paint::access::{words_in, words_in_except, Role};

use nova_anim::RectF;
use nova_paint::Prim;

/// One control of the window. Places are logical px from the body's top
/// left, as the app draws and hit-tests.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Who it is from frame to frame: the app's action in words. The
    /// node's id is made from it ([`Self::id`]).
    pub key: String,
    pub role: Role,
    pub label: String,
    /// What a field holds or where a slider stands; never a password.
    pub value: Option<String>,
    pub rect: RectF,
    pub focused: bool,
    pub selected: bool,
    /// On or off, for toggles, check boxes and switches.
    pub checked: Option<bool>,
    pub disabled: bool,
}

impl Node {
    pub fn new(key: impl Into<String>, role: Role, label: impl Into<String>, rect: RectF) -> Self {
        Self { key: key.into(), role, label: label.into(), value: None, rect, focused: false, selected: false, checked: None, disabled: false }
    }

    /// Its id for the adapter: the same for the same key, never the root's.
    pub fn id(&self) -> u64 {
        // FNV-1a: stable across runs, unlike the std hasher.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.key.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        (h >> 2) | 1 << 62
    }

    /// The point a click on it goes to.
    pub fn centre(&self) -> (f32, f32) {
        (self.rect.x + self.rect.w / 2.0, self.rect.y + self.rect.h / 2.0)
    }
}

/// What an assistive client asks of a node.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Press it (AT-SPI's «click», Orca's activate).
    Click,
    /// Give it the keyboard.
    Focus,
    /// Put this text in a field.
    SetValue(String),
    /// Its context menu.
    Menu,
}

/// The window as an assistive client sees it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tree {
    pub title: String,
    /// The body, logical px.
    pub size: (f32, f32),
    /// Keys are unique: a second node with a key gets `#2` after it.
    pub nodes: Vec<Node>,
}

impl Tree {
    pub fn new(title: String, size: (f32, f32), mut nodes: Vec<Node>) -> Self {
        let mut seen: Vec<String> = Vec::with_capacity(nodes.len());
        for n in &mut nodes {
            let mut key = n.key.clone();
            let mut k = 1;
            while seen.contains(&key) {
                k += 1;
                key = format!("{}#{k}", n.key);
            }
            n.key = key.clone();
            seen.push(key);
        }
        Self { title, size, nodes }
    }

    pub fn node(&self, id: u64) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id() == id)
    }
}

/// What the app says one kind of action is: a row of its table.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub role: Role,
    /// Said when nothing is drawn in the place (an icon button), or always
    /// when [`Self::fixed`].
    pub name: Option<String>,
    pub fixed: bool,
    pub value: Option<String>,
    pub focused: bool,
    pub selected: bool,
    pub checked: Option<bool>,
    pub disabled: bool,
}

impl Spec {
    /// Called by the words drawn in its place.
    pub fn new(role: Role) -> Self {
        Self { role, name: None, fixed: false, value: None, focused: false, selected: false, checked: None, disabled: false }
    }
    /// Called `name` when nothing is drawn in its place.
    pub fn named(role: Role, name: impl Into<String>) -> Self {
        Self { name: Some(name.into()), ..Self::new(role) }
    }
    /// Always called `name`, whatever is drawn there.
    pub fn called(role: Role, name: impl Into<String>) -> Self {
        Self { fixed: true, ..Self::named(role, name) }
    }
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }
    pub fn focused(mut self, on: bool) -> Self {
        self.focused = on;
        self
    }
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }
}

/// Nodes for an app's hits, `hits` topmost first as the app hit-tests
/// them. `spec` says what each action is (`None`: nothing a person uses —
/// a scroll area, a backdrop); the label is the words drawn in the place
/// unless the spec says otherwise. A control whose centre another hit
/// covers is left out: a click there would not reach it (text to read,
/// a [`Role::Label`] or a heading, stays). A [`Role::Group`] is a card
/// drawn over what is under it (a plan pinned over the transcript): the
/// words on it are its own, never a place's under it. The nodes come in
/// drawing order.
pub fn from_hits<'a, A: std::fmt::Debug + 'a>(hits: &[(RectF, &'a A)], drawn: &[Prim], spec: impl Fn(&A) -> Option<Spec>) -> Vec<Node> {
    let mut out = Vec::new();
    let specs: Vec<Option<Spec>> = hits.iter().map(|(_, a)| spec(a)).collect();
    for (i, ((rect, action), s)) in hits.iter().zip(&specs).enumerate() {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            continue;
        }
        let Some(s) = s.clone() else { continue };
        let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        if s.role.clickable() && hits.iter().position(|(r, _)| r.contains((cx, cy))) != Some(i) {
            continue;
        }
        // Cards above this place (earlier: hits are topmost first) keep their words.
        let cards: Vec<RectF> = hits[..i].iter().zip(&specs).filter(|(_, s)| s.as_ref().is_some_and(|s| s.role == Role::Group)).map(|((r, _), _)| *r).collect();
        let words = if s.fixed { String::new() } else { words_in_except(drawn, *rect, &cards) };
        let label = if words.is_empty() { s.name.clone().unwrap_or_default() } else { words };
        let mut n = Node::new(format!("{action:?}"), s.role, label, *rect);
        n.value = if s.role == Role::PasswordField { None } else { s.value };
        n.focused = s.focused;
        n.selected = s.selected;
        n.checked = s.checked;
        n.disabled = s.disabled;
        out.push(n);
    }
    out.reverse();
    out
}

/// Where the window's nodes go: an assistive technology bus, or nowhere.
pub trait Publisher {
    /// An assistive client listens: trees are worth building now.
    fn listening(&self) -> bool;
    /// The window as it is now; called only while [`Self::listening`].
    fn publish(&mut self, tree: &Tree);
    /// The window got or lost keyboard focus.
    fn window_focus(&mut self, focused: bool);
}

/// Nobody listens: tests, or `NOVA_ACCESS=0`.
pub struct Silent;

impl Publisher for Silent {
    fn listening(&self) -> bool {
        false
    }
    fn publish(&mut self, _: &Tree) {}
    fn window_focus(&mut self, _: bool) {}
}

/// What the adapter's thread tells the event loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// An assistive client came: draw, then publish the whole tree.
    Listen,
    /// It acts on node `id`.
    Act { id: u64, act: Act },
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::TextStyle;
    use nova_theme::Color;

    #[derive(Debug)]
    enum A {
        Open(&'static str),
        Back,
        Pane,
        Field,
    }

    fn text(x: f32, y: f32, s: &str) -> Prim {
        Prim::Text { pos: (x, y), text: s.into(), style: TextStyle { size: 13.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false } }
    }

    fn spec(a: &A) -> Option<Spec> {
        match a {
            A::Open(name) => Some(Spec::new(Role::ListItem).selected(*name == "a")),
            A::Back => Some(Spec::named(Role::Button, "Назад")),
            A::Field => Some(Spec::called(Role::SearchField, "Поиск").value("отчёт").focused(true)),
            A::Pane => None,
        }
    }

    #[test]
    fn hits_become_nodes_named_by_their_words_or_the_table() {
        let (a, b, back, pane, field) = (A::Open("a"), A::Open("b"), A::Back, A::Pane, A::Field);
        let hits = [(RectF::new(0.0, 0.0, 30.0, 30.0), &back), (RectF::new(0.0, 40.0, 200.0, 30.0), &a), (RectF::new(0.0, 70.0, 200.0, 30.0), &b), (RectF::new(200.0, 0.0, 100.0, 30.0), &field), (RectF::new(0.0, 0.0, 400.0, 400.0), &pane)];
        let drawn = [text(4.0, 48.0, "a.txt"), text(4.0, 78.0, "b.txt"), text(210.0, 8.0, "отчёт")];
        let nodes = from_hits(&hits, &drawn, spec);
        let said: Vec<(&str, Role)> = nodes.iter().map(|n| (n.label.as_str(), n.role)).collect();
        assert_eq!(said, [("Поиск", Role::SearchField), ("b.txt", Role::ListItem), ("a.txt", Role::ListItem), ("Назад", Role::Button)], "drawing order, the pane left out");
        assert_eq!(nodes[0].value.as_deref(), Some("отчёт"));
        assert!(nodes[0].focused);
        assert!(nodes[2].selected && !nodes[1].selected);
        assert_eq!(nodes[3].centre(), (15.0, 15.0));
    }

    #[test]
    fn a_card_over_a_row_keeps_its_words() {
        let (card, row) = (A::Pane, A::Open("a"));
        // The card covers the row's top half; the row's centre stays clickable.
        let hits = [(RectF::new(0.0, 0.0, 300.0, 30.0), &card), (RectF::new(0.0, 10.0, 200.0, 50.0), &row)];
        let drawn = [text(4.0, 8.0, "План · 1/3"), text(4.0, 40.0, "Bash ls")];
        let nodes = from_hits(&hits, &drawn, |a| match a {
            A::Pane => Some(Spec::new(Role::Group)),
            other => spec(other),
        });
        let said: Vec<(&str, Role)> = nodes.iter().map(|n| (n.label.as_str(), n.role)).collect();
        assert_eq!(said, [("Bash ls", Role::ListItem), ("План · 1/3", Role::Group)]);
    }

    #[test]
    fn a_covered_place_is_left_out() {
        let (menu, row) = (A::Back, A::Open("a"));
        let hits = [(RectF::new(0.0, 0.0, 100.0, 100.0), &menu), (RectF::new(10.0, 10.0, 50.0, 20.0), &row)];
        let nodes = from_hits(&hits, &[], spec);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].label, "Назад");
    }

    #[test]
    fn words_to_read_stay_under_controls() {
        let (button, text) = (A::Back, A::Open("t"));
        let hits = [(RectF::new(40.0, 40.0, 20.0, 20.0), &button), (RectF::new(0.0, 0.0, 100.0, 100.0), &text)];
        let nodes = from_hits(&hits, &[], |a| match a {
            A::Back => Some(Spec::named(Role::Button, "Ок")),
            _ => Some(Spec::named(Role::Label, "Нужен пароль")),
        });
        assert_eq!(nodes.len(), 2, "the label under the button is still read");
    }

    #[test]
    fn a_password_is_never_told() {
        let p = A::Field;
        let nodes = from_hits(&[(RectF::new(0.0, 0.0, 10.0, 10.0), &p)], &[], |_| Some(Spec::new(Role::PasswordField).value("secret")));
        assert_eq!(nodes[0].value, None);
    }

    #[test]
    fn ids_are_stable_and_keys_unique() {
        let n = |k: &str| Node::new(k, Role::Button, "", RectF::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(n("Back").id(), n("Back").id());
        assert_ne!(n("Back").id(), n("Forward").id());
        assert_ne!(n("Back").id(), kit::ROOT);
        let t = Tree::new("t".into(), (1.0, 1.0), vec![n("Back"), n("Back"), n("Back")]);
        let keys: Vec<&str> = t.nodes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["Back", "Back#2", "Back#3"]);
        assert_eq!(t.node(t.nodes[1].id()).map(|n| n.key.as_str()), Some("Back#2"));
    }
}
