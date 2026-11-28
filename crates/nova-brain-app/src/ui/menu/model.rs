// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The model chip's menu, as Claude Code's: «Модель · этот чат», the models
//! of the shown chat's CLI with a tick on the one it runs (first the
//! default: the CLI's own, or the model of the chat's project role, «Как в
//! роли …»), then «Усилие» with the effort in force, which opens the
//! efforts' flyout at the menu's left ([`efforts`]: why it costs, «Как в
//! Настройках» or the role's, the model's levels). A chat on an LLM profile
//! runs the profile's model and its server's effort: they are said, not
//! offered. A choice for a running chat counts from the agent's next start,
//! as the note under it says.

use crate::words::{talk as w, ui};
use super::{item, Line};
use crate::ui::BrainAction;
use nova_brain::{effort, models::Flyout, running, BrainApp, Provider};

/// The model menu for the shown chat.
pub(super) fn lines(app: &BrainApp) -> Vec<Line> {
    let mut out = vec![Line::Caption(w::model_caption().into())];
    let chosen = app.chosen_model();
    if app.on_profile() {
        let name = app.effective_model().or(chosen).unwrap_or_else(|| w::default_lower().into());
        out.push(Line::Quiet(w::profile_model(&name)));
    } else {
        // A task or a dispatcher of a project runs its role's model unless
        // it has its own: the default row says which.
        let role = app.role_choice();
        let default = match role.as_ref().and_then(|(r, c)| Some((r, c.model()?))) {
            Some((r, model)) => w::as_role(r.name(), &label_of(app, model)),
            None => app.effective_default_model().map_or_else(|| w::default().into(), |m| format!("{} · {}", w::default(), label_of(app, &m))),
        };
        out.push(item(default, BrainAction::PickModel(None), chosen.is_none()));
        match app.menu.models(app.menu_provider()) {
            None => out.push(Line::Quiet(w::reading_models().into())),
            Some(models) => {
                // A model picked elsewhere (Settings, a profile) and not listed.
                if let Some(c) = chosen.as_ref().filter(|c| !models.iter().any(|m| &m.id == *c)) {
                    out.push(item(c.clone(), BrainAction::PickModel(Some(c.clone())), true));
                }
                for m in models {
                    let picked = chosen.as_deref() == Some(m.id.as_str());
                    out.push(item(m.label.clone(), BrainAction::PickModel(Some(m.id.clone())), picked));
                }
            }
        }
        out.push(Line::Separator);
        out.push(Line::Item { text: w::effort().into(), action: BrainAction::Flyout(Flyout::Effort), on: app.menu.flyout == Some(Flyout::Effort), value: Some(effort_now(app)) });
    }
    if app.on_profile() || !app.profiles.list.is_empty() {
        out.push(Line::Separator);
        for who in app.whos().into_iter().filter(|w| w.profile.is_some()) {
            let model = app.profiles.list.iter().find(|p| p.name == who.name).and_then(|p| p.model.as_ref());
            let label = model.filter(|m| **m != who.name).map_or_else(|| who.name.clone(), |m| format!("{m} · {}", who.name));
            match &who.why_not {
                Some(why) => { out.push(Line::Quiet(label)); out.push(Line::Why(why.clone())); }
                None => out.push(item(label, BrainAction::Who(who.target()), who.on)),
            }
        }
        out.push(item(crate::words::access::who(), BrainAction::ChipMenu(nova_brain::models::Chip::Who), false));
    }
    if app.current.is_some() {
        out.push(Line::Why(w::from_next().into()));
    }
    out
}

/// The flyout of efforts: why more costs more, then the levels, ✓ on the one in force.
pub(super) fn efforts(app: &BrainApp) -> Vec<Line> {
    let mut out = vec![Line::Why(w::effort_why().into())];
    let chosen = app.chosen_effort();
    out.push(item(first_effort(app), BrainAction::PickEffort(None), chosen.is_none()));
    for e in app.menu_efforts() {
        let on = chosen.as_deref() == Some(e.as_str());
        out.push(item(effort::label(&e), BrainAction::PickEffort(Some(e)), on));
    }
    out
}

