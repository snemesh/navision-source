// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Редактор» for screen readers and agents: the tabs, the empty window's
//! buttons, the question about unsaved changes, the find bar and the text
//! as one field (its beginning only) — what each action is to a person
//! ([`spec`], one row per action) — and the text a client may put in the
//! find bar's fields.

use super::EditorWindow;
use crate::find::{Focus, Mode};
use crate::ui::{Act as A, Bar};
use nova_app::{
    access::{from_hits, Act, Node, Role, Spec},
    Cx, Prim, RectF,
};

/// How much of the document its node tells.
const TEXT_MAX: usize = 255;

impl EditorWindow {
    pub(super) fn access_nodes(&self, drawn: &[Prim]) -> Vec<Node> {
        // The window keeps its hits bottom to top.
        let hits: Vec<(RectF, &A)> = self.hits.iter().rev().map(|h| (h.rect, &h.act)).collect();
        from_hits(&hits, drawn, |a| spec(self, *a))
    }

    /// A find bar field's text from a client; the rest is a click at the centre.
    pub(super) fn access_do(&mut self, cx: &mut Cx, node: &Node, act: &Act) -> bool {
        let Act::SetValue(text) = act else { return false };
        let which = [Focus::Query, Focus::With].into_iter().find(|f| node.key == format!("{:?}", A::Field(*f)));
        let Some(which) = which.filter(|_| self.find.open.is_some()) else { return false };
        self.find.focus = Some(which);
        if let Some(field) = self.find.field() {
            *field = nova_edit::Field::default();
        }
        self.bar_paste(cx, text);
        true
    }
}

/// What an action is to a person; `None` for the places that only take
/// the pointer (the gutter, the scroll bar, a panel's backdrop).
fn spec(w: &EditorWindow, a: A) -> Option<Spec> {
    use Role::*;
    let f = &w.find;
    Some(match a {
        A::Tab(i) => Spec::named(Tab, w.tabs.get(i).map(|t| t.doc.name()).unwrap_or_default()).selected(i == w.active),
        A::CloseTab(i) => Spec::called(Button, format!("Закрыть «{}»", w.tabs.get(i).map(|t| t.doc.name()).unwrap_or_default())),
        A::New => Spec::named(Button, "Новый документ"),
        A::Open => Spec::named(Button, "Открыть…"),
        A::Text => {
            let tab = w.tabs.get(w.active);
            let text: String = tab.map(|t| t.doc.buf.rope().chars().take(TEXT_MAX).collect()).unwrap_or_default();
            Spec::called(TextField, tab.map(|t| t.doc.name()).unwrap_or_else(|| "Текст".into())).value(text).focused(w.focused && f.focus.is_none())
        }
        A::Sheet(answer) => Spec::named(Button, w.guard.as_ref().map_or("", |g| g.sheet.label(answer))),
        A::Bar(b) => bar(w, b),
        A::Field(which) => {
            let (role, name) = match (which, f.open) {
                (Focus::Query, Some(Mode::Line)) => (TextField, "Перейти к строке"),
                (Focus::Query, _) => (SearchField, "Найти"),
                (Focus::With, _) => (TextField, "Заменить на"),
            };
            let text = match which {
                Focus::Query => f.query.text(),
                Focus::With => f.with.text(),
            };
            Spec::called(role, name).value(text).focused(f.focus == Some(which))
        }
        A::Gutter | A::Scrollbar | A::Nothing => return None,
    })
}

fn bar(w: &EditorWindow, b: Bar) -> Spec {
    let f = &w.find;
    let toggle = |name: &str, on: bool| Spec::called(Role::Toggle, name).checked(on);
    match b {
        Bar::Case => toggle("Учитывать регистр", f.case),
        Bar::Word => toggle("Слово целиком", f.word),
        Bar::Regex => toggle("Регулярное выражение", f.regex),
        Bar::Replace => toggle("Заменять", f.replace),
        Bar::Next => Spec::called(Role::Button, "Следующее"),
        Bar::Prev => Spec::called(Role::Button, "Предыдущее"),
        Bar::Close => Spec::called(Role::Button, "Закрыть поиск"),
        Bar::ReplaceOne => Spec::named(Role::Button, "Заменить"),
        Bar::ReplaceAll => Spec::named(Role::Button, "Заменить все"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{dir, settle, window};
    use super::*;
    use crate::launch::Open;
    use crate::ui::tests::Mono;
    use nova_app::{App, Look, Mode as Theme};
    use std::time::Instant;

    fn draw(w: &mut EditorWindow) -> Vec<Prim> {
        let theme = crate::ui::tests::theme();
        let look = Look { size: (900.0, 560.0), theme: &theme, mode: Theme::Light, focused: true, scale: 1.0, now: Instant::now(), motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    #[test]
    fn the_tabs_and_the_text_are_there() {
        let d = dir("access");
        let (a, b) = (d.join("a.txt"), d.join("b.md"));
        std::fs::write(&a, "alpha beta\n").unwrap();
        std::fs::write(&b, "# b\n").unwrap();
        let mut w = window(vec![Open { path: a, line: None }, Open { path: b, line: None }], vec![]);
        settle(&mut w);
        let prims = draw(&mut w);
        let nodes = w.access_nodes(&prims);
        let tabs: Vec<&Node> = nodes.iter().filter(|n| n.role == Role::Tab).collect();
        assert_eq!(tabs.len(), 2, "{nodes:#?}");
        assert!(tabs.iter().any(|t| t.label.contains("a.txt")) && tabs.iter().any(|t| t.label.contains("b.md")));
        assert_eq!(tabs.iter().filter(|t| t.selected).count(), 1);
        let text = nodes.iter().find(|n| n.role == Role::TextField && n.key == "Text").expect("the text");
        let shown = &w.tabs[w.active].doc;
        assert_eq!(text.value.as_deref(), Some(shown.buf.rope().to_string().as_str()));
    }

    #[test]
    fn a_client_types_into_the_find_bar() {
        let d = dir("access-find");
        let a = d.join("a.txt");
        std::fs::write(&a, "alpha beta alpha\n").unwrap();
        let mut w = window(vec![Open { path: a, line: None }], vec![]);
        settle(&mut w);
        w.find.show(false, None, 0);
        let prims = draw(&mut w);
        let nodes = w.access_nodes(&prims);
        let find = nodes.iter().find(|n| n.label == "Найти").expect("the find field");
        assert_eq!(find.role, Role::SearchField);
        assert!(nodes.iter().any(|n| n.role == Role::Toggle && n.label == "Учитывать регистр" && n.checked == Some(false)));
        let mut cx = Cx::default();
        assert!(w.access_do(&mut cx, find, &Act::SetValue("alpha".into())));
        assert_eq!(w.find.query.text(), "alpha");
        assert_eq!(w.find.focus, Some(Focus::Query));
    }
}
