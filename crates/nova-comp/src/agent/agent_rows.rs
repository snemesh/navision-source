// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rows and pages of the Помощник's «Агенты», made from what other
//! parts know: the subscriptions (`super::subscriptions`), the model
//! servers (`super::servers`), the CLIs' sign-ins and models
//! (`super::assistant`) and each CLI's models as the user set them
//! (`nova_agent::model_prefs`). Pure: the page's glue hands the parts in.

use super::subscriptions::{Login, SignIn, SubRow};
use nova_agent::{detect, effort, model_prefs::CliModels, providers, Provider};
use nova_settings::agents::{AgentKind, AgentPage, AgentRow, ModelRow};
use nova_settings::{ServerRow, Tone};

/// What a row stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A CLI's login: the user's own or a subscription of their own.
    Login(Login),
    /// A model server, by its profile's name.
    Server(String),
    /// An ACP agent.
    Acp(Provider),
}

impl Target {
    /// The CLI whose models its page sets, if it has a list of them.
    pub fn cli(&self) -> Option<Provider> {
        match self {
            Target::Login((p, _)) | Target::Acp(p) => Some(*p),
            Target::Server(_) => None,
        }
    }
}

/// The ACP agents: every CLI with no folder of its own to give.
pub fn acp_agents() -> Vec<Provider> {
    providers::all().into_iter().filter(|a| a.home().is_none()).map(|a| a.id()).collect()
}

/// A subscription's row; `roles`: the roles its CLI runs, said on its main one.
fn sub_row(r: &SubRow, roles: &str) -> AgentRow {
    let title = if r.name.is_empty() { r.cli.clone() } else { format!("{} · {}", r.cli, r.name) };
    let main = if r.main { ("Основная", Tone::Good) } else { ("Вход выполнен", Tone::Good) };
    let (line, (status, tone), sign_in) = match &r.sign_in {
        SignIn::Checking => (String::new(), ("Проверяю…", Tone::Muted), false),
        SignIn::Missing => (format!("{} не установлен", r.cli), ("Нет", Tone::Muted), false),
        SignIn::SignedOut if r.own => ("Добавлена, ждёт входа".into(), ("Нужен вход", Tone::Warn), true),
        SignIn::SignedOut => ("Вход не выполнен".into(), ("Нужен вход", Tone::Warn), true),
        SignIn::Silent => (format!("{} не ответил", r.cli), ("Не отвечает", Tone::Warn), true),
        SignIn::SignedIn(account) if account.is_empty() => ("Вход выполнен".into(), main, false),
        SignIn::SignedIn(account) => (account.clone(), main, false),
    };
    let roles = if r.main && matches!(r.sign_in, SignIn::SignedIn(_)) { roles.to_string() } else { String::new() };
    AgentRow { kind: AgentKind::Subscription, title, line, status: status.into(), tone, roles, main: r.main, own: r.own, sign_in, limits: r.limits.clone() }
}

fn server_row(s: &ServerRow) -> AgentRow {
    let tone = match s.ok {
        Some(true) => Tone::Good,
        Some(false) => Tone::Bad,
        None => Tone::Muted,
    };
    AgentRow { kind: AgentKind::Server, title: s.name.clone(), line: s.sub.clone(), status: s.word.clone(), tone, ..Default::default() }
}

fn acp_row(p: Provider, status: Option<&detect::Status>, roles: &str) -> AgentRow {
    let adapter = p.adapter();
    let program = adapter.map(|a| a.program().to_string()).unwrap_or_default();
    let (line, status, tone, sign_in) = match status {
        None => (program, "Проверяю…", Tone::Muted, false),
        Some(s) if s.program.is_none() => {
            let line = adapter.and_then(|a| a.install_hint()).map_or_else(|| format!("{program} не найден"), |h| format!("Установка: {h}"));
            (line, "Нет", Tone::Muted, false)
        }
        Some(s) if s.error.is_some() => (program, "Не отвечает", Tone::Warn, false),
        Some(s) if !s.signed_in => (adapter.and_then(|a| a.login_hint()).map_or(program, |h| format!("Вход: {h}")), "Нужен вход", Tone::Warn, true),
        Some(s) if s.account.is_empty() => (program, "Готов", Tone::Good, false),
        Some(s) => (s.account.clone(), "Готов", Tone::Good, false),
    };
    AgentRow { kind: AgentKind::Acp, title: p.label().to_string(), line, status: status.into(), tone, roles: roles.into(), sign_in, ..Default::default() }
}

