// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Агенты: an agent's own page — back to the list,
//! what it is (its CLI, its login folder), its buttons, and its models: in
//! the menus or not, each one's effort when a role chooses none, the
//! user's own added by id — and «Добавить агента»: the kinds, and the form
//! of an ACP agent of the user's own command.

use super::*;
use nova_settings::agents::{AgentPage, AgentsModel, Adding};
use nova_settings::{AgentsAction, FieldId, SpeechAction};

/// The model column's effort button, at most.
const EFFORT_W: f32 = 150.0;
/// The subscription name field's width.
const NAME_W: f32 = 220.0;
/// The narrowest «Добавить модель» button.
const ADD_W: f32 = 140.0;

/// The page of `p`'s agent in `area`.
pub(super) fn page(c: &mut Ctx, v: &AgentsModel, p: &AgentPage, area: RectF, m: &mut dyn Measure) {
    let (x, w, bottom) = (area.x, area.w, area.y + area.h);
    let Some(r) = v.rows.get(p.row) else { return };
    let act = |a: AgentsAction| Action::from(a);
    let back = act(AgentsAction::Back);
    let b = nova_paint::Button::new("‹ Агенты", Size::S).tint(Tint::Clear).hovered(c.hovered(RectF::new(x, area.y, 90.0, Size::S.height()), &back));
    let rect = c.button("set-agent-back", x, area.y, b, m);
    c.hits.push(Hit { rect, action: back });

    // Its buttons at the right of the back button's line.
    let mut buttons: Vec<(Tint, &str, Action)> = Vec::new();
    if v.confirm == Some(p.row) {
        buttons.push((Tint::Clear, "Отмена", act(AgentsAction::CancelRemove)));
        buttons.push((Tint::Accent(c.input.theme.accent.danger), "Точно убрать", act(AgentsAction::ConfirmRemove(p.row))));
    } else {
        if r.own {
            buttons.push((Tint::Clear, "Убрать", act(AgentsAction::Remove(p.row))));
        }
        if r.sign_in {
            buttons.push((Tint::Accent(c.accent()[1]), "Войти", act(AgentsAction::SignIn(p.row))));
        } else if r.kind == nova_settings::agents::AgentKind::Subscription {
            buttons.push((Tint::Clear, "Войти заново", act(AgentsAction::SignIn(p.row))));
        }
        if r.kind == nova_settings::agents::AgentKind::Server {
            buttons.push((Tint::Clear, "Изменить", act(AgentsAction::EditServer(p.row))));
        }
    }
    if !buttons.is_empty() {
        c.button_row("set-agent-page-btn", x + w, area.y, Size::S, &buttons, m);
    }

    let y = c.group_title(x, area.y + Size::S.height() + row::GROUP_GAP, &r.title);
    let mut g = Group::new(c, "set-agent-facts", x, y, w);
    let at = g.row(c, Row::new("set-agent-state", "Состояние", &r.line, Trail::Space(super::accounts::STATUS_W, 20.0)), m).control;
    super::speech::status(c, "set-agent-state-status", at.x, at.y + at.h / 2.0, super::accounts::STATUS_W, &r.status, r.tone, m);
    // A subscription's name: typed, saved with Enter or «Сохранить».
    if let Some(name) = &p.name {
        let h = field::geo::H;
        let save = (Tint::Accent(c.accent()[1]), "Сохранить", act(AgentsAction::Rename(p.row)));
        let btn_w = c.button_width(Size::S, "Сохранить", m);
        let placed = g.row(c, Row::new("set-agent-name", "Название", "Как подписка называется в списке и в чатах", Trail::Space(btn_w + 12.0 + NAME_W, h)), m);
        let at = placed.control;
        let fy = at.y + (at.h - h) / 2.0;
        let view = FieldView { placeholder: "Без названия", ..FieldView::of(name) };
        let rect = RectF::new(at.x, fy, NAME_W, h);
        c.field("set-agent-name-field", rect, &view, 1, &|at| Action::from(SpeechAction::Caret(FieldId::SubName, at)), m);
        c.row_buttons("set-agent-name-btn", "Название", at.x + at.w, at.y + (at.h - Size::S.height()) / 2.0, Size::S, &[save], m);
    }
    for (i, (label, value)) in p.facts.iter().enumerate() {
        g.row(c, Row::new(&format!("set-agent-fact-{i}"), label, value, Trail::None), m);
        // Under «CLI»: its version and its own updater.
        if i == 0 && (p.version.is_some() || p.update) {
            version(c, &mut g, p, m);
        }
    }
    let mut y = g.end(c);

    if p.has_models {
        y = models(c, p, x, y + row::GROUP_GAP, w, m);
    }
    let error = v.error.as_deref().unwrap_or("");
    let note = if p.has_models { "Усилие модели действует, когда роль не выбрала своё. Скрытая модель не видна в меню моделей." } else { "" };
    c.footnotes(x, y, w, bottom, &[error, note], m);
}

