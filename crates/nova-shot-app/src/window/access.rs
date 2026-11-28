// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Разметка» for screen readers and agents: what each button of the
//! toolbar, its menus, the AI card and the prompt sheet is to a person
//! ([`spec`], one row per action, named as its tooltip names it), and the
//! text a client may put in the prompt sheet.

use super::ShotWindow;
use crate::tips;
use crate::ui::Act as A;
use nova_app::{
    access::{from_hits, Act, Node, Role, Spec},
    Cx, Prim, RectF,
};
use nova_shot::{Document, PALETTE};

impl ShotWindow {
    pub(super) fn access_nodes(&self, drawn: &[Prim]) -> Vec<Node> {
        let hits: Vec<(RectF, &A)> = self.hits.iter().map(|h| (h.rect, &h.act)).collect();
        from_hits(&hits, drawn, |a| spec(self, *a))
    }

    /// The own prompt's text from a client; the rest is a click at the centre.
    pub(super) fn access_do(&mut self, cx: &mut Cx, node: &Node, act: &Act) -> bool {
        let (Act::SetValue(text), Some(sheet)) = (act, self.sheet.as_mut()) else { return false };
        if node.key != format!("{:?}", A::SheetField) {
            return false;
        }
        sheet.field = nova_edit::Field::new(text);
        cx.redraw();
        true
    }
}

/// The name a button's tooltip gives it, without its key.
fn tip(a: A, folded: bool) -> Option<String> {
    tips::text(a, folded).map(|t| t.split(" · ").next().unwrap_or_default().to_owned())
}

/// What an action is to a person; `None` for the places that only take
/// the pointer (the toolbar, the card, the sheet behind its controls).
fn spec(w: &ShotWindow, a: A) -> Option<Spec> {
    use Role::*;
    let doc: Option<&Document> = w.doc.as_ref();
    let button = |fallback: &str| Spec::called(Button, tip(a, w.folded).unwrap_or_else(|| fallback.to_owned()));
    Some(match a {
        A::Tool(t) => Spec::called(Radio, t.name()).selected(doc.is_some_and(|d| d.tool == t)),
        A::Color(i) => Spec::called(Radio, PALETTE.get(i).map_or("Цвет", |(n, _)| n)).selected(doc.is_some_and(|d| PALETTE.get(i).is_some_and(|(_, c)| d.color == *c))),
        A::Width(width) => Spec::called(Radio, tip(a, false).unwrap_or_default()).selected(doc.is_some_and(|d| d.width == width)),
        A::Undo | A::Redo | A::Revert | A::Copy | A::Done | A::More | A::Colors | A::Widths | A::AiSend | A::AiCopy | A::AiText | A::AiAgain | A::AiFold | A::AiClose => button(""),
        A::Head(head) => Spec::new(MenuItem).selected(doc.is_some_and(|d| d.arrow.head == head)),
        A::Curved => Spec::new(CheckBox).checked(doc.is_some_and(|d| d.arrow.curved)),
        A::TextFrame(frame) => Spec::new(MenuItem).selected(doc.is_some_and(|d| d.text_frame == frame)),
        A::Preset => Spec::named(Button, "Промпт"),
        A::Prompt(_) => Spec::new(MenuItem),
        A::EditPrompt => Spec::named(Button, "Изменить промпт"),
        A::SheetField => Spec::called(TextField, "Свой промпт").value(w.sheet.as_ref().map(|s| s.text().to_owned()).unwrap_or_default()).focused(w.sheet.is_some()),
        A::SheetSave => Spec::named(Button, "Сохранить"),
        A::SheetCancel => Spec::named(Button, "Отмена"),
        A::Bar | A::Card | A::Sheet | A::MenuAway => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::{draw, window};
    use nova_shot::ToolKind;

    #[test]
    fn the_toolbar_names_its_tools_and_buttons() {
        let (mut w, _) = window();
        let prims = draw(&mut w);
        let nodes = w.access_nodes(&prims);
        let find = |label: &str| nodes.iter().find(|n| n.label == label);
        let arrow = find(ToolKind::Arrow.name()).expect("the arrow tool");
        assert_eq!(arrow.role, Role::Radio);
        assert_eq!(nodes.iter().filter(|n| n.key.starts_with("Tool(") && n.selected).count(), 1, "one tool is chosen");
        assert!(find("Копировать снимок").is_some_and(|n| n.role == Role::Button), "{:#?}", nodes.iter().map(|n| (&n.label, n.role)).collect::<Vec<_>>());
        assert!(find("Сохранить и закрыть").is_some_and(|n| n.role == Role::Button), "«Готово» by its tooltip");
        assert!(!nodes.iter().any(|n| n.key == "Bar"), "the toolbar itself is no control");
    }

    #[test]
    fn a_client_writes_the_own_prompt() {
        let (mut w, _) = window();
        w.sheet = Some(crate::sheet::Sheet::new("было"));
        let prims = draw(&mut w);
        let nodes = w.access_nodes(&prims);
        let field = nodes.iter().find(|n| n.label == "Свой промпт").expect("the sheet's field");
        assert_eq!(field.value.as_deref(), Some("было"));
        let mut cx = Cx::default();
        assert!(w.access_do(&mut cx, field, &Act::SetValue("что на снимке?".into())));
        assert_eq!(w.sheet.as_ref().unwrap().text(), "что на снимке?");
    }
}
