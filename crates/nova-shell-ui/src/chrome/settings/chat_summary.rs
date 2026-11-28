// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник → «Итог чата»: the text a chat's «Итог» is asked with. A field
//! of several lines holds the user's own text — empty, the built-in one
//! runs — with «Взять встроенный» (the built-in text into the field, to
//! change from there) and «Сбросить» (the user's text goes) under it.

use super::*;
use crate::chrome::field::geo as field;
use nova_settings::SummaryModel;

/// «Итог чата» in the registry.
pub struct Page;

/// Lines of the field.
pub const LINES: usize = 10;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Итог чата"
    }
    fn words(&self) -> &'static str {
        "итог чата пересказ сводка промпт промт summary prompt вердикт можно закрывать"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Итог чата", "Что спрашивает кнопка «Итог» в шапке чата")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.rose)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Свой промпт", "Сбросить"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        SummaryModel { prompt: nova_settings::Field { text: "Коротко и списком.".into(), ..Default::default() }, own: true }.into()
    }
}

impl From<SummaryModel> for SettingsView<'_> {
    fn from(v: SummaryModel) -> Self {
        SettingsView::new(section::SUMMARY, v)
    }
}

impl Body for SummaryModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w, bottom) = (area.x, area.w, area.y + area.h);
        let y = c.group_title(x, area.y, "Промпт");
        let mut g = Group::new(c, "set-summary", x, y, w);
        let sub = if self.own { "Ваш текст: итог спрашивают им" } else { "Пусто — работает встроенный" };
        let h = field::height(LINES);
        let placed = g.row(c, Row::new("set-summary-row", "Свой промпт", sub, Trail::Space(g.width(), h)).icon(Icon::Edit, c.input.theme.accent.rose), m);
        let placeholder = "Пусто — встроенный промпт: вводный абзац в одно–три предложения, «Сделано», «Проблемы», «Дальше» и вердикт «можно ли закрывать»";
        let view = FieldView { placeholder, ..FieldView::of(&self.prompt) };
        c.field("set-summary-prompt", placed.control, &view, LINES, &|at| Action::from(SpeechAction::Caret(FieldId::SummaryPrompt, at)), m);
        let y = g.end(c);
        let mut buttons = vec![(Tint::Clear, "Взять встроенный за основу", Action::from(AssistantAction::SummaryBuiltIn))];
        if self.own {
            buttons.push((Tint::Clear, "Сбросить", Action::from(AssistantAction::SummaryReset)));
        }
        c.button_row("set-summary-btn", x + w, y + 8.0, Size::S, &buttons, m);
        let notes = [
            "Итог делает служебная модель из «Ролей». Новый текст действует со следующего итога.",
            "Карточка читает вид встроенного: абзац, разделы «## …» и строку «VERDICT: close, wait или open».",
        ];
        c.footnotes(x, y + 8.0 + Size::S.height(), w, bottom, &notes, m);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::agents::tests::actions;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn the_field_takes_the_caret_and_reset_shows_only_for_the_users_text() {
        let t = theme();
        let s = scene(&t, SummaryModel::default().into());
        let acts = actions(&s);
        assert!(acts.iter().any(|a| matches!(a, Action::Settings(SettingsAction::Speech(SpeechAction::Caret(FieldId::SummaryPrompt, _))))));
        assert!(acts.contains(&AssistantAction::SummaryBuiltIn.into()));
        assert!(!acts.contains(&AssistantAction::SummaryReset.into()), "nothing to reset");
        assert!(texts(&s).iter().any(|t| t.starts_with("Пусто — встроенный промпт")), "{:?}", texts(&s));
        let own = SummaryModel { prompt: nova_settings::Field { text: "Только список.".into(), ..Default::default() }, own: true };
        let s = scene(&t, own.into());
        assert!(actions(&s).contains(&AssistantAction::SummaryReset.into()));
        assert!(texts(&s).contains(&"Только список."));
        let field = plate(&s, "set-summary-prompt").unwrap();
        assert!(field.h >= field::height(LINES) - 0.5, "{field:?}");
    }

    #[test]
    fn a_long_text_stays_one_place_and_fits_a_line_of_the_socket() {
        // Each letter of the field is a place to press; told to the
        // compositor one by one, a page of text broke the link (the line
        // limit of the control socket).
        let t = theme();
        let text = "Длинный промпт итога, строка за строкой. ".repeat(60);
        let own = SummaryModel { prompt: nova_settings::Field { text, ..Default::default() }, own: true };
        let s = scene(&t, own.into());
        let hits = crate::chrome::access::app_hits(&s);
        let fields: Vec<_> = hits.iter().filter(|h| h.action.contains("SummaryPrompt")).collect();
        assert_eq!(fields.len(), 1, "the field is one place");
        let plate = plate(&s, "set-summary-prompt").unwrap();
        assert!(fields[0].h as f32 >= plate.h - 30.0, "all of it: {:?} of {plate:?}", fields[0]);
        let line = nova_ipc::to_line(&nova_ipc::Request::AppHits { app_id: "nova-settings".into(), hits });
        assert!(line.len() < nova_ipc::MAX_LINE, "{} bytes", line.len());
    }
}
