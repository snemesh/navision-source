// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Диктовка → «Словарь»: words dictation should know —
//! how each is written and how it is heard («Novision» ← «на Vision») —
//! listed with a button to remove each, and two fields to add one. It
//! opens as a page inside the section from the «Словарь» row, «Диктовка ›
//! Словарь» in the title band ([`subpage`]); the list may be long, so it
//! takes the whole height and shows the newest words that fit.

use super::*;

/// The dictionary as the compositor keeps it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DictView<'a> {
    /// Shown in place of the section.
    pub open: bool,
    /// Each word and how it is heard (spellings joined), oldest first.
    pub rows: &'a [(String, String)],
    pub word: FieldView<'a>,
    pub heard: FieldView<'a>,
    /// What the last change did, or a hint.
    pub note: &'a str,
}

impl PageAction for DictAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            DictAction::Open => drawn(Role::Button, "Словарь"),
            DictAction::Close => drawn(Role::Button, "Закрыть"),
            DictAction::Add => drawn(Role::Button, "Добавить"),
            DictAction::Remove(_) => fixed(Role::Button, "Удалить слово"),
        }
    }
}

/// Height of a word's row: it has a subtitle (`Group::row` lays it at `row::H_SUB`; 52 here let the list run over
/// its footnotes).
const ROW: f32 = row::H_SUB;

/// The «Словарь» row of the section: how many words, and the way in.
pub(super) fn entry(c: &mut Ctx, g: &mut Group, v: &DictView, m: &mut dyn Measure) {
    let n = v.rows.len();
    let sub = match n {
        0 => "Свои слова и как они слышатся: названия, имена, термины".to_string(),
        _ => format!("{n} {} — пишутся так, как вы задали", nova_words::plural(n, WORDS)),
    };
    let label = "Открыть";
    let bw = c.button_width(Size::M, label, m);
    let placed = g.row(c, Row::new("set-vox-dict", "Словарь", &sub, Trail::Space(bw, Size::M.height())).icon(Icon::Keyboard, c.input.theme.accent.peach), m);
    let action = Action::from(DictAction::Open);
    let b = nova_paint::Button::new(label, Size::M).hovered(c.hovered(placed.control, &action));
    c.button("set-vox-dict-open", placed.control.x, placed.control.y, b, m);
    c.hits.push(Hit { rect: placed.rect, action });
}

/// The dictionary as a page inside Диктовка: «Диктовка › Словарь» in the
/// title band, whose «Диктовка» (and «‹») closes it.
pub(super) fn subpage() -> Subpage<'static> {
    Subpage { title: "Словарь", lead: "Как писать слова, которые плохо слышно", up: DictAction::Close.into() }
}

/// The dictionary in place of the section, inside `area`.
pub(super) fn section(c: &mut Ctx, v: &DictView, area: RectF, m: &mut dyn Measure) {
    let (mx, mw, bottom) = (area.x, area.w, area.y + area.h);

    // The new word: two fields and «Добавить».
    let y = c.group_title(mx, area.y, "Новое слово");
    let add = Action::from(DictAction::Add);
    let label = "Добавить";
    let aw = c.button_width(Size::M, label, m);
    let gap = nova_paint::button::ROW_GAP;
    let pad = row::PAD;
    let fw = ((mw - 2.0 * pad - aw - 2.0 * gap) / 2.0).max(80.0);
    let h = field::geo::H;
    let mut g = Group::new(c, "dict-new", mx, y, mw);
    let placed = g.row(c, Row::new("dict-new-row", "", "", Trail::Space(mw - 2.0 * pad, h)), m);
    // Centred in the row (a row without a title keeps its height).
    let fy = placed.rect.y + (placed.rect.h - h) / 2.0;
    let fx = mx + pad;
    c.field("dict-word", RectF::new(fx, fy, fw, h), &v.word, 1, &|at| Action::from(SpeechAction::Caret(FieldId::DictWord, at)), m);
    c.field("dict-heard", RectF::new(fx + fw + gap, fy, fw, h), &v.heard, 1, &|at| Action::from(SpeechAction::Caret(FieldId::DictHeard, at)), m);
    let ax = fx + 2.0 * (fw + gap);
    let b = nova_paint::Button::new(label, Size::M).tint(Tint::Accent(c.accent()[1])).hovered(c.hovered(RectF::new(ax, fy, aw, Size::M.height()), &add));
    let rect = c.button("dict-add", ax, fy + (h - Size::M.height()) / 2.0, b, m);
    c.hits.push(Hit { rect, action: add });
    let y = g.end(c);

    // The words, newest first, as many as fit above the footnotes.
    let notes = 3.0 * 20.0 + 12.0;
    let y = c.group_title(mx, y + row::GROUP_GAP, "Слова");
    let room = ((bottom - notes - y) / ROW).floor().max(0.0) as usize;
    let shown: Vec<(usize, &(String, String))> = v.rows.iter().enumerate().rev().take(room).collect();
    let y = if shown.is_empty() {
        y
    } else {
        let mut g = Group::new(c, "dict-words", mx, y, mw);
        let label = "Удалить";
        let dw = c.button_width(Size::S, label, m);
        for (i, (word, heard)) in &shown {
            let sub = if heard.is_empty() { "только подсказка распознаванию".to_string() } else { format!("слышится как: {heard}") };
            let placed = g.row(c, Row::new(&format!("dict-word-{i}"), word, &sub, Trail::Space(dw, Size::S.height())), m);
            let remove = Action::from(DictAction::Remove(*i));
            let b = nova_paint::Button::new(label, Size::S).tint(Tint::Clear).hovered(c.hovered(placed.control, &remove));
            let rect = c.button(format!("dict-remove-{i}"), placed.control.x, placed.control.y, b, m);
            c.hits.push(Hit { rect, action: remove });
        }
        g.end(c)
    };
    let hidden = v.rows.len() - shown.len();
    let more = if hidden > 0 { format!("Ещё {hidden} {} не поместились — они тоже работают.", nova_words::plural(hidden, WORDS)) } else { String::new() };
    let hint = if v.rows.is_empty() { "Слева — как писать, справа — как оно слышится, через запятую: «на Vision, нова вижн»." } else { "Слова уходят в Soniox подсказкой, а услышанное заменяется на написание." };
    let lines = [hint, if v.note.is_empty() { "Работает со следующей записи: в диктовке и в «Разговоре» Помощника." } else { v.note }, more.as_str()];
    c.footnotes(mx, y, mw, bottom, &lines, m);
}

