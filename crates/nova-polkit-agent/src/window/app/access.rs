// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password dialog for screen readers and agents: what it asks (a
//! label with the request's words), the password field — whose text is
//! never told — and its two buttons. A client may type the password
//! (AT-SPI's set value); it is wiped from the copy it came in, never logged.

use super::{zeroize_text::wipe, AuthWindow};
use crate::window::ui::{self, Act as Hit};
use nova_app::{
    access::{from_hits, Act, Node, Role, Spec},
    Cx, Prim, RectF,
};

impl AuthWindow {
    pub(super) fn access_nodes(&self, drawn: &[Prim]) -> Vec<Node> {
        // The window keeps its hits bottom to top.
        let hits: Vec<(RectF, &Hit)> = self.hits.iter().rev().map(|(r, a)| (*r, a)).collect();
        let (checking, ask) = (self.checking, !self.view.words.password());
        let mut nodes = vec![self.question()];
        nodes.extend(from_hits(&hits, drawn, |a| spec(a, checking, ask)));
        nodes
    }

    /// What the dialog asks, over the whole window.
    fn question(&self) -> Node {
        let t = &self.view.text;
        let mut words = vec![t.subtitle.clone()];
        words.extend(t.detail.clone());
        words.extend(t.command.as_ref().map(|c| c.line.clone()));
        words.extend(self.error.clone());
        let (w, h) = ui::size(&self.view);
        Node::new("question", Role::Label, words.join(". "), RectF::new(0.0, 0.0, w as f32, h as f32))
    }

    /// The password from a client, and focus (the field always has the
    /// keys); the buttons are clicked at their centre by the toolkit.
    pub(super) fn access_do(&mut self, cx: &mut Cx, node: &Node, act: &Act) -> bool {
        if node.key != format!("{:?}", Hit::Field) {
            return false;
        }
        match act {
            Act::Focus => {}
            Act::SetValue(text) if !self.checking => {
                let mut text = text.clone();
                self.field.clear();
                let effect = self.field.type_text(&text);
                wipe(&mut text);
                self.after_edit(cx, effect);
            }
            _ => return false,
        }
        true
    }
}

/// What a place of the dialog is to a person. An ask's «Разрешить» is
/// told but cannot be pressed through the accessibility bus (`ask`): agents
/// reach that bus, and with no password behind it, a press there would be
/// the agent allowing itself. «Отмена» stays: declining is anyone's.
fn spec(a: &Hit, checking: bool, ask: bool) -> Option<Spec> {
    Some(match a {
        Hit::Field => Spec::called(Role::PasswordField, "Пароль").focused(true).disabled(checking),
        Hit::Cancel => Spec::named(Role::Button, "Отмена"),
        Hit::Allow => Spec::named(Role::Button, "Разрешить").disabled(checking || ask),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::mailbox::Mailbox;
    use nova_app::{App, Look, Measure, Mode};
    use nova_paint::TextStyle;
    use nova_polkit::{actions::Text, driver, prompt::Answers, prompt::View, prompt::Words};
    use std::sync::Arc;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            text.chars().count() as f32 * 7.0
        }
    }

    fn drawn() -> (AuthWindow, Vec<Prim>, std::sync::mpsc::Receiver<driver::Input>) {
        let (tx, rx) = driver::channel();
        let text = Text { subtitle: "«Диски» хотят отформатировать /dev/nvme1n1".into(), detail: None, command: None };
        let view = View { id: 5, text, user: "u".into(), action_id: "a".into(), words: Words::admin("u") };
        let mut w = AuthWindow::new(view, Answers::new(5, tx), Arc::new(Mailbox::default()), Arc::new(|| {}));
        let theme = nova_theme::Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        let look = Look { size: (460.0, 400.0), theme: &theme, mode: Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        (w, out, rx)
    }

    #[test]
    fn the_dialog_has_its_question_password_and_buttons() {
        let (mut w, prims, _rx) = drawn();
        let mut cx = Cx::default();
        w.event(&mut cx, nova_app::Event::Key(nova_app::KeyEvent { key: nova_app::Key::Char('x'), mods: Default::default(), text: Some("x".into()), repeat: false }));
        let nodes = w.access(&prims);
        let said: Vec<(Role, &str)> = nodes.iter().map(|n| (n.role, n.label.as_str())).collect();
        assert_eq!(said[0], (Role::Label, "«Диски» хотят отформатировать /dev/nvme1n1"));
        let field = nodes.iter().find(|n| n.role == Role::PasswordField).expect("the password field");
        assert_eq!((field.label.as_str(), field.value.as_deref(), field.focused), ("Пароль", None, true), "a password is never told");
        assert!(said.contains(&(Role::Button, "Отмена")), "{said:?}");
        assert_eq!(nodes.iter().filter(|n| n.role == Role::Button).count(), 2, "{said:?}");
    }

    #[test]
    fn a_client_types_the_password_and_allows() {
        let (mut w, prims, rx) = drawn();
        let field = w.access(&prims).into_iter().find(|n| n.role == Role::PasswordField).unwrap();
        let mut cx = Cx::default();
        assert!(w.access_act(&mut cx, &field, &Act::SetValue("пароль".into())));
        assert!(w.access_act(&mut cx, &field, &Act::SetValue("pw".into())), "a second value replaces the first");
        assert_eq!(w.field.len(), 2);
        w.event(&mut cx, nova_app::Event::Key(nova_app::KeyEvent { key: nova_app::Key::Enter, mods: Default::default(), text: None, repeat: false }));
        match rx.try_recv() {
            Ok(driver::Input::Answer { request: 5, secret }) => assert_eq!(secret.as_str(), "pw"),
            other => panic!("{other:?}"),
        }
        let cancel = w.access(&prims).into_iter().find(|n| n.label == "Отмена").unwrap();
        assert!(!w.access_act(&mut cx, &cancel, &Act::Click), "a button is clicked at its centre by the toolkit");
    }

    #[test]
    fn an_asks_allow_cannot_be_pressed_through_the_bus() {
        assert!(spec(&Hit::Allow, false, true).unwrap().disabled, "an agent on the bus would allow itself");
        assert!(!spec(&Hit::Allow, false, false).unwrap().disabled, "a password stands behind it");
        assert!(!spec(&Hit::Cancel, false, true).unwrap().disabled);
    }
}
