// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The disk image sheets (`.dsheet` of the mockup's `image` and `attach`):
//! the file field (the desktop's chooser behind «Выбрать…» at the footer's
//! left), how big an image gets and the room for it, what a restore
//! erases, the read-only toggle of an attach.

use super::controls::{field, FIELD_H};
use super::sheet::{Col, GAP};
use super::Act;
use crate::sheet::image::{ImageSheet, Kind, Stage};
use crate::sheet::{FieldId, Toggle};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{Icon, Tint};
use nova_theme::Color;

const PICK: &str = "Выбрать…";

/// The file field, as wide as the sheet.
fn path_row(c: &mut Col, s: &ImageSheet, m: &mut dyn Measure) {
    let r = RectF::new(c.x, c.y, c.w, FIELD_H);
    field(c.d, r, FieldId::Path, &s.path, s.editable(), s.problem.is_some(), false, "Путь к файлу", m);
    c.y += FIELD_H + 6.0;
}

/// Under the field: what is wrong in red, else `text`.
fn under(c: &mut Col, s: &ImageSheet, text: &str, m: &mut dyn Measure) {
    match (&s.problem, s.stage) {
        (Some(p), _) => {
            let red = c.d.danger();
            c.hint(p, red, m);
        }
        (None, Stage::Checking) => {
            let ink = c.d.ink2();
            c.hint("Проверяю файл…", ink, m);
        }
        (None, _) if text.is_empty() => c.y += GAP - 6.0,
        (None, _) => {
            let ink = c.d.ink2();
            c.hint(text, ink, m);
        }
    }
}

