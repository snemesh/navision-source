// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Роли: who does which work — a row per role (new
//! chats, the voice, its tasks, their subagents, the names of chats, the
//! quick voice) with
//! four pop-up buttons ([`super::picker`]) under captions, beside the
//! role or, when one row has no room for them, under every role: the agent it
//! runs on, the model, the effort and the fallback agent. A choice the
//! role does not have (the subagents' agent is their task's, the service
//! model falls back to the chat's) is said in words in its place. The mockup developer chose, 2026-11-07.

use super::picker::{self, pk};
use super::*;
use nova_settings::roles::Choice;
use nova_settings::{RolePick, RolesAction, RolesModel};

/// Роли in the registry.
pub struct Page;

/// Each column: what it chooses and its caption.
const COLUMNS: [(RolePick, &str); 4] =
    [(RolePick::Agent, "Агент"), (RolePick::Model, "Модель"), (RolePick::Effort, "Усилие"), (RolePick::Fallback, "Запасной")];
/// Between the buttons of a row.
const GAP: f32 = 8.0;
const NOTES: [&str; 5] = [
    "Запасной агент берёт работу, когда у основного кончился лимит подписки или её убрали.",
    "Подзадачи работают на агенте своей задачи.",
    "Служебная модель без своей подписки работает на подписке чата.",
    "Быстрый голос в разговоре сразу говорит короткую фразу, пока голос думает; по умолчанию — Haiku.",
    "Новый выбор — со следующего запуска агента. У сервера модель своя.",
];

impl Section for Page {
    fn name(&self) -> &'static str {
        "Роли"
    }
    fn words(&self) -> &'static str {
        "роли роль кто делает агент модель усилие запасной резервный fallback чаты голос диспетчер задачи подзадачи \
         названия чатов быстрый голос живая фраза subagent roles"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Роли", "Кто какую работу делает")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Spark, a.focus_on)
    }
    /// In Settings, a page of Помощник; its own window lists it.
    fn items(&self) -> &'static [&'static str] {
        &["Чаты", "Голос", "Диспетчер", "Задачи голоса", "Подзадачи", "Служебная модель", "Быстрый голос"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::model().into()
    }
}

impl From<RolesModel> for SettingsView<'_> {
    fn from(v: RolesModel) -> Self {
        SettingsView::new(section::ROLES, v)
    }
}

impl PageAction for RolesAction {
    fn access(&self, backdrop: bool) -> Option<AccessRow> {
        match self {
            RolesAction::Menu(_, pick) => drawn(Role::Button, caption(*pick)),
            RolesAction::Pick(..) => drawn(Role::MenuItem, "Вариант"),
            RolesAction::CloseMenu if backdrop => None,
            RolesAction::CloseMenu => drawn(Role::Button, "Закрыть"),
        }
    }
    fn pressable(&self) -> bool {
        !matches!(self, RolesAction::Pick(..))
    }
}

fn caption(pick: RolePick) -> &'static str {
    COLUMNS.iter().find(|(p, _)| *p == pick).map_or("", |(_, c)| c)
}

impl Body for RolesModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w, bottom) = (area.x, area.w, area.y + area.h);
        // Every column as wide as its widest choice, beside the roles when
        // all fit there; else all under them, sharing the row's width.
        let mut room = |pick| {
            let choices = self.rows.iter().map(|r| Choice::of(r, pick)).filter(|ch| !ch.fixed);
            choices.map(|ch| picker::width(c, &ch.items, m)).fold(pk::MIN_COL, f32::max)
        };
        let mut widths: Vec<f32> = COLUMNS.iter().map(|(pick, _)| room(*pick)).collect();
        let title_y = area.y;
        let natural = widths.iter().sum::<f32>() + GAP * 3.0;
        let beside = Group::new(c, "set-roles-fit", x, title_y, w);
        let beside = self.rows.iter().all(|r| beside.fits_beside(c, &r.title, &r.sub, natural, m));
        // Under the roles the first caption is where the title would be.
        let y = c.group_title(x, title_y, if beside { "Кто делает" } else { "" });
        let mut g = Group::new(c, "set-roles-all", x, y, w);
        if !beside {
            let each = (w - 2.0 * row::PAD - 3.0 * GAP) / 4.0;
            widths = vec![each; COLUMNS.len()];
        }
        let space = widths.iter().sum::<f32>() + GAP * 3.0;
        // The captions over their columns.
        let caption_st = c.ts(12.0, 500, c.text2());
        let mut cx = x + w - row::PAD - space;
        for ((_, text), cw) in COLUMNS.iter().zip(&widths) {
            c.text((cx + pk::PAD, title_y + (row::HEAD.0 - 13.0 * 1.3) / 2.0 + 1.0), *text, caption_st);
            cx += cw + GAP;
        }
        let mut anchors = Vec::with_capacity(self.rows.len());
        for (i, r) in self.rows.iter().enumerate() {
            let id = format!("set-roles-{i}");
            let row = Row::new(&id, &r.title, &r.sub, Trail::Space(space, pk::H)).under(!beside);
            let at = g.row(c, row, m).control;
            let mut bx = at.x + at.w - space;
            let mut row_anchors = Vec::with_capacity(COLUMNS.len());
            for ((pick, _), cw) in COLUMNS.iter().zip(&widths) {
                let rect = RectF::new(bx, at.y, *cw, pk::H);
                let open = self.menu == Some((i, *pick));
                cell(c, &format!("set-roles-{i}-{pick:?}"), rect, Choice::of(r, *pick), open, RolesAction::Menu(i, *pick).into(), m);
                row_anchors.push(rect);
                bx += cw + GAP;
            }
            anchors.push(row_anchors);
        }
        let y = g.end(c);
        c.footnotes(x, y, w, bottom, &NOTES, m);
        // The open menu, over everything else of the page.
        if let Some((i, pick)) = self.menu {
            let column = COLUMNS.iter().position(|(p, _)| *p == pick);
            if let (Some(r), Some(anchor)) = (self.rows.get(i), column.and_then(|col| anchors.get(i).and_then(|a| a.get(col)))) {
                let choice = Choice::of(r, pick);
                let pick_at = move |at| RolesAction::Pick(i, pick, at).into();
                picker::list(c, &format!("set-roles-menu-{i}"), *anchor, (&choice.items, choice.chosen), &pick_at, RolesAction::CloseMenu.into(), m);
            }
        }
    }
}

