// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Диски» window for screen readers and agents: what each of its
//! actions is to a person ([`spec`], one row per action), and the text a
//! client may put in a sheet's fields.

use super::DisksWindow;
use crate::sheet::{Choice, FieldId, Sheet, Toggle};
use crate::ui::Act as A;
use nova_app::{
    access::{from_hits, words_in, Act, Node, Role, Spec},
    Cx, Prim, RectF,
};

impl DisksWindow {
    pub(super) fn access_nodes(&self, drawn: &[Prim]) -> Vec<Node> {
        let hits: Vec<(RectF, &A)> = self.hits.iter().map(|h| (h.rect, &h.act)).collect();
        let sheet = self.sheet.as_ref().filter(|_| self.sheet_open);
        let mut nodes = from_hits(&hits, drawn, |a| spec(self, sheet, a));
        // A field holds what is drawn in it.
        for n in nodes.iter_mut().filter(|n| n.role == Role::TextField) {
            n.value = Some(words_in(drawn, n.rect));
        }
        nodes
    }

    /// A sheet field's text from a client; the rest is a click at the centre.
    pub(super) fn access_do(&mut self, cx: &mut Cx, node: &Node, act: &Act) -> bool {
        let Act::SetValue(text) = act else { return false };
        let Some(A::Field(id)) = self.hits.iter().find(|h| format!("{:?}", h.act) == node.key).map(|h| h.act.clone()) else { return false };
        let Some(fields) = self.live_sheet().and_then(|s| s.editing()) else { return false };
        fields.set_focus(id);
        *fields.field_mut(id) = nova_edit::Field::new(text);
        cx.redraw();
        true
    }
}

/// What an action of the window is to a person; `None` for the places
/// that only take the pointer (a panel, the backdrop of a sheet).
fn spec(w: &DisksWindow, sheet: Option<&Sheet>, a: &A) -> Option<Spec> {
    use Role::*;
    Some(match a {
        A::Row(t) => Spec::new(ListItem).selected(w.sel.target.as_ref() == Some(t)),
        A::Piece(_) | A::Holder(_) => Spec::named(ListItem, "Раздел"),
        A::More => Spec::called(Button, "Действия с диском"),
        A::Menu(_) => Spec::new(MenuItem),
        A::Mount => Spec::named(Button, "Смонтировать"),
        A::Unmount => Spec::named(Button, "Отключить"),
        A::Check => Spec::named(Button, "Проверить…"),
        A::Format => Spec::named(Button, "Стереть…"),
        A::Resize => Spec::named(Button, "Изменить размер…"),
        A::Rename => Spec::named(Button, "Переименовать…"),
        A::Title => Spec::new(Heading),
        A::Ask => Spec::called(Button, "Спросить Помощника, что занимает место"),
        A::Open => Spec::named(Button, "Открыть"),
        A::Partition => Spec::named(Button, "Разметить диск…"),
        A::NewPartition => Spec::named(Button, "Создать раздел…"),
        A::CancelJob(_) => Spec::named(Button, "Отменить"),
        A::Attach => Spec::named(Button, "Подключить образ…"),
        A::PickFile => Spec::named(Button, "Выбрать…"),
        A::Smart => Spec::named(Button, "Подробнее"),
        A::Bench => Spec::named(Button, "Измерить"),
        A::BenchStop => Spec::named(Button, "Остановить"),
        A::Slide(_) => Spec::called(Slider, "Новый размер"),
        A::SheetCancel => Spec::named(Button, "Отмена"),
        A::SheetNext => Spec::named(Button, "Продолжить"),
        A::SheetBack => Spec::named(Button, "Назад"),
        A::SelfTest => Spec::named(Button, "Короткий тест"),
        A::SmartUpdate => Spec::named(Button, "Считать"),
        A::Choose(c) => Spec::new(Radio).selected(chosen(sheet, *c)),
        A::Toggle(t) => toggle(sheet, *t),
        A::Field(id) => field(sheet, *id),
        A::Why(why) => Spec::named(Button, why.clone()).disabled(true),
        A::Dismiss | A::Nothing => return None,
    })
}

