// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Фокус: «Выкл.» and the modes of «Фокус» as the control
//! centre's sheet has them, segments of one row, and what a mode does: any
//! of them hides the Помощник's banners that need nothing of the person
//! (`nova_agent_shell::notices`); the modes differ only by name and icon.

use super::super::control::focus_label;
use super::*;
use nova_settings::{FocusAction, FocusModel};
use nova_system::FocusMode;

/// Фокус in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Фокус"
    }
    fn words(&self) -> &'static str {
        "фокус не беспокоить уведомления работа сон личное focus dnd do not disturb"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Фокус", "Не беспокоить и другие режимы")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Moon, a.focus_on)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Не беспокоить", "Работа", "Сон", "Личное"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        FocusModel { mode: Some(FocusMode::Work) }.into()
    }
}

impl From<FocusModel> for SettingsView<'_> {
    fn from(v: FocusModel) -> Self {
        SettingsView::new(section::FOCUS, v)
    }
}

/// What a mode on does, and what off leaves: the same for every mode.
fn sub(on: bool) -> &'static str {
    if on {
        "Баннеры Помощника «готово» и «ошибка» скрыты; вопросы и разрешения агентов видны"
    } else {
        "Все уведомления Помощника показываются"
    }
}

const NOTES: [&str; 3] = [
    "Те же режимы, что в пункте управления: любой скрывает новости, которые ничего от вас не ждут.",
    "Агент, который ждёт ответа или разрешения, виден и в режиме: иначе он ждал бы молча.",
    "Режимы пока различаются только названием и значком в панели.",
];

impl Body for FocusModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let mut g = Group::new(c, "set-focus-group", area.x, area.y, area.w);
        let labels: Vec<&str> = std::iter::once("Выкл.").chain(FocusMode::ALL.into_iter().map(|mode| focus_label(mode).1)).collect();
        let chosen = self.mode.and_then(|on| FocusMode::ALL.iter().position(|m| *m == on)).map_or(0, |i| i + 1);
        let action = |i: usize| FocusAction::Mode(i.checked_sub(1).map(|k| FocusMode::ALL[k])).into();
        let segments = Trail::Segments { items: one_of(&labels, chosen), tint: Tint::Accent(c.accent()[1]), checks: false, action: &action };
        let icon = self.mode.map_or(Icon::Moon, |on| focus_label(on).0);
        g.row(c, Row::new("set-focus-mode", "Режим", sub(self.mode.is_some()), segments).icon(icon, c.input.theme.accent.focus_on), m);
        let end = g.end(c);
        c.footnotes(area.x, end, area.w, area.y + area.h, &NOTES, m);
    }
}

impl PageAction for FocusAction {
    fn access(&self, _backdrop: bool) -> Option<AccessRow> {
        match self {
            FocusAction::Mode(_) => drawn(Role::Radio, "Режим"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn a_segment_for_off_and_each_mode_and_the_caption_says_what_it_does() {
        let t = theme();
        let s = scene(&t, view(section::FOCUS));
        let acts: Vec<Action> = s.hits.iter().map(|h| h.action.clone()).collect();
        assert!(acts.contains(&FocusAction::Mode(None).into()), "«Выкл.»");
        for mode in FocusMode::ALL {
            assert!(acts.contains(&FocusAction::Mode(Some(mode)).into()), "{mode:?}");
        }
        assert!(texts(&s).contains(&sub(true)), "Работа is on");
        let off = scene(&t, FocusModel { mode: None }.into());
        assert!(texts(&off).contains(&sub(false)));
    }
}