/// «Версия»: what the CLI says its version is, and «Обновить» at the
/// right when it has an updater of its own ([`AgentsAction::Update`]).
fn version(c: &mut Ctx, g: &mut Group, p: &AgentPage, m: &mut dyn Measure) {
    let said = p.version.as_deref().unwrap_or("Не узнать");
    if !p.update {
        g.row(c, Row::new("set-agent-version", "Версия", said, Trail::None), m);
        return;
    }
    let btn_w = c.button_width(Size::S, "Обновить", m);
    let at = g.row(c, Row::new("set-agent-version", "Версия", said, Trail::Space(btn_w, Size::S.height())), m).control;
    let update = (Tint::Clear, "Обновить", Action::from(AgentsAction::Update(p.row)));
    c.row_buttons("set-agent-version-btn", "Версия", at.x + at.w, at.y + (at.h - Size::S.height()) / 2.0, Size::S, &[update], m);
}

/// The models' group at `top`; returns the y under it.
fn models(c: &mut Ctx, p: &AgentPage, x: f32, top: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let title_y = top;
    let y = c.group_title(x, title_y, "Модели");
    let effort_w = picker::width(c, &p.efforts, m).min(EFFORT_W);
    let caption = c.ts(12.0, 500, c.text2());
    let ex = x + w - row::PAD - nova_shell_switch_w() - 16.0 - effort_w;
    c.text((ex + 12.0, title_y + (row::HEAD.0 - 13.0 * 1.3) / 2.0 + 1.0), "Усилие", caption);
    let mut g = Group::new(c, "set-agent-models", x, y, w);
    let mut anchors = Vec::with_capacity(p.models.len());
    for (i, model) in p.models.iter().enumerate() {
        let sub = if model.own { format!("Добавлена вами · {}", model.id) } else { String::new() };
        let shown = AgentsAction::Show(i, !model.shown).into();
        let placed = g.row(c, Row::new(&format!("set-agent-model-{i}"), &model.label, &sub, Trail::Switch(model.shown, shown)), m);
        let at = placed.control;
        let eb = RectF::new(at.x - 16.0 - effort_w, at.y + (at.h - picker::pk::H) / 2.0, effort_w, picker::pk::H);
        let label = p.efforts.get(model.effort).or(p.efforts.first()).cloned().unwrap_or_default();
        picker::button(c, &format!("set-agent-model-{i}-effort"), eb, &label, p.effort_menu == Some(i), AgentsAction::EffortMenu(i).into(), m);
        if model.own {
            let rm = AgentsAction::RemoveModel(i).into();
            let by = eb.y - (Size::S.height() - eb.h) / 2.0;
            c.row_buttons(&format!("set-agent-model-{i}-rm"), &model.label, eb.x - 8.0, by, Size::S, &[(Tint::Clear, "Убрать", rm)], m);
        }
        anchors.push(eb);
    }
    // A model the CLI takes beyond its list, chosen from those its
    // adapter knows: nothing typed that the CLI would not take.
    let labels: Vec<String> = p.addable.iter().map(|(_, label)| label.clone()).collect();
    let mut add = None;
    if !labels.is_empty() {
        let add_w = picker::width(c, &labels, m).max(ADD_W);
        let sub = "Закреплённая версия или длинный контекст";
        let at = g.row(c, Row::new("set-agent-model-new", "Добавить модель", sub, Trail::Space(add_w, picker::pk::H)), m).control;
        picker::button(c, "set-agent-model-add", at, "Выбрать…", p.add_menu, AgentsAction::AddMenu.into(), m);
        add = Some(at);
    }
    let y = g.end(c);
    if let Some(anchor) = add.filter(|_| p.add_menu) {
        let pick = |i| AgentsAction::AddModel(i).into();
        picker::list(c, "set-agent-add-menu", anchor, (&labels, usize::MAX), &pick, AgentsAction::AddMenu.into(), m);
    }
    if let Some((i, anchor)) = p.effort_menu.and_then(|i| anchors.get(i).map(|a| (i, *a))) {
        let chosen = p.models.get(i).map_or(0, |m| m.effort);
        let pick = move |e| AgentsAction::Effort(i, e).into();
        picker::list(c, "set-agent-effort-menu", anchor, (&p.efforts, chosen), &pick, AgentsAction::EffortMenu(i).into(), m);
    }
    y
}

