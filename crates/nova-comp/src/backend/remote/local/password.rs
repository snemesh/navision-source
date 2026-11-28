// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Wi‑Fi password window (`Part::Password`), for a client that draws it
//! itself: where the shell put it in a screen's scene, whose password it
//! asks for, whether the last was wrong, how many characters are typed (the
//! text stays here: the keys come to the server, which types them) and the
//! button Enter or Esc holds down, with when the key went down, so that the
//! client presses it the same way.

use super::port::Shell;
use super::{serial, PartNow};
use nova_anim::RectF;
use nova_core::OutputId;
use nova_remote_protocol::scene::local::password::{Asks, PasswordButton, PasswordModel};
use nova_remote_protocol::scene::local::{KeyHeld, Model};
use nova_shell_ui::{Action, PasswordFor, PasswordView, Scene};
use std::ops::Range;

/// The window of `output`'s `scene`, while it is up.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = span(scene)?;
    let now = shell.password()?;
    let (screen, zone) = shell.place(output);
    let zone = RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
    let mut model = model(&now.view, (screen.w, screen.h), zone);
    if let Model::Password(m) = &mut model {
        m.key = now.key.and_then(|(action, since)| Some(KeyHeld { button: button(&action)?, since: serial(since) }));
    }
    Some(PartNow { span, model, pictures: Vec::new() })
}

/// The window's run of prims in `scene`, while it is up.
fn span(scene: &Scene) -> Option<Range<usize>> {
    scene.parts.password.clone()
}

/// The wire's model of the window `view` shows, on a screen `screen` big
/// with the shell laid out in `zone`: whose password it asks for, whether
/// the last one was wrong, and how many dots; never the typed text. No key
/// holds a button.
fn model(view: &PasswordView, screen: (f32, f32), zone: RectF) -> Model {
    let (asks, wrong) = match view.kind {
        PasswordFor::Network { ssid, wrong } => (Asks::Network { ssid: ssid.to_owned() }, wrong),
        PasswordFor::Hidden { name, on_name, wrong } => (Asks::Hidden { name: name.to_owned(), on_name }, wrong),
    };
    Model::Password(PasswordModel { size: screen, zone, asks, wrong, typed: view.typed as u32, key: None })
}

