// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `com.canonical.dbusmenu` object at `/MenuBar`: a fixed menu with a
//! checkmark that toggles, a submenu with radio lines, a disabled line, a
//! shortcut and a hidden line, plus lines added from stdin.

use crate::{say, Shared, MENU_PATH};
use serde_json::json;
use std::collections::HashMap;
use zbus::{
    blocking::Connection,
    fdo,
    object_server::SignalEmitter,
    zvariant::{OwnedValue, StructureBuilder, Value},
};

const SOUND: i32 = 3;

/// `(ia{sv}av)`: a line, its properties and its children.
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

/// The changeable part of the menu.
pub struct Lines {
    pub revision: u32,
    sound: bool,
    added: Vec<(i32, String)>,
}

impl Default for Lines {
    fn default() -> Self {
        Self { revision: 1, sound: true, added: Vec::new() }
    }
}

impl Lines {
    /// A line at the end; the new revision.
    pub fn add(&mut self, label: &str) -> u32 {
        let id = 12 + self.added.len() as i32;
        self.added.push((id, label.to_owned()));
        self.revision += 1;
        self.revision
    }

    /// The whole tree, the root (id 0) first.
    fn tree(&self) -> Node {
        let label = |id: i32, text: &str| Node::new(id).with("label", text);
        let mut root = vec![
            label(1, "_Открыть"),
            Node::new(2).with("type", "separator"),
            label(SOUND, "Звук").with("toggle-type", "checkmark").with("toggle-state", i32::from(self.sound)),
            label(4, "Ещё").with("children-display", "submenu").children(vec![
                label(5, "Вложенный пункт"),
                label(6, "Радио А").with("toggle-type", "radio").with("toggle-state", 1i32),
                label(7, "Радио Б").with("toggle-type", "radio").with("toggle-state", 0i32),
            ]),
            label(8, "Недоступно").with("enabled", false),
            Node::new(9).with("type", "separator"),
            label(10, "Выход").with("shortcut", vec![vec!["Control".to_owned(), "q".to_owned()]]),
            label(11, "Скрытый").with("visible", false),
        ];
        root.extend(self.added.iter().map(|(id, text)| label(*id, text)));
        Node::new(0).with("children-display", "submenu").children(root)
    }
}

/// One line of the tree.
struct Node {
    id: i32,
    props: HashMap<String, OwnedValue>,
    children: Vec<Node>,
}

impl Node {
    fn new(id: i32) -> Self {
        Self { id, props: HashMap::new(), children: Vec::new() }
    }

    fn with<'v>(mut self, key: &str, value: impl Into<Value<'v>>) -> Self {
        self.props.insert(key.to_owned(), OwnedValue::try_from(value.into()).expect("no file descriptors"));
        self
    }

    fn children(mut self, children: Vec<Node>) -> Self {
        self.children = children;
        self
    }

    fn find(&self, id: i32) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(id))
    }

    /// `(ia{sv}av)` down to `depth` levels (-1: all).
    fn layout(&self, depth: i32) -> Layout {
        let children = if depth == 0 { Vec::new() } else { self.children.iter().map(|c| c.value(depth - 1)).collect() };
        (self.id, self.props_copy(), children)
    }

    fn value(&self, depth: i32) -> OwnedValue {
        let (id, props, children) = self.layout(depth);
        let structure = StructureBuilder::new().add_field(id).add_field(props).add_field(children).build().expect("a valid structure");
        OwnedValue::try_from(Value::Structure(structure)).expect("no file descriptors")
    }

    fn props_copy(&self) -> HashMap<String, OwnedValue> {
        self.props.iter().map(|(k, v)| (k.clone(), v.try_clone().expect("no file descriptors"))).collect()
    }
}

/// Tells hosts the layout changed.
pub fn layout_updated(conn: &Connection, revision: u32) {
    if let Err(err) = conn.emit_signal(None::<&str>, MENU_PATH, "com.canonical.dbusmenu", "LayoutUpdated", &(revision, 0i32)) {
        eprintln!("sni_client: cannot emit LayoutUpdated: {err}");
    }
}

pub struct MenuObject {
    state: Shared,
}

impl MenuObject {
    pub fn new(state: Shared) -> Self {
        Self { state }
    }

    /// Prints the event and acts on it; the new revision when the layout changed.
    fn happened(&self, id: i32, kind: &str) -> Option<u32> {
        say(json!({ "event": "menu", "id": id, "type": kind }));
        let mut state = self.state.lock().unwrap();
        (kind == "clicked" && id == SOUND).then(|| {
            state.menu.sound = !state.menu.sound;
            state.menu.revision += 1;
            state.menu.revision
        })
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl MenuObject {
    fn get_layout(&self, parent: i32, depth: i32, _names: Vec<String>) -> fdo::Result<(u32, Layout)> {
        let state = self.state.lock().unwrap();
        let tree = state.menu.tree();
        let node = tree.find(parent).ok_or_else(|| fdo::Error::InvalidArgs(format!("no line {parent}")))?;
        Ok((state.menu.revision, node.layout(depth)))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let tree = self.state.lock().unwrap().menu.tree();
        ids.into_iter().filter_map(|id| tree.find(id).map(|n| (id, n.props_copy()))).collect()
    }

    fn get_property(&self, id: i32, name: String) -> fdo::Result<OwnedValue> {
        let tree = self.state.lock().unwrap().menu.tree();
        let value = tree.find(id).and_then(|n| n.props.get(&name)).ok_or_else(|| fdo::Error::InvalidArgs(format!("no {name} of {id}")))?;
        value.try_clone().map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    async fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        if let Some(revision) = self.happened(id, &event_id) {
            let _ = Self::layout_updated(&emitter, revision, 0).await;
        }
    }

    async fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> Vec<i32> {
        for (id, event_id, _, _) in events {
            if let Some(revision) = self.happened(id, &event_id) {
                let _ = Self::layout_updated(&emitter, revision, 0).await;
            }
        }
        Vec::new()
    }

    fn about_to_show(&self, id: i32) -> bool {
        say(json!({ "event": "about_to_show", "id": id }));
        false
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        for id in ids {
            say(json!({ "event": "about_to_show", "id": id }));
        }
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".into()
    }

    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".into()
    }

    #[zbus(signal)]
    async fn layout_updated(emitter: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn items_properties_updated(
        emitter: &SignalEmitter<'_>,
        updated: Vec<(i32, HashMap<String, OwnedValue>)>,
        removed: Vec<(i32, Vec<String>)>,
    ) -> zbus::Result<()>;
}