/// A choice in its column: a pop-up button, or its words when it is fixed.
fn cell(c: &mut Ctx, id: &str, r: RectF, choice: &Choice, open: bool, action: Action, m: &mut dyn Measure) {
    if !choice.fixed {
        return picker::button(c, id, r, choice.label(), open, action, m);
    }
    let st = c.ts(13.0, 400, c.text2());
    let text = m.ellipsize(choice.label(), r.w - pk::PAD, &st);
    c.text((r.x + pk::PAD, r.y + (r.h - 13.0 * 1.3) / 2.0), text, st);
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;
    use nova_settings::roles::RoleRow;

    fn pick(items: &[&str], chosen: usize) -> Choice {
        Choice { items: items.iter().map(|s| s.to_string()).collect(), chosen, fixed: false }
    }

    pub(in super::super) fn model() -> RolesModel {
        let agents = ["По умолчанию", "Claude", "Claude · Рабочая", "Local agent"];
        let fallbacks = ["Нет", "Claude", "Claude · Рабочая", "Local agent"];
        let row = |title: &str, sub: &str, agent, fallback| RoleRow {
            title: title.into(),
            sub: sub.into(),
            agent,
            model: pick(&["По умолчанию", "Opus", "Sonnet"], 1),
            effort: pick(&["По умолчанию", "Высокое"], 0),
            fallback,
        };
        RolesModel {
            rows: vec![
                row("Чаты", "Новые чаты Помощника", pick(&agents, 2), pick(&fallbacks, 3)),
                row("Голос", "Отвечает вслух и раздаёт задачи", pick(&agents, 0), Choice::fixed("—")),
                row("Диспетчер", "Ведёт задачи и проекты", pick(&["Как у голоса", "Claude"], 0), pick(&fallbacks, 0)),
                row("Задачи голоса", "Работа, которую раздаёт голос", pick(&agents, 3), pick(&fallbacks, 0)),
                row("Подзадачи", "Помощники агента в задаче", Choice::fixed("Как у задачи"), Choice::fixed("—")),
                row("Служебная модель", "Итоги чатов и их названия", pick(&["Как у чата", "Claude", "Claude · Рабочая"], 2), Choice::fixed("Агент чата")),
                row("Быстрый голос", "Живая фраза, пока голос думает", pick(&["По умолчанию", "Claude", "Выключен"], 2), Choice::fixed("—")),
            ],
            menu: None,
        }
    }

    #[test]
    fn a_row_per_role_with_its_four_choices_under_their_captions() {
        let t = theme();
        let s = scene(&t, model().into());
        let words = texts(&s);
        for w in ["Агент", "Модель", "Усилие", "Запасной", "Чаты", "Диспетчер", "Как у голоса", "Задачи голоса", "Как у задачи", "Служебная модель", "Быстрый голос", "Выключен"] {
            assert!(words.contains(&w), "{w}: {words:?}");
        }
        let acts = super::super::agents::tests::actions(&s);
        assert!(acts.contains(&RolesAction::Menu(0, RolePick::Fallback).into()));
        assert!(!acts.contains(&RolesAction::Menu(4, RolePick::Agent).into()), "the subagents' agent is their task's");
        assert!(acts.contains(&RolesAction::Menu(5, RolePick::Agent).into()), "the service model's subscription is chosen");
        assert!(!acts.contains(&RolesAction::Menu(5, RolePick::Fallback).into()), "it falls back to the chat's agent");
        assert!(words.contains(&"Claude · Рабочая") && words.contains(&"Агент чата"), "{words:?}");
        let xs: Vec<f32> = (0..2).map(|i| plate(&s, &format!("set-roles-{i}-Model")).expect("a model button").x).collect();
        assert_eq!(xs[0], xs[1], "the columns line up");
    }

    #[test]
    fn an_open_menu_offers_its_choices() {
        let t = theme();
        let s = scene(&t, RolesModel { menu: Some((0, RolePick::Agent)), ..model() }.into());
        let acts = super::super::agents::tests::actions(&s);
        assert!(acts.contains(&RolesAction::Pick(0, RolePick::Agent, 3).into()));
        assert!(acts.contains(&RolesAction::CloseMenu.into()));
    }
}
