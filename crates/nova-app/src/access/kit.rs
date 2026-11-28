// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`Publisher`] over AccessKit's Unix adapter, which puts the window on
//! the AT-SPI bus from a thread of its own (zbus). The adapter sleeps on
//! the session bus until `org.a11y.Status.IsEnabled` turns on — Orca, or
//! nova-mcp's `ui_*` tools, say so — and only then asks for a tree; it
//! drops it when the setting goes off. Its handlers run on that thread and
//! tell the event loop through `tell`.

use super::{Act, Node, Note, Publisher, Role, Tree};
use accesskit::{Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, NodeId, Rect, TextPosition, TextSelection, Toggled, TreeId, TreeInfo, TreeUpdate};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// The window's node.
pub const ROOT: u64 = 1;
/// A field's text run is its node's id with this bit.
const RUN: u64 = 1 << 63;
/// AccessKit counts a run's word starts in bytes: a run says at most this
/// many characters.
const RUN_MAX: usize = 255;

/// How the adapter's thread reaches the event loop.
pub type Tell = Arc<dyn Fn(Note) + Send + Sync>;

pub struct Kit {
    adapter: accesskit_unix::Adapter,
    listening: Arc<AtomicBool>,
}

impl Kit {
    /// Start the adapter: its thread connects to the session bus and waits.
    pub fn start(tell: Tell) -> Self {
        let listening = Arc::new(AtomicBool::new(false));
        let adapter = accesskit_unix::Adapter::new(Activation { listening: listening.clone(), tell: tell.clone() }, Actions { tell }, Deactivation { listening: listening.clone() });
        Self { adapter, listening }
    }
}

impl Publisher for Kit {
    fn listening(&self) -> bool {
        self.listening.load(Ordering::Relaxed)
    }

    fn publish(&mut self, tree: &Tree) {
        self.adapter.update_if_active(|| update(tree));
    }

    fn window_focus(&mut self, focused: bool) {
        self.adapter.update_window_focus_state(focused);
    }
}

struct Activation {
    listening: Arc<AtomicBool>,
    tell: Tell,
}

impl ActivationHandler for Activation {
    /// The tree comes from the event loop once it drew a frame.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.listening.store(true, Ordering::Relaxed);
        (self.tell)(Note::Listen);
        None
    }
}

struct Deactivation {
    listening: Arc<AtomicBool>,
}

impl DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        self.listening.store(false, Ordering::Relaxed);
    }
}

struct Actions {
    tell: Tell,
}

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        if let Some(act) = act(&request) {
            (self.tell)(Note::Act { id: request.target_node.0 & !RUN, act });
        }
    }
}

/// What a request asks, in the toolkit's words.
fn act(r: &ActionRequest) -> Option<Act> {
    Some(match r.action {
        Action::Click => Act::Click,
        Action::Focus => Act::Focus,
        Action::ShowContextMenu => Act::Menu,
        Action::SetValue => match &r.data {
            Some(ActionData::Value(v)) => Act::SetValue(v.to_string()),
            _ => return None,
        },
        _ => return None,
    })
}

fn role(r: Role) -> accesskit::Role {
    use accesskit::Role as K;
    match r {
        Role::Button | Role::Toggle => K::Button,
        Role::CheckBox => K::CheckBox,
        Role::Switch => K::Switch,
        Role::Radio => K::RadioButton,
        Role::Tab => K::Tab,
        Role::MenuItem => K::MenuItem,
        Role::TextField => K::TextInput,
        Role::SearchField => K::SearchInput,
        Role::PasswordField => K::PasswordInput,
        Role::ListItem => K::ListItem,
        Role::Slider => K::Slider,
        Role::Link => K::Link,
        Role::Heading => K::Heading,
        Role::Label => K::Label,
        Role::Image => K::Image,
        Role::List => K::List,
        Role::Menu => K::Menu,
        Role::Group => K::Group,
        Role::Dialog => K::Dialog,
    }
}

fn rect(r: nova_anim::RectF) -> Rect {
    Rect::new(r.x as f64, r.y as f64, (r.x + r.w) as f64, (r.y + r.h) as f64)
}

