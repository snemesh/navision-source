// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window for assistive clients: the publisher starts with the window,
//! a tree is built after a frame only while one listens, and what a client
//! asks of a node reaches the app ([`crate::App::access_act`]) or becomes a
//! click at the node's centre.

use super::Client;
use crate::{
    access::{kit::Kit, Act, Node, Note, Tree},
    Button, Event, Mods, Prim,
};
use smithay_client_toolkit::reexports::calloop::channel;
use std::sync::{Arc, Mutex};

impl Client {
    /// Put the window on the accessibility bus, unless `NOVA_ACCESS=0`. The
    /// adapter waits on its own thread until a client listens.
    pub(super) fn start_access(&mut self) {
        if std::env::var("NOVA_ACCESS").is_ok_and(|v| v == "0") {
            return;
        }
        let (tx, rx) = channel::channel::<Note>();
        if let Err(err) = self.handle.insert_source(rx, |event, _, c: &mut Client| {
            if let channel::Event::Msg(note) = event {
                c.access_note(note);
            }
        }) {
            tracing::warn!(error = %err.error, "no accessibility");
            return;
        }
        let tx = Mutex::new(tx);
        self.access = Box::new(Kit::start(Arc::new(move |note| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(note);
            }
        })));
    }

    /// After a frame: the tree, if someone listens and it changed.
    /// The tree is in the window's px: the app's nodes zoomed ([`super::zoom`]).
    pub(super) fn publish_access(&mut self, drawn: &[Prim]) {
        if !self.access.listening() {
            self.access_tree = None;
            return;
        }
        let size = (self.size.0 as f32, self.size.1 as f32);
        let mut nodes = self.app.access(drawn);
        if self.zoom != 1.0 {
            for n in &mut nodes {
                n.rect = self.to_window(n.rect);
            }
        }
        let tree = Tree::new(self.title.clone(), size, nodes);
        if self.access_tree.as_ref() != Some(&tree) {
            self.access.publish(&tree);
            self.access_tree = Some(tree);
        }
    }

    fn access_note(&mut self, note: Note) {
        match note {
            // The first tree comes with the next frame.
            Note::Listen => {
                self.access_tree = None;
                self.dirty = true;
            }
            Note::Act { id, act } => {
                let Some(node) = self.access_tree.as_ref().and_then(|t| t.node(id)).cloned() else {
                    tracing::debug!(id, "an act on a node that is gone");
                    return;
                };
                self.access_act(node, act);
            }
        }
    }

    fn access_act(&mut self, mut node: Node, act: Act) {
        // Back in the app's px.
        let z = self.zoom as f32;
        node.rect = crate::RectF { x: node.rect.x / z, y: node.rect.y / z, w: node.rect.w / z, h: node.rect.h / z };
        let mut done = false;
        self.call(|app, cx| done = app.access_act(cx, &node, &act));
        if done {
            return;
        }
        let Some(button) = press_of(&node, &act) else {
            tracing::debug!(key = node.key, disabled = node.disabled, "nothing is pressed for this act");
            return;
        };
        let pos = node.centre();
        let mods = Mods::default();
        self.event(Event::Press { pos, button, clicks: 1, mods });
        self.event(Event::Release { pos, button, mods });
    }
}

/// The button a client's act presses at the node's centre, when the app did
/// not take the act itself. A node the app told as disabled is not pressed:
/// AT-SPI sends a client's `DoAction` and `GrabFocus` for any node, whatever
/// actions and states it was published with, and an app disables a node for
/// the bus exactly so that no client of it presses it («Разрешить» of an
/// agent's ask, #2591).
fn press_of(node: &Node, act: &Act) -> Option<Button> {
    if node.disabled {
        return None;
    }
    match act {
        Act::Click | Act::Focus => Some(Button::Left),
        Act::Menu => Some(Button::Right),
        Act::SetValue(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Role;

    fn node(disabled: bool) -> Node {
        let mut n = Node::new("k", Role::Button, "Разрешить", crate::RectF { x: 0.0, y: 0.0, w: 10.0, h: 10.0 });
        n.disabled = disabled;
        n
    }

    #[test]
    fn a_disabled_node_is_not_pressed_whatever_the_bus_asks() {
        for act in [Act::Click, Act::Focus, Act::Menu] {
            assert_eq!(press_of(&node(true), &act), None, "{act:?}");
        }
    }

    #[test]
    fn a_node_in_use_is_pressed_as_before() {
        assert_eq!(press_of(&node(false), &Act::Click), Some(Button::Left));
        assert_eq!(press_of(&node(false), &Act::Focus), Some(Button::Left));
        assert_eq!(press_of(&node(false), &Act::Menu), Some(Button::Right));
        assert_eq!(press_of(&node(false), &Act::SetValue("x".into())), None);
    }
}
