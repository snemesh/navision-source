// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher's task may run on (`task_agents`): each installed
//! CLI with its subscriptions — the user's own login and those added in
//! Settings → Агенты, by name and number — the models the CLI offers (as
//! Settings' menus show them) with the efforts each takes, and what
//! Settings choose for tasks when `start_task` names nothing. Read when the
//! tool is called, never kept: the CLIs and the user's files are the truth.
//! No limits and no e-mails: the user sets the policy of choosing in the
//! dispatcher's instructions.
//!
//! What is read goes through [`Offer`]: [`Live`] asks the CLIs and reads
//! the user's settings, a test's stand-in answers at once.

use nova_agent::{accounts::Account, detect::Model, effort, Provider};

/// What Settings choose for a task of one CLI: its model and effort
/// (`None`: the CLI's default), and for a project's task the CLI and
/// subscription its tasks role names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Defaults {
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// A project's tasks role: the CLI every task of the project runs on, and
/// its subscription when it names one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRole {
    pub provider: Provider,
    pub account: Option<u32>,
    /// It names a model server of the user's (a local model), by its name.
    pub server: Option<String>,
}

/// Where the tool reads what it tells.
pub trait Offer: Send + Sync {
    /// The CLIs installed here, in NovaOS's order.
    fn clis(&self) -> Vec<Provider>;
    /// The models `provider`'s CLI offers, as Settings' menus show them.
    /// It may start the CLI for a moment.
    fn models(&self, provider: Provider) -> Vec<Model>;
    /// What Settings choose for a task on `provider` (in `project`, its tasks role first).
    fn defaults(&self, provider: Provider, project: Option<&str>) -> Defaults;
    /// The tasks role of `project`, if it names a CLI.
    fn project_role(&self, project: &str) -> Option<ProjectRole>;
}

/// The CLIs on this machine and the user's own settings.
pub struct Live;

impl Live {
    fn roles() -> nova_agent::roles::RoleModels {
        nova_agent::roles::RoleModels::read(&nova_agent::roles::settings_path())
    }

    fn tasks_role(project: &str) -> Option<nova_agent::projects::AgentChoice> {
        use nova_agent::projects::{FileStore, ProjectStore};
        // Unreadable: no role is told, and the service still starts the task on it.
        let catalog = FileStore::of_user().load().ok()?;
        catalog.get(project)?.roles.tasks.clone()
    }
}

impl Offer for Live {
    fn clis(&self) -> Vec<Provider> {
        nova_agent::providers::all().into_iter().map(|a| a.id()).filter(|p| nova_agent::detect::find(*p).is_some()).collect()
    }

    fn models(&self, provider: Provider) -> Vec<Model> {
        Self::roles().models.shown(provider, &nova_agent::detect::models(provider))
    }

    fn defaults(&self, provider: Provider, project: Option<&str>) -> Defaults {
        let roles = Self::roles();
        let role = project.and_then(Self::tasks_role).filter(|c| c.provider == provider);
        let model = role.as_ref().and_then(|c| c.model()).or_else(|| roles.tasks.get(provider)).map(String::from);
        let effort = role.as_ref().and_then(|c| c.effort()).or_else(|| roles.efforts.tasks.get(provider));
        let effort = effort.or_else(|| model.as_deref().and_then(|m| roles.models.effort(provider, m))).map(String::from);
        Defaults { model, effort }
    }

    fn project_role(&self, project: &str) -> Option<ProjectRole> {
        let role = Self::tasks_role(project)?;
        Some(ProjectRole { provider: role.provider, account: role.account(), server: role.profile().map(String::from) })
    }
}

/// The word `account` takes for the user's own login of a CLI.
pub const OWN: &str = "own";

/// Whether `effort` is one `provider`'s CLI takes for `model`: the CLI's
/// common levels need no model list; another (Codex's `minimal`, `ultra`,
/// an ACP agent's own) is looked up in `models` (read only then: it may
/// start the CLI).
pub fn effort_ok(provider: Provider, effort: &str, models: impl FnOnce() -> Vec<Model>, model: Option<&str>) -> Result<(), String> {
    if effort::levels(provider).contains(&effort) {
        return Ok(());
    }
    let takes = effort::for_model(provider, &models(), model);
    if takes.iter().any(|e| e == effort) {
        return Ok(());
    }
    match takes.is_empty() {
        true => Err(format!("{} takes no effort to choose", model.unwrap_or(provider.label()))),
        false => Err(format!("effort must be one of {} for {}, not «{effort}»", takes.join(", "), model.unwrap_or(provider.label()))),
    }
}