/// The label of `model` in the CLI's list, else its id.
fn label_of(app: &BrainApp, model: &str) -> String {
    app.menu.models(app.menu_provider()).and_then(|ms| ms.iter().find(|m| m.id == model).map(|m| m.label.clone())).unwrap_or_else(|| model.to_string())
}

/// The effort row's first choice: the role's, else Settings'.
fn first_effort(app: &BrainApp) -> String {
    match app.role_choice().as_ref().and_then(|(_, c)| c.effort()) {
        Some(e) => w::as_role_effort(&effort::label(e).to_lowercase()),
        None => nova_brain::project::roles::settings().to_string(),
    }
}

/// The effort in force as the «Усилие» row says it.
fn effort_now(app: &BrainApp) -> String {
    match app.chosen_effort() {
        Some(e) => effort::label(&e),
        None => match app.role_choice().as_ref().and_then(|(_, c)| c.effort()) {
            Some(e) => effort::label(e),
            None => nova_brain::project::roles::settings().into(),
        },
    }
}

/// The model chosen for the shown chat: its own, else its role's.
fn chosen_or_role(app: &BrainApp) -> Option<String> {
    app.effective_model()
}

/// The model the CLI told it runs as a person reads it: a Claude id's
/// version («Opus 5.5»), else its name in the CLI's own list («GPT-6.1-Sol»
/// from Codex's `model/list`); none for an id neither names. The chip's
/// words, then the tooltip's.
fn running_name(app: &BrainApp) -> Option<(String, String)> {
    let id = app.running_model()?;
    if let Some(name) = running::name(id) {
        return Some((name.clone(), format!("Claude {name}")));
    }
    let label = app.menu.models(app.menu_provider())?.iter().find(|m| m.id == id)?.label.clone();
    Some((label.clone(), label))
}

/// The chip's words: the model (the version the CLI told it runs, «Opus
/// 5.5», or its name in the CLI's list; else its name in the CLI's list, else the role's, else «По
/// умолчанию», a profile's name on a profile) and the effort, when there is
/// one of its own or its role's, as Claude Code's «Opus 5.5 High».
pub(crate) fn chip_words(app: &BrainApp) -> (String, Option<String>) {
    if app.on_profile() {
        return (app.effective_model().unwrap_or_else(|| app.who_label()), None);
    }
    let model = match (running_name(app), app.chosen_model()) {
        (Some((name, _)), _) => name,
        (None, Some(m)) => {
            let label = label_of(app, &m);
            label.strip_prefix("claude-").map_or(label.clone(), str::to_string)
        }
        (None, None) => match chosen_or_role(app) {
            Some(m) => label_of(app, &m),
            // The CLI's own model: said as the menu's first row, not the
            // CLI's name, which is «Кто делает»'s (#846). A profile's chat
            // runs what its server serves: named by the profile.
            None => w::default().into(),
        },
    };
    let effort = app.chosen_effort().or_else(|| app.role_choice().and_then(|(_, c)| c.effort().map(str::to_string)));
    (model, effort.map(|e| effort::label(&e)))
}

/// The chip's tooltip: which model exactly («Claude Opus 5.5
/// (claude-opus-5-5)») when its CLI told it or the choice is a full id,
/// else the alias chosen and that the CLI picks its latest version; the
/// effort in force; and that a press changes them.
pub(crate) fn tip(app: &BrainApp) -> String {
    if app.on_profile() {
        return ui::tip_model_profile(&chip_words(app).0);
    }
    let cli = cli_name(app.who_now().0);
    let effort = effort_said(app, cli);
    if let Some(((_, full), id)) = running_name(app).zip(app.running_model()) {
        return ui::tip_model_known(&full, id, &effort);
    }
    let exact = |id: &str| running::name(id).map(|name| ui::tip_model_known(&format!("Claude {name}"), id, &effort));
    match chosen_or_role(app) {
        Some(m) => exact(&m).unwrap_or_else(|| ui::tip_model_alias(&label_of(app, &m), cli, &effort)),
        None => ui::tip_model_default(cli, &effort),
    }
}