/// The window's button of `action`; none for another dialog's.
fn button(action: &Action) -> Option<PasswordButton> {
    match action {
        Action::PasswordSubmit => Some(PasswordButton::Submit),
        Action::PasswordCancel => Some(PasswordButton::Cancel),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    // T43: a client that draws the window gets its model and a slot in
    // place of its prims; the server's frame for it has none of them.

    use super::super::{parts, Kept, LocalNow};
    use super::*;
    use nova_paint::{Measure, Prim, TextStyle};
    use nova_remote_protocol::blob::BlobId;
    use nova_remote_protocol::scene::local::{Draws, Part, Slot};
    use nova_shell_ui::{PasswordFor, ShellInput};
    use nova_theme::{Mode, Theme};

    const SCREEN: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    /// Text as wide as its letters.
    struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    fn theme() -> Theme {
        Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    fn network(typed: usize, wrong: bool) -> PasswordView<'static> {
        PasswordView { kind: PasswordFor::Network { ssid: "Дом‑5G", wrong }, typed }
    }

    fn hidden(name: &str, on_name: bool) -> PasswordView<'_> {
        PasswordView { kind: PasswordFor::Hidden { name, on_name, wrong: false }, typed: 7 }
    }

    /// The server's scene with a toast over the dock, and the window of
    /// `view` up when there is one.
    fn scene(t: &Theme, view: Option<PasswordView>) -> Scene {
        let input = ShellInput { password: view, toast: Some(("Скопировано", 1.0)), ..ShellInput::bare(SCREEN, ZONE, t, Mode::Dark, false) };
        nova_shell_ui::build(&input, &mut Mono)
    }

    /// Where the window's prims are: what the scene with it has that the one without has not.
    fn put_in(with: &Scene, without: &Scene) -> Range<usize> {
        let (a, b) = (&with.prims, &without.prims);
        let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
        assert_eq!(head + tail, b.len(), "the window is one run of prims in the scene");
        head..a.len() - tail
    }

    fn named(p: &Prim) -> Option<&str> {
        match p {
            Prim::Plate { id, .. } | Prim::Shadow { id, .. } => Some(id.as_str()),
            _ => None,
        }
    }

    fn texts<'a>(prims: impl IntoIterator<Item = &'a Prim>) -> Vec<&'a str> {
        prims.into_iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.as_str()), _ => None }).collect()
    }

    /// Every string, number and flag of a model, as the wire carries it.
    fn leaves(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Array(items) => items.iter().for_each(|i| leaves(i, out)),
            serde_json::Value::Object(fields) => fields.values().for_each(|i| leaves(i, out)),
            serde_json::Value::String(s) => out.push(s.clone()),
            other => out.push(other.to_string()),
        }
    }

    fn wire(model: &Model) -> serde_json::Value {
        serde_json::to_value(model).unwrap()
    }

    #[test]
    fn t43_the_window_is_its_run_of_prims_in_the_scene() {
        let t = theme();
        let without = scene(&t, None);
        assert_eq!(span(&without), None, "no window, no run");
        for (name, view) in [("at rest", network(3, false)), ("wrong", network(3, true)), ("hidden", hidden("Скрытая", true))] {
            let with = scene(&t, Some(view));
            let want = put_in(&with, &without);
            assert_eq!(span(&with), Some(want.clone()), "{name}: the window's run, the toast after it left out");
            let outside = with.prims.iter().enumerate().filter(|(i, _)| !want.contains(i)).filter_map(|(_, p)| named(p));
            assert!(outside.filter(|id| id.starts_with("password")).count() == 0, "{name}: nothing of the window outside its run");
        }
    }

    #[test]
    fn t43_the_model_carries_the_dots_the_error_and_the_network() {
        let at_rest = model(&network(7, false), SCREEN, ZONE);
        assert_eq!(at_rest.part(), Part::Password);
        let mut said = Vec::new();
        leaves(&wire(&at_rest), &mut said);
        assert!(said.iter().any(|s| s == "Дом‑5G"), "the network: {said:?}");
        assert!(said.iter().any(|s| s == "7"), "seven dots: {said:?}");
        assert_ne!(wire(&model(&network(8, false), SCREEN, ZONE)), wire(&at_rest), "a dot more is news");
        assert_ne!(wire(&model(&network(7, true), SCREEN, ZONE)), wire(&at_rest), "a wrong password is news");
        let name = model(&hidden("Скрытая", true), SCREEN, ZONE);
        let mut said = Vec::new();
        leaves(&wire(&name), &mut said);
        assert!(said.iter().any(|s| s == "Скрытая"), "the hidden network's name as typed: {said:?}");
        assert_ne!(wire(&model(&hidden("Скрытая", false), SCREEN, ZONE)), wire(&name), "the keys going to the password is news");
        let named_like = PasswordView { kind: PasswordFor::Network { ssid: "Скрытая", wrong: false }, typed: 7 };
        assert_ne!(wire(&model(&named_like, SCREEN, ZONE)), wire(&name), "a hidden network is not a known one of the same name");
    }

    #[test]
    fn t43_a_client_that_draws_it_gets_no_window_in_its_frame() {
        let t = theme();
        let with = scene(&t, Some(network(3, false)));
        let run = span(&with).expect("the window's run");
        let part = PartNow { span: run.clone(), model: model(&network(3, false), SCREEN, ZONE), pictures: Vec::new() };
        let asked = LocalNow { draws: Draws { password: true, ..Draws::default() }, parts: vec![part.clone()], ..LocalNow::default() };
        let out = parts(&asked, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert_eq!(out.slots, [Slot { part: Part::Password, at: run.start as u32 }], "the client's window goes where the server's was");
        assert_eq!(out.models, std::slice::from_ref(&part.model));
        let sent: Vec<&Prim> = with.prims.iter().enumerate().filter(|(i, _)| !out.skips(*i)).map(|(_, p)| p).collect();
        assert!(sent.iter().filter_map(|p| named(p)).all(|id| !id.starts_with("password")), "no plate or shadow of the window in the frame");
        let said = texts(sent.iter().copied());
        assert!(said.iter().all(|t| !t.contains("Дом‑5G") && !t.contains("Подключиться")), "no text of the window in the frame: {said:?}");
        assert!(said.contains(&"Скопировано"), "the toast stays in the frame: {said:?}");
        // Sent once: the next frame keeps the slot and sends no model again.
        let mut kept = Kept::default();
        out.keep(&mut kept);
        let again = parts(&asked, &kept, &mut |_| BlobId::of(&[]));
        assert!(again.models.is_empty() && again.slots == out.slots, "the same window is no news");
        // A client that did not ask sees the server's window, as before.
        let other = LocalNow { draws: Draws::default(), parts: vec![part], ..LocalNow::default() };
        let out = parts(&other, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert!(out.slots.is_empty() && out.skips.is_empty() && out.models.is_empty());
    }
}