/// Every row in its group's order: subscriptions, servers, ACP agents.
/// `roles_cli` is the CLI the roles of Settings run on: its main
/// subscription (or ACP agent) says them.
pub fn rows(
    subs: &[(Login, SubRow)],
    servers: &[ServerRow],
    status: &dyn Fn(Provider) -> Option<detect::Status>,
    roles_cli: Provider,
) -> Vec<(Target, AgentRow)> {
    const ROLES: &str = "Чаты · Голос · Задачи";
    let roles_of = |p: Provider| if p == roles_cli { ROLES } else { "" };
    let mut out: Vec<(Target, AgentRow)> = subs.iter().map(|(l, r)| (Target::Login(*l), sub_row(r, roles_of(l.0)))).collect();
    out.extend(servers.iter().map(|s| (Target::Server(s.name.clone()), server_row(s))));
    out.extend(acp_agents().into_iter().map(|p| (Target::Acp(p), acp_row(p, status(p).as_ref(), roles_of(p)))));
    out
}

/// The efforts a CLI's models take, the CLI's own («По умолчанию») first.
pub fn efforts(provider: Provider, models: &[detect::Model]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for m in models {
        for e in effort::for_model(provider, models, Some(&m.id)) {
            if !ids.contains(&e) {
                ids.push(e);
            }
        }
    }
    if ids.is_empty() {
        ids = effort::levels(provider).iter().map(|e| e.to_string()).collect();
    }
    ids
}

/// The page of row `row` (`target`): what it is and, for a CLI, its
/// models (`listed` by the CLI, `more` it takes to add, `prefs` as the
/// user set them).
pub fn page(row: usize, target: &Target, listed: &[detect::Model], more: &[detect::Model], prefs: &CliModels) -> AgentPage {
    let mut facts = Vec::new();
    match target {
        Target::Login((p, id)) => {
            let adapter = p.adapter();
            facts.push(("CLI".to_string(), adapter.map(|a| format!("{} · {}", a.label(), a.program())).unwrap_or_default()));
            let folder = match id {
                Some(id) => nova_agent::accounts::Account { id: *id, provider: *p, name: String::new() }.folder().map(nova_paths::xdg::tilde),
                None => adapter.and_then(|a| a.home()).map(|h| format!("~/{}", h.user)),
            };
            if let Some(folder) = folder {
                facts.push(("Папка входа".into(), folder));
            }
            if id.is_some() {
                facts.push(("Переписка".into(), "Общая с другими подписками этого CLI".into()));
            }
        }
        Target::Server(name) => facts.push(("Профиль".into(), format!("{name}: адрес, ключ и модель — в окне Помощника"))),
        Target::Acp(p) => {
            if let Some(a) = p.adapter() {
                facts.push(("Команда".into(), a.program().to_string()));
            }
            facts.push(("Протокол".into(), "Agent Client Protocol".into()));
        }
    }
    let Some(cli) = target.cli() else { return AgentPage { row, facts, ..Default::default() } };
    let effort_ids = efforts(cli, listed);
    let mut efforts = vec!["По умолчанию".to_string()];
    efforts.extend(effort_ids.iter().map(|e| effort::label(e)));
    let at = |m: &str| prefs.efforts.get(m).and_then(|e| effort_ids.iter().position(|id| id == e)).map_or(0, |i| i + 1);
    let shown = |id: &str| !prefs.hidden.iter().any(|h| h == id);
    let model_row = |id: &str, label: &str, own| ModelRow { id: id.into(), label: label.into(), effort: at(id), shown: shown(id), own };
    let mut models: Vec<ModelRow> = listed.iter().map(|m| model_row(&m.id, &m.label, false)).collect();
    // The user's own by the name the CLI lists them by.
    for id in prefs.custom.iter().filter(|c| !listed.iter().any(|l| &l.id == *c)) {
        let label = more.iter().find(|m| &m.id == id).map_or(id.as_str(), |m| m.label.as_str());
        models.push(model_row(id, label, true));
    }
    let addable = more.iter().filter(|m| !models.iter().any(|r| r.id == m.id)).map(|m| (m.id.clone(), m.label.clone())).collect();
    AgentPage { row, facts, models, efforts, has_models: true, addable, ..Default::default() }
}