/// The effort in force as the tooltip says it: the chat's or its role's,
/// else Settings' level («Среднее, как в Настройках»), else the CLI's own.
fn effort_said(app: &BrainApp, cli: &str) -> String {
    match app.chosen_effort().or_else(|| app.role_choice().and_then(|(_, c)| c.effort().map(str::to_string))) {
        Some(e) => effort::label(&e),
        None => app.settings_effort().map_or_else(|| ui::effort_cli(cli), |e| ui::effort_settings(&effort::label(&e))),
    }
}

/// The CLI as the tooltip names it: Claude's is «Claude Code».
fn cli_name(provider: Provider) -> &'static str {
    if provider == Provider::CLAUDE { "Claude Code" } else { provider.label() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::{models::Model, Autonomy, NewChat};
    use std::sync::Arc;

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: Some("custom-x".into()), autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-menu.sock".into(), chat, Arc::new(|| {}));
        a.menu.set_loader(Arc::new(|_| vec![Model { id: "opus".into(), label: "Opus".into(), ..Default::default() }, Model { id: "sonnet".into(), label: "Sonnet".into(), ..Default::default() }]));
        a
    }

    #[test]
    fn a_project_task_names_its_roles_model_and_effort() {
        use nova_agent::projects::{AgentChoice, Project};
        use nova_brain::{Role, SessionInfo, State};
        let mut a = app();
        let mut p = Project { id: "p1".into(), name: "Магазин".into(), folders: vec!["/srv/shop".into()], ..Default::default() };
        p.roles.tasks = Some(AgentChoice { model: Some("sonnet".into()), effort: Some("low".into()), ..AgentChoice::new(Provider::CLAUDE) });
        let known = nova_brain::tree::Known::default();
        known.set(vec![p]);
        a.projects = nova_brain::project::ProjectPage::new(known);
        let task = SessionInfo { goal: None, talk: false, remote: None, account: None, id: 7, provider: Provider::CLAUDE, cwd: "/srv/shop".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: "t".into(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: Some(6), voice_of: None, project: Some("p1".into()), rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![task.clone()];
        a.current = Some(7);
        a.toggle_menu();
        a.rest();
        let shown = lines(&a);
        assert_eq!(shown[1], item("Как в роли «Задачи»: Sonnet", BrainAction::PickModel(None), true));
        assert_eq!(efforts(&a)[1], item("Как в роли: низкое", BrainAction::PickEffort(None), true));
        assert!(shown.contains(&Line::Item { text: w::effort().into(), action: BrainAction::Flyout(Flyout::Effort), on: false, value: Some("Низкое".into()) }), "{shown:?}");
        assert_eq!(chip_words(&a), ("Sonnet".into(), Some("Низкое".into())), "the chip names the role's choice");
        // A task opened directly in the project gets the same project model.
        a.sessions = vec![SessionInfo { parent: None, ..task }];
        assert_eq!(lines(&a)[1], shown[1]);
    }

    #[test]
    fn the_menu_lists_the_clis_models_and_the_one_picked_elsewhere() {
        let mut a = app();
        assert_eq!(lines(&a)[2], Line::Quiet(w::reading_models().into()), "before the list is read");
        assert_eq!(chip_words(&a), ("custom-x".into(), None), "no list yet: the model's id");
        a.toggle_menu();
        a.rest();
        let shown = lines(&a);
        assert_eq!(shown[1], item(w::default(), BrainAction::PickModel(None), false));
        assert_eq!(shown[2], item("custom-x", BrainAction::PickModel(Some("custom-x".into())), true), "Settings' model, not in the list");
        assert_eq!(shown[3], item("Opus", BrainAction::PickModel(Some("opus".into())), false));
        assert_eq!(shown.last(), Some(&Line::Item { text: w::effort().into(), action: BrainAction::Flyout(Flyout::Effort), on: false, value: Some(nova_brain::project::roles::settings().into()) }), "a new chat: no note; who does it is «Кто делает»");
        let names: Vec<String> = efforts(&a).into_iter().filter_map(|l| if let Line::Item { text, .. } = l { Some(text) } else { None }).collect();
        assert_eq!(names, [nova_brain::project::roles::settings(), "Низкое", "Среднее", "Высокое", "Очень высокое", "Максимальное"]);
        a.pick_effort(Some("high".into()));
        assert!(efforts(&a).contains(&item("Высокое", BrainAction::PickEffort(Some("high".into())), true)), "high is picked");
        assert_eq!(a.menu.new_effort.as_deref(), Some("high"), "the next new chat's");
        assert_eq!(chip_words(&a).1.as_deref(), Some("Высокое"));
    }

    #[test]
    fn the_chip_and_its_tip_name_the_version_the_cli_told() {
        let mut a = app();
        a.new_chat.model = Some("opus".into());
        assert_eq!(chip_words(&a).0, "opus", "not told yet: the alias");
        assert_eq!(tip(&a), "Модель: opus — последняя версия, которую выбирает Claude Code · усилие: по умолчанию Claude Code. Нажмите, чтобы сменить");
        a.menu.read_prefs(r#"{"role_models":{"efforts":{"chats":{"claude":"high"}}}}"#);
        assert!(tip(&a).contains("· усилие: Высокое, как в Настройках."), "Settings' level for chats: {}", tip(&a));
        a.model = "claude-opus-5-5".into();
        a.pick_effort(Some("medium".into()));
        assert_eq!(chip_words(&a), ("Opus 5.5".into(), Some("Среднее".into())), "Claude Code's init told it");
        assert_eq!(tip(&a), "Модель: Claude Opus 5.5 (claude-opus-5-5) · усилие: Среднее. Нажмите, чтобы сменить");
        a.new_chat.model = None;
        assert_eq!(chip_words(&a).0, "Opus 5.5", "the CLI's default, told");
        a.model.clear();
        assert_eq!(tip(&a), "Модель по умолчанию — её выбирает Claude Code · усилие: Среднее. Нажмите, чтобы сменить");
        a.new_chat.model = Some("claude-sonnet-4-5-20250929".into());
        assert_eq!(tip(&a), "Модель: Claude Sonnet 4.5 (claude-sonnet-4-5-20250929) · усилие: Среднее. Нажмите, чтобы сменить", "a full id chosen");
        let en = nova_words::lang::with(nova_words::lang::Lang::En, || {
            a.new_chat.model = Some("opus".into());
            a.model = "claude-opus-5-5".into();
            tip(&a)
        });
        assert_eq!(en, "Model: Claude Opus 5.5 (claude-opus-5-5) · effort: Medium. Click to change");
    }

    /// Chat 594 (17.11): on Codex the chip named the model its CLI told by
    /// the CLI's own list, or the choice, never «По умолчанию» over a known run.
    #[test]
    fn a_codex_chip_names_the_told_model_by_codexs_list() {
        let mut a = app();
        (a.new_chat.provider, a.new_chat.model) = (Provider::CODEX, None);
        a.menu.set_loader(Arc::new(|_| vec![Model { id: "gpt-6.1-sol".into(), label: "GPT-6.1-Sol".into(), ..Default::default() }]));
        a.model = "gpt-6.1-sol".into();
        assert_eq!(chip_words(&a).0, w::default(), "the list not read: no name made up");
        a.toggle_menu();
        a.rest();
        assert_eq!(chip_words(&a).0, "GPT-6.1-Sol");
        assert!(tip(&a).starts_with("Модель: GPT-6.1-Sol (gpt-6.1-sol) · "), "{}", tip(&a));
        a.model = "gpt-unlisted".into();
        assert_eq!(chip_words(&a).0, w::default(), "an id the list does not have: the choice");
    }
}