/// A row's switch, as wide as [`Trail::Switch`] draws it.
fn nova_shell_switch_w() -> f32 {
    nova_paint::toggle::SIZE.0
}

/// «Добавить агента» in place of the list: the kinds, and the form of an
/// ACP agent of the user's own command once chosen.
pub(super) fn adding(c: &mut Ctx, v: &AgentsModel, a: &Adding, area: RectF, m: &mut dyn Measure) {
    let (x, w) = (area.x, area.w);
    let y = c.group_title(x, area.y, "Добавить агента");
    let mut g = Group::new(c, "set-agents-adding", x, y, w);
    let act = |a: AgentsAction| Action::from(a);
    for (i, cli) in v.addable.iter().enumerate() {
        let title = format!("Подписка {cli}");
        let link = Trail::Link(act(AgentsAction::AddSubscription(i)));
        g.row(c, Row::new(&format!("set-add-sub-{i}"), &title, "Ещё один аккаунт: вход в терминале, своя папка входа", link), m);
    }
    let (server, acp) = (Trail::Link(act(AgentsAction::AddServer)), Trail::Link(act(AgentsAction::AddAcp)));
    g.row(c, Row::new("set-add-server", "Локальная модель или сервер", "Ollama, vLLM, LM Studio, OpenRouter — адрес, ключ и модель", server), m);
    g.row(c, Row::new("set-add-acp", "Своя команда ACP", "Gemini CLI, Grok, OpenCode — любая программа с Agent Client Protocol", acp), m);
    if a.acp {
        let h = field::geo::H;
        let fields = [
            ("set-add-acp-name", &a.name, "Имя: Gemini CLI", FieldId::AcpName),
            ("set-add-acp-cmd", &a.command, "Команда и её аргументы через пробел", FieldId::AcpCommand),
        ];
        for (id, field, placeholder, fid) in fields {
            let placed = g.row(c, Row::new(&format!("{id}-row"), "", "", Trail::Space(w - 2.0 * row::PAD, h)), m);
            let fy = placed.rect.y + (placed.rect.h - h) / 2.0;
            let view = FieldView { placeholder, ..FieldView::of(field) };
            c.field(id, RectF::new(x + row::PAD, fy, w - 2.0 * row::PAD, h), &view, 1, &|at| Action::from(SpeechAction::Caret(fid, at)), m);
        }
    }
    let y = g.end(c);
    let mut buttons = vec![(Tint::Clear, "Отмена", act(AgentsAction::CloseAdd))];
    if a.acp {
        buttons.push((Tint::Accent(c.accent()[1]), "Добавить", act(AgentsAction::SaveAcp)));
    }
    c.button_row("set-agents-adding-btn", x + w, y + 8.0, Size::S, &buttons, m);
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::agents::tests::{actions, model};
    use super::super::tests::*;
    use super::*;
    use nova_settings::agents::ModelRow;

    fn with_page() -> AgentsModel {
        let mr = |id: &str, effort, shown, own| ModelRow { id: id.into(), label: id.into(), effort, shown, own };
        let page = AgentPage {
            row: 1,
            facts: vec![("Папка входа".into(), "~/.local/share/nova/claude-agent-1".into())],
            models: vec![mr("opus", 2, true, false), mr("haiku", 0, false, false), mr("claude-opus-4-8", 0, true, true)],
            efforts: vec!["По умолчанию".into(), "Низкое".into(), "Высокое".into()],
            has_models: true,
            addable: vec![("opus[1m]".into(), "Opus · 1M контекста".into())],
            ..Default::default()
        };
        AgentsModel { page: Some(page), ..model() }
    }

    #[test]
    fn an_agents_page_sets_each_models_effort_and_whether_it_shows() {
        let t = theme();
        let s = scene(&t, with_page().into());
        let words = texts(&s);
        for w in ["Claude · Рабочая", "Модели", "Высокое", "Добавить модель", "~/.local/share/nova/claude-agent-1"] {
            assert!(words.contains(&w), "{w}: {words:?}");
        }
        let acts = actions(&s);
        for a in [AgentsAction::Back, AgentsAction::EffortMenu(0), AgentsAction::Show(1, true), AgentsAction::Show(0, false), AgentsAction::RemoveModel(2), AgentsAction::AddMenu, AgentsAction::Remove(1)] {
            assert!(acts.contains(&a.clone().into()), "{a:?}");
        }
        assert!(!acts.contains(&AgentsAction::RemoveModel(0).into()), "the CLI's own models stay");
    }

    #[test]
    fn a_subscriptions_page_has_a_name_field_and_save() {
        let t = theme();
        let mut v = with_page();
        v.page.as_mut().unwrap().name = Some(Default::default());
        let s = scene(&t, v.into());
        assert!(actions(&s).contains(&AgentsAction::Rename(1).into()) && texts(&s).contains(&"Название"));
        assert!(actions(&s).iter().any(|a| matches!(a, Action::Settings(SettingsAction::Speech(SpeechAction::Caret(FieldId::SubName, _))))));
        assert!(!actions(&scene(&t, with_page().into())).contains(&AgentsAction::Rename(1).into()), "no name field on other agents");
    }

    /// GPT-6.2 came to Codex's list only for its 0.169 (17.11): the page
    /// says the CLI's version and runs its own updater, under «CLI».
    #[test]
    fn a_clis_page_says_its_version_and_updates_it() {
        let t = theme();
        let mut v = with_page();
        let p = v.page.as_mut().unwrap();
        p.facts.insert(0, ("CLI".into(), "Codex · codex".into()));
        (p.version, p.update) = (Some("codex-cli 0.169.1".into()), true);
        let s = scene(&t, v.into());
        assert!(texts(&s).contains(&"Версия") && texts(&s).contains(&"codex-cli 0.169.1"), "{:?}", texts(&s));
        assert!(actions(&s).contains(&AgentsAction::Update(1).into()), "«Обновить» runs the CLI's updater");
        let words = texts(&s);
        let at = |w: &str| words.iter().position(|t| *t == w).unwrap_or_else(|| panic!("{w}: {words:?}"));
        assert!(at("CLI") < at("Версия") && at("Версия") < at("Папка входа"), "under «CLI», above the folder: {words:?}");
        // No updater of its own: the version is said, nothing to press.
        let mut v = with_page();
        let p = v.page.as_mut().unwrap();
        p.facts.insert(0, ("Команда".into(), "gemini".into()));
        p.version = Some("0.3.0".into());
        let s = scene(&t, v.into());
        assert!(texts(&s).contains(&"0.3.0") && !actions(&s).contains(&AgentsAction::Update(1).into()));
        assert!(!actions(&scene(&t, with_page().into())).contains(&AgentsAction::Update(1).into()), "nothing known: no row");
    }

    #[test]
    fn its_effort_menu_picks_from_the_efforts() {
        let t = theme();
        let mut v = with_page();
        v.page.as_mut().unwrap().effort_menu = Some(0);
        let s = scene(&t, v.into());
        assert!(actions(&s).contains(&AgentsAction::Effort(0, 1).into()));
    }

    #[test]
    fn a_model_is_added_from_those_the_cli_takes_and_none_typed() {
        let t = theme();
        let mut v = with_page();
        v.page.as_mut().unwrap().add_menu = true;
        let s = scene(&t, v.into());
        assert!(actions(&s).contains(&AgentsAction::AddModel(0).into()) && texts(&s).contains(&"Opus · 1M контекста"));
        let mut v = with_page();
        v.page.as_mut().unwrap().addable.clear();
        assert!(!actions(&scene(&t, v.into())).contains(&AgentsAction::AddMenu.into()), "nothing more to add: no button");
    }

    #[test]
    fn adding_offers_every_kind_and_the_acp_form() {
        let t = theme();
        let s = scene(&t, AgentsModel { adding: Some(Adding { acp: true, ..Default::default() }), ..model() }.into());
        let acts = actions(&s);
        for a in [AgentsAction::AddSubscription(0), AgentsAction::AddSubscription(1), AgentsAction::AddServer, AgentsAction::AddAcp, AgentsAction::SaveAcp, AgentsAction::CloseAdd] {
            assert!(acts.contains(&a.clone().into()), "{a:?}");
        }
        assert!(acts.iter().any(|a| matches!(a, Action::Settings(SettingsAction::Speech(SpeechAction::Caret(FieldId::AcpCommand, _))))));
    }
}