/// Draws image sheet `s` into the column.
pub(super) fn sheet(c: &mut Col, s: &ImageSheet, m: &mut dyn Measure) {
    let acc = c.d.acc;
    let pri = Tint::Accent(acc[1]);
    let place = if s.whole { "диске" } else { "разделе" };
    match (&s.kind, s.stage) {
        (Kind::Create(_), _) => {
            c.header(Icon::Image, acc, if s.whole { "Создать образ диска" } else { "Создать образ раздела" }, &s.about, m);
            c.label("Файл образа");
            path_row(c, s, m);
            let mut text = format!("Пустые места не записываются, поэтому образ займёт около {}. Нужно место на другом диске.", nova_words::size(s.estimate.max(5_000_000)));
            if let Some(free) = s.free {
                text.push_str(&format!(" Там свободно {}.", nova_words::size(free)));
            }
            under(c, s, &text, m);
            c.footer(Some((PICK, Act::PickFile)), &[("Отмена", Act::SheetCancel, Tint::Clear), (s.go(), Act::SheetNext, pri)], m);
        }
        (Kind::Restore(_), Stage::Confirm) => {
            let red = [Color::hex(0xF28C9C), c.d.danger()];
            let about = format!("Образ «{}» · {}", s.file_name(), nova_words::size(s.image.unwrap_or(0)));
            c.header(Icon::Alert, red, &format!("Стереть {}?", s.what), &about, m);
            let mut text = format!("{} Всё на {place} заменится содержимым образа без возможности восстановления.", s.data);
            if let Some(rest) = s.rest() {
                text.push(' ');
                text.push_str(&rest);
            }
            c.para(&text, m);
            let danger = Tint::Accent(c.d.danger());
            c.footer(Some(("Назад", Act::SheetBack)), &[("Отмена", Act::SheetCancel, Tint::Clear), (s.go(), Act::SheetNext, danger)], m);
        }
        (Kind::Restore(_), _) => {
            c.header(Icon::Restore, acc, if s.whole { "Восстановить диск из образа" } else { "Восстановить раздел из образа" }, &s.about, m);
            c.label("Файл образа");
            path_row(c, s, m);
            let text = format!("Образ запишется поверх всего, что есть на {place}. Подойдёт образ не больше {}.", nova_words::size(s.room));
            under(c, s, &text, m);
            c.footer(Some((PICK, Act::PickFile)), &[("Отмена", Act::SheetCancel, Tint::Clear), (s.go(), Act::SheetNext, pri)], m);
        }
        (Kind::Attach, _) => {
            c.header(Icon::Image, acc, "Подключить образ", ".img, .iso — как отдельный диск", m);
            c.label("Файл");
            path_row(c, s, m);
            under(c, s, "", m);
            c.option("Только чтение", "Образ останется неизменным.", s.read_only, Toggle::ReadOnly, None, m);
            c.footer(Some((PICK, Act::PickFile)), &[("Отмена", Act::SheetCancel, Tint::Clear), (s.go(), Act::SheetNext, pri)], m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{body, pixels::Pixels, FieldSpots, Frame, Marks};
    use super::*;
    use crate::model::{select, Selection};
    use crate::motion::{Motion, Want};
    use crate::sheet::Sheet;
    use nova_disks::fake::server;
    use nova_disks::ObjectId;
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};
    use std::time::Instant;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// The acts and texts of the body under `sheet`, over the Seagate.
    fn drawn(sheet: &Sheet) -> (Vec<Act>, Vec<String>) {
        let snap = server();
        let rows = select::rows(&snap, &[]);
        let mut sel = Selection::default();
        sel.choose(rows[1].1.clone());
        let shown = sel.show(&snap, &[]).unwrap();
        let mut motion = Motion::default();
        motion.frame(Instant::now(), false, Want { sheet: true, ..Want::default() });
        let busy = |_: &ObjectId| false;
        let speed = crate::speed::Speed::with_dir(std::sync::Arc::new(nova_disks::bench::Unsupported), None, None, || {});
        let aliases = nova_disks::alias::Aliases::default();
        let frame = Frame { snap: &snap, shown: Some(&shown), rows: &rows, images: &[], target: sel.target.as_ref(), unavailable: None, read: true, busy: &busy, speed: &speed, aliases: &aliases, sheet: Some(sheet), menu: false, toast: None, motion: &motion, scroll: 0.0 };
        let (mut fields, mut pixels) = (FieldSpots::default(), Pixels::default());
        let marks = Marks { hover: None, pressed: &[], plates: &mut Default::default(), fields: &mut fields, pixels: &mut pixels, focused: true, scale: 1.0 };
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let b = body(&frame, marks, (1140.0, 678.0), &theme, Mode::Light, &mut Mono);
        let texts = b.prims.iter().filter_map(|p| if let nova_app::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
        (b.hits.into_iter().map(|h| h.act).collect(), texts)
    }

    #[test]
    fn the_create_sheet_has_its_file_chooser_and_estimate() {
        let snap = server();
        let sea = &snap.drives[1];
        let (acts, texts) = drawn(&Sheet::Image(ImageSheet::create(&snap, sea, None)));
        for want in [Act::Field(FieldId::Path), Act::PickFile, Act::SheetNext, Act::SheetCancel] {
            assert!(acts.contains(&want), "{want:?}");
        }
        assert!(texts.iter().any(|t| t == "Создать образ диска"));
        assert!(texts.iter().any(|t| t.starts_with("Пустые места не записываются")));
    }

    #[test]
    fn attach_toggles_read_only_and_a_restore_confirms_in_red() {
        let (acts, texts) = drawn(&Sheet::Image(ImageSheet::attach()));
        assert!(acts.contains(&Act::Toggle(Toggle::ReadOnly)) && acts.contains(&Act::PickFile));
        assert!(texts.iter().any(|t| t == "Подключить"));
        let snap = server();
        let mut r = ImageSheet::restore(&snap, &snap.drives[2], None);
        r.stage = Stage::Confirm;
        r.image = Some(1 << 30);
        let (acts, texts) = drawn(&Sheet::Image(r));
        assert!(acts.contains(&Act::SheetBack) && !acts.contains(&Act::PickFile), "no file field in the confirmation");
        assert!(texts.iter().any(|t| t.starts_with("Стереть весь диск")));
    }
}