/// The effort id at `i` of a page's efforts of `cli` (0: none, the CLI's own).
pub fn effort_at(cli: Provider, listed: &[detect::Model], i: usize) -> Option<String> {
    i.checked_sub(1).and_then(|i| efforts(cli, listed).into_iter().nth(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(name: &str, sign_in: SignIn, main: bool) -> SubRow {
        SubRow { cli: "Claude".into(), name: name.into(), sign_in, main, own: !name.is_empty(), limits: Vec::new() }
    }

    #[test]
    fn the_main_subscription_of_the_roles_cli_says_its_roles() {
        let subs = vec![((Provider::CLAUDE, None), sub("", SignIn::SignedIn("max · me@x.org".into()), true)), ((Provider::CLAUDE, Some(1)), sub("Рабочая", SignIn::SignedOut, false))];
        let servers = vec![ServerRow { aliases: Vec::new(), name: "Local agent".into(), sub: "gpu:8080 · m".into(), ok: Some(true), word: "Работает".into(), cli: "claude".into(), window: None, set: None }];
        let rows = rows(&subs, &servers, &|_| None, Provider::CLAUDE);
        assert_eq!((rows[0].1.title.as_str(), rows[0].1.roles.as_str(), rows[0].1.status.as_str()), ("Claude", "Чаты · Голос · Задачи", "Основная"));
        assert_eq!((rows[1].1.title.as_str(), rows[1].1.sign_in, rows[1].1.roles.as_str()), ("Claude · Рабочая", true, ""));
        assert_eq!((rows[2].0.clone(), rows[2].1.kind), (Target::Server("Local agent".into()), AgentKind::Server));
        assert!(rows[3..].iter().all(|(t, r)| matches!(t, Target::Acp(_)) && r.kind == AgentKind::Acp), "the ACP agents last");
    }

    #[test]
    fn a_page_lists_the_clis_models_and_the_users_own_with_their_efforts() {
        let listed: Vec<detect::Model> = ["opus", "haiku"].map(|id| detect::Model { id: id.into(), label: id.into(), efforts: Vec::new() }).to_vec();
        let mut prefs = CliModels::default();
        prefs.hidden.push("haiku".into());
        prefs.custom.push("claude-opus-4-8".into());
        let ids = efforts(Provider::CLAUDE, &listed);
        prefs.efforts.insert("opus".into(), ids[0].clone());
        let more: Vec<detect::Model> =
            [("claude-opus-4-8", "Opus 4.8"), ("claude-fable-5", "Fable 5")].map(|(id, label)| detect::Model { id: id.into(), label: label.into(), efforts: Vec::new() }).to_vec();
        let p = page(0, &Target::Login((Provider::CLAUDE, Some(3))), &listed, &more, &prefs);
        assert_eq!(p.models.iter().map(|m| (m.id.as_str(), m.shown, m.own, m.effort)).collect::<Vec<_>>(), [("opus", true, false, 1), ("haiku", false, false, 0), ("claude-opus-4-8", true, true, 0)]);
        assert_eq!(p.efforts[0], "По умолчанию");
        assert_eq!(effort_at(Provider::CLAUDE, &listed, 1), Some(ids[0].clone()));
        assert_eq!(effort_at(Provider::CLAUDE, &listed, 0), None);
        assert!(p.facts.iter().any(|(k, v)| k == "Папка входа" && v.ends_with("claude-agent-3")), "{:?}", p.facts);
        assert_eq!(p.models[2].label, "Opus 4.8", "named as the CLI lists it");
        assert_eq!(p.addable, [("claude-fable-5".to_string(), "Fable 5".to_string())], "only what the CLI lists, not added already");
    }
}