/// «слово», «слова», «слов».
const WORDS: [&str; 3] = ["слово", "слова", "слов"];

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn rows(n: usize) -> &'static [(String, String)] {
        Box::leak((0..n).map(|i| (format!("Слово{i}"), format!("слово {i}"))).collect::<Vec<_>>().into_boxed_slice())
    }

    fn with(rows: &'static [(String, String)], open: bool) -> SettingsView<'static> {
        super::super::voice::tests::sample(DictView { open, rows, ..Default::default() }).into()
    }

    #[test]
    fn the_section_has_a_way_into_the_dictionary() {
        let t = theme();
        let s = scene(&t, with(rows(3), false));
        assert!(texts(&s).contains(&"Словарь") && texts(&s).iter().any(|t| t.starts_with("3 слова")));
        assert!(s.hits.iter().any(|h| h.action == Action::from(DictAction::Open)));
        assert!(!s.hits.iter().any(|h| h.action == Action::from(DictAction::Add)), "closed: no fields");
    }

    #[test]
    fn open_it_lists_the_words_with_fields_to_add_one() {
        let t = theme();
        let r: &'static [(String, String)] = Box::leak(vec![("Novision".to_string(), "на Vision, нова вижн".to_string())].into_boxed_slice());
        let s = scene(&t, with(r, true));
        let words = texts(&s);
        assert!(words.contains(&"Novision") && words.contains(&"слышится как: на Vision, нова вижн"), "{words:?}");
        let actions: Vec<Action> = s.hits.iter().map(|h| h.action.clone()).collect();
        assert!(actions.contains(&Action::from(DictAction::Add)) && actions.contains(&Action::from(DictAction::Remove(0))) && actions.contains(&Action::from(DictAction::Close)));
        assert!(actions.iter().any(|a| matches!(a, Action::Settings(SettingsAction::Speech(SpeechAction::Caret(FieldId::DictWord, _))))));
        assert!(actions.iter().any(|a| matches!(a, Action::Settings(SettingsAction::Speech(SpeechAction::Caret(FieldId::DictHeard, _))))));
        assert!(!words.contains(&"Soniox"), "the section's groups are not drawn under it");
    }

    #[test]
    fn a_long_list_shows_the_newest_that_fit_and_counts_the_rest() {
        let t = theme();
        let s = scene_on(&t, (1920.0, 1080.0), with(rows(60), true));
        let words = texts(&s);
        assert!(words.contains(&"Слово59"), "the newest first");
        assert!(!words.contains(&"Слово0"));
        assert!(words.iter().any(|w| w.starts_with("Ещё ") && w.contains("не поместились")), "{words:?}");
        let list = plate(&s, "dict-words").unwrap();
        assert!(list.y + list.h <= floor(&s), "{list:?}");
    }
}