/// The whole tree as one update: the window and its nodes under it.
pub fn update(tree: &Tree) -> TreeUpdate {
    let mut nodes = Vec::with_capacity(tree.nodes.len() + 1);
    let mut root = accesskit::Node::new(accesskit::Role::Window);
    root.set_label(tree.title.clone());
    root.set_bounds(Rect::new(0.0, 0.0, tree.size.0 as f64, tree.size.1 as f64));
    root.set_children(tree.nodes.iter().map(|n| NodeId(n.id())).collect::<Vec<_>>());
    nodes.push((NodeId(ROOT), root));
    let mut focus = NodeId(ROOT);
    for n in &tree.nodes {
        let id = n.id();
        if n.focused {
            focus = NodeId(id);
        }
        let (node, run) = node(n);
        nodes.push((NodeId(id), node));
        nodes.extend(run.map(|r| (NodeId(id | RUN), r)));
    }
    TreeUpdate { nodes, tree: Some(TreeInfo { root: NodeId(ROOT), toolkit_name: Some("nova-app".into()), toolkit_version: Some(env!("CARGO_PKG_VERSION").into()) }), tree_id: TreeId::ROOT, focus }
}

/// One node, and the text run that holds a field's text.
fn node(n: &Node) -> (accesskit::Node, Option<accesskit::Node>) {
    let mut k = accesskit::Node::new(role(n.role));
    // A label's name is its value to AccessKit (a static text): set as a
    // label alone, it reached AT-SPI nameless and screen readers skipped it.
    if !n.label.is_empty() && n.role == Role::Label {
        k.set_value(n.label.clone());
    } else if !n.label.is_empty() {
        k.set_label(n.label.clone());
        if n.role == Role::Label {
            // AccessKit names a label by its value, not its label: without
            // it the line is nameless and a reader folds it away.
            k.set_value(n.label.clone());
        }
    }
    k.set_bounds(rect(n.rect));
    if n.disabled {
        k.set_disabled();
    }
    if n.role.clickable() && !n.disabled {
        k.add_action(Action::Click);
    }
    if matches!(n.role, Role::ListItem | Role::Tab | Role::MenuItem | Role::Radio) || n.selected {
        k.set_selected(n.selected);
    }
    match (n.role, n.checked) {
        (Role::Toggle | Role::CheckBox | Role::Switch, c) => k.set_toggled(if c.unwrap_or(false) { Toggled::True } else { Toggled::False }),
        (_, Some(c)) => k.set_toggled(if c { Toggled::True } else { Toggled::False }),
        _ => {}
    }
    if matches!(n.role, Role::ListItem) {
        k.add_action(Action::ShowContextMenu);
    }
    if n.role == Role::Slider {
        if let Some(v) = n.value.as_deref().and_then(|v| v.parse::<f64>().ok()) {
            k.set_numeric_value(v);
        }
    }
    if !n.role.is_field() {
        // What a button or a row says besides its name (a chat «в работе»,
        // a chip's choice) is read after it.
        if let Some(v) = n.value.as_deref().filter(|v| !v.is_empty() && n.role != Role::Slider) {
            k.set_description(v.to_string());
        }
        return (k, None);
    }
    k.add_action(Action::Focus);
    if n.role == Role::PasswordField {
        return (k, None);
    }
    k.add_action(Action::SetValue);
    let text: String = n.value.as_deref().unwrap_or("").chars().take(RUN_MAX).collect();
    k.set_value(text.clone());
    let id = NodeId(n.id() | RUN);
    k.set_children(vec![id]);
    let end = TextPosition { node: id, character_index: text.chars().count() };
    k.set_text_selection(TextSelection { anchor: end, focus: end });
    (k, Some(run(&text, n.rect)))
}