fn chosen(sheet: Option<&Sheet>, c: Choice) -> bool {
    match (sheet, c) {
        (Some(Sheet::Format(f) | Sheet::Partition(f)), Choice::Table(i)) => f.table == i,
        (Some(Sheet::Format(f) | Sheet::Partition(f)), Choice::Fs(i)) => f.fs == i,
        _ => false,
    }
}

fn toggle(sheet: Option<&Sheet>, t: Toggle) -> Spec {
    let name = match t {
        Toggle::Erase => "Затереть данные",
        Toggle::Encrypt => "Зашифровать",
        Toggle::Repair => "Исправлять найденное",
        Toggle::ReadOnly => "Только чтение",
        Toggle::Write => "Проверять запись",
    };
    let on = match (sheet, t) {
        (Some(Sheet::Format(f) | Sheet::Partition(f)), Toggle::Erase) => f.erase,
        (Some(Sheet::Format(f) | Sheet::Partition(f)), Toggle::Encrypt) => f.encrypt,
        (Some(Sheet::Check { repair, .. }), Toggle::Repair) => *repair,
        (Some(Sheet::Image(s)), Toggle::ReadOnly) => s.read_only,
        (Some(Sheet::Bench(b)), Toggle::Write) => b.write && b.no_write.is_none(),
        _ => false,
    };
    Spec::called(Role::Switch, name).checked(on)
}

fn field(sheet: Option<&Sheet>, id: FieldId) -> Spec {
    let (role, name) = match id {
        FieldId::Name => (Role::TextField, "Имя"),
        FieldId::Pass => (Role::PasswordField, "Пароль"),
        FieldId::Path => (Role::TextField, "Файл образа"),
        FieldId::Size => (Role::TextField, "Размер"),
        FieldId::PartName => (Role::TextField, "Имя раздела"),
    };
    let focused = match sheet {
        Some(Sheet::Format(f) | Sheet::Partition(f)) => f.focus == id,
        _ => false,
    };
    Spec::called(role, name).focused(focused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::act::tests::window;
    use nova_app::{App, Look, Measure, Mode, Theme};

    struct M;
    impl Measure for M {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn drawn(w: &mut DisksWindow) -> Vec<Prim> {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let look = Look { size: (1100.0, 720.0), theme: &theme, mode: Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: false, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut M, &mut out);
        out
    }

    #[test]
    fn the_drives_and_the_main_buttons_are_there() {
        let mut w = window();
        let prims = drawn(&mut w);
        let nodes = w.access_nodes(&prims);
        let rows: Vec<&Node> = nodes.iter().filter(|n| n.role == Role::ListItem && n.key.starts_with("Row")).collect();
        assert!(rows.len() >= 2, "a row per drive: {nodes:#?}");
        assert!(rows.iter().all(|r| !r.label.is_empty()), "rows say their drive's name");
        assert_eq!(rows.iter().filter(|r| r.selected).count(), 1, "the drive shown is chosen");
        assert!(nodes.iter().any(|n| n.label == "Действия с диском" && n.role == Role::Button));
        assert!(nodes.iter().any(|n| n.role == Role::Button && n.label.contains("Подключить образ")));
    }

    #[test]
    fn the_format_sheet_has_its_choices_switches_and_name() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].id.clone();
        w.act(&mut cx, A::Row(crate::model::Target::Drive(sea)));
        w.act(&mut cx, A::Format);
        let prims = drawn(&mut w);
        let nodes = w.access_nodes(&prims);
        let name = nodes.iter().find(|n| n.label == "Имя").expect("the name field");
        assert_eq!(name.role, Role::TextField);
        assert!(name.focused);
        assert!(nodes.iter().any(|n| n.role == Role::Switch && n.label == "Зашифровать" && n.checked == Some(false)));
        assert_eq!(nodes.iter().filter(|n| n.role == Role::Radio && n.selected && n.key.starts_with("Choose(Fs")).count(), 1);
        assert!(w.access_do(&mut cx, name, &Act::SetValue("Архив".into())));
        let Some(Sheet::Format(f)) = &w.sheet else { panic!("the sheet stays") };
        assert_eq!(f.name.text(), "Архив");
    }
}