/// The tool's answer: per CLI its subscriptions, models with efforts and
/// Settings' defaults; then the project's tasks role, if any.
pub fn said(offer: &dyn Offer, subscriptions: &[Account], project: Option<&str>) -> String {
    let clis = offer.clis();
    if clis.is_empty() {
        return "No agent CLI is installed here.".into();
    }
    let mut out = Vec::new();
    for provider in clis {
        out.push(format!("{} (provider «{}»)", provider.label(), provider.as_str()));
        let mut logins = vec![format!("«{OWN}» (the user's own login)")];
        logins.extend(subscriptions.iter().filter(|a| a.provider == provider).map(|a| format!("«{}» (#{})", a.name, a.id)));
        out.push(format!("  subscriptions: {}", logins.join("; ")));
        let models = offer.models(provider);
        let models_said: Vec<String> = models
            .iter()
            .map(|m| {
                let efforts = effort::for_model(provider, &models, Some(&m.id));
                let name = if m.label.is_empty() || m.label == m.id { format!("«{}»", m.id) } else { format!("«{}» ({})", m.id, m.label) };
                if efforts.is_empty() { name } else { format!("{name}: {}", efforts.join(", ")) }
            })
            .collect();
        out.push(match models_said.is_empty() {
            true => format!("  models: the CLI's own default; efforts: {}", effort::levels(provider).join(", ")),
            false => format!("  models (efforts): {}", models_said.join("; ")),
        });
        let d = offer.defaults(provider, project);
        out.push(format!(
            "  left out, Settings choose for tasks: model {}, effort {}",
            d.model.as_deref().map_or("— the CLI's default".to_string(), |m| format!("«{m}»")),
            d.effort.as_deref().map_or("— the model's default".to_string(), |e| format!("«{e}»")),
        ));
    }
    if let Some(role) = project.and_then(|p| offer.project_role(p)) {
        let on = match (&role.server, role.account.and_then(|id| subscriptions.iter().find(|a| a.id == id))) {
            (Some(server), _) => format!(" on «{server}», the user's own model server"),
            (None, Some(a)) => format!(", subscription «{}»", a.name),
            (None, None) => String::new(),
        };
        out.push(format!(
            "Your project's tasks role (the user's choice): {}{on}. A task started with no provider runs there; naming another \
             CLI or subscription is your choice.",
            role.provider.label()
        ));
    }
    out.join("\n")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Claude and Codex installed; Codex's `gpt-6-luna` takes `minimal`.
    pub struct Fixed;

    impl Offer for Fixed {
        fn clis(&self) -> Vec<Provider> {
            vec![Provider::CLAUDE, Provider::CODEX]
        }
        fn models(&self, provider: Provider) -> Vec<Model> {
            let m = |id: &str, label: &str, efforts: &[&str]| Model { id: id.into(), label: label.into(), efforts: efforts.iter().map(|e| e.to_string()).collect() };
            match provider {
                p if p == Provider::CLAUDE => vec![m("opus", "Opus", &[]), m("haiku", "Haiku", &[])],
                _ => vec![m("gpt-6", "", &["low", "medium", "high"]), m("gpt-6-luna", "", &["minimal", "low"])],
            }
        }
        fn defaults(&self, provider: Provider, _project: Option<&str>) -> Defaults {
            match provider {
                p if p == Provider::CLAUDE => Defaults { model: Some("opus".into()), effort: Some("high".into()) },
                _ => Defaults::default(),
            }
        }
        fn project_role(&self, project: &str) -> Option<ProjectRole> {
            (project == "p1").then_some(ProjectRole { provider: Provider::CLAUDE, account: Some(2), server: None })
        }
    }

    fn subscriptions() -> Vec<Account> {
        vec![Account { id: 2, provider: Provider::CLAUDE, name: "Рабочая".into() }, Account { id: 3, provider: Provider::CODEX, name: "Личная".into() }]
    }

    #[test]
    fn each_cli_with_its_subscriptions_models_efforts_and_defaults() {
        let out = said(&Fixed, &subscriptions(), None);
        assert!(out.contains("Claude (provider «claude»)\n  subscriptions: «own» (the user's own login); «Рабочая» (#2)"), "{out}");
        assert!(out.contains("«opus» (Opus): low, medium, high, xhigh, max"), "Claude's common levels: {out}");
        assert!(out.contains("«gpt-6-luna»: minimal, low"), "a Codex model's own: {out}");
        assert!(out.contains("model «opus», effort «high»") && out.contains("model — the CLI's default"), "{out}");
        assert!(!out.contains("tasks role"), "no project: {out}");
        assert!(!out.contains('@') && !out.contains('%'), "no e-mails, no limits: {out}");
    }

    #[test]
    fn a_projects_dispatcher_sees_its_tasks_role() {
        let out = said(&Fixed, &subscriptions(), Some("p1"));
        assert!(out.contains("Your project's tasks role (the user's choice): Claude, subscription «Рабочая»"), "{out}");
    }

    #[test]
    fn an_effort_is_checked_against_the_cli_and_its_model() {
        let models = || Fixed.models(Provider::CODEX);
        assert!(effort_ok(Provider::CLAUDE, "max", || panic!("no list for a common level"), None).is_ok());
        assert!(effort_ok(Provider::CODEX, "minimal", models, Some("gpt-6-luna")).is_ok());
        let err = effort_ok(Provider::CODEX, "minimal", models, Some("gpt-6")).unwrap_err();
        assert!(err.contains("low, medium, high") && err.contains("gpt-6"), "{err}");
    }
}