/// A text run holding `text`, one line over `place`.
fn run(text: &str, place: nova_anim::RectF) -> accesskit::Node {
    let mut r = accesskit::Node::new(accesskit::Role::TextRun);
    r.set_bounds(rect(place));
    r.set_value(text.to_owned());
    r.set_character_lengths(text.chars().map(|c| c.len_utf8() as u8).collect::<Vec<u8>>());
    let mut starts = Vec::new();
    let mut prev_space = true;
    for (i, c) in text.chars().enumerate() {
        if !c.is_whitespace() && prev_space {
            starts.push(i as u8);
        }
        prev_space = c.is_whitespace();
    }
    r.set_word_starts(starts);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;

    fn tree() -> Tree {
        let mut field = Node::new("Field(Search)", Role::SearchField, "Поиск", RectF::new(300.0, 10.0, 200.0, 28.0));
        field.value = Some("отчёт за май".into());
        field.focused = true;
        let mut row = Node::new("Item(a.txt)", Role::ListItem, "a.txt", RectF::new(220.0, 80.0, 500.0, 30.0));
        row.selected = true;
        row.value = Some("в работе".into());
        let mut pass = Node::new("Password", Role::PasswordField, "Пароль", RectF::new(0.0, 0.0, 10.0, 10.0));
        pass.value = Some("secret".into());
        Tree::new("Файлы".into(), (800.0, 600.0), vec![field, row, pass, Node::new("Back", Role::Button, "Назад", RectF::new(8.0, 8.0, 28.0, 28.0))])
    }

    #[test]
    fn a_label_says_its_words_as_its_value() {
        let t = Tree::new("Помощник".into(), (800.0, 600.0), vec![Node::new("RunMark", Role::Label, "Запуск 7", RectF::new(0.0, 0.0, 100.0, 20.0))]);
        let label = &update(&t).nodes[1].1;
        assert_eq!(label.role(), accesskit::Role::Label);
        assert_eq!(label.value(), Some("Запуск 7"), "AccessKit names a label by its value");
    }

    #[test]
    fn the_tree_is_the_window_with_its_nodes() {
        let t = tree();
        let u = update(&t);
        let (id, root) = &u.nodes[0];
        assert_eq!(id.0, ROOT);
        assert_eq!(root.role(), accesskit::Role::Window);
        assert_eq!(root.label(), Some("Файлы"));
        assert_eq!(root.children().len(), 4);
        assert_eq!(u.focus.0, t.nodes[0].id(), "the focused field has the keys");
        let field = &u.nodes[1].1;
        assert_eq!(field.role(), accesskit::Role::SearchInput);
        assert_eq!(field.value(), Some("отчёт за май"));
        assert!(field.supports_action(Action::SetValue) && field.supports_action(Action::Focus));
        let run = &u.nodes[2].1;
        assert_eq!(run.role(), accesskit::Role::TextRun);
        assert_eq!(run.character_lengths().len(), 12);
        assert_eq!(run.word_starts(), &[0, 6, 9]);
        let row = &u.nodes[3].1;
        assert_eq!(row.is_selected(), Some(true));
        assert_eq!((row.description(), row.value()), (Some("в работе"), None), "a row's state is read after its name");
        assert!(row.supports_action(Action::Click));
        let pass = &u.nodes[4].1;
        assert_eq!(pass.value(), None, "a password is never told");
        assert_eq!(pass.bounds(), Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
    }

    #[test]
    fn a_label_is_named_by_its_words() {
        let t = Tree::new("Помощник".into(), (800.0, 600.0), vec![Node::new("Run", Role::Label, "Сегодня 14:16 · PR #812", RectF::new(0.0, 0.0, 10.0, 10.0))]);
        let label = &update(&t).nodes[1].1;
        assert_eq!(label.role(), accesskit::Role::Label);
        assert_eq!(label.value(), Some("Сегодня 14:16 · PR #812"), "AccessKit reads a label's name from its value");
        assert!(!label.supports_action(Action::Click));
    }

    #[test]
    fn requests_become_acts() {
        let req = |action, data| ActionRequest { action, target_tree: TreeId::ROOT, target_node: NodeId(5 | RUN), data };
        assert_eq!(act(&req(Action::Click, None)), Some(Act::Click));
        assert_eq!(act(&req(Action::SetValue, Some(ActionData::Value("abc".into())))), Some(Act::SetValue("abc".into())));
        assert_eq!(act(&req(Action::SetValue, None)), None);
        assert_eq!(act(&req(Action::ScrollDown, None)), None);
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let s = seen.clone();
        let mut handler = Actions { tell: Arc::new(move |n| s.lock().unwrap().push(n)) };
        handler.do_action(req(Action::Focus, None));
        assert_eq!(*seen.lock().unwrap(), [Note::Act { id: 5, act: Act::Focus }], "an act on a text run is its field's");
    }
}
