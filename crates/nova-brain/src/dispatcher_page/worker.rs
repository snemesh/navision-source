// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Blocking protocol/discovery/launch jobs; the Settings app executes them off its event loop.
pub mod drafts;
pub mod knowledge;
mod sources;
pub mod skills;
pub mod connections;
pub mod fetch;
use nova_agent::{client::Client, dispatcher_settings::{Command, Scope}, projects::Project, wire::{Message, Request}};
use nova_settings::dispatcher::GoalRow;

#[derive(Clone, Copy)]
pub enum Kind { Projects, LoadRules, LoadProject, SaveRules, SaveProject, SaveKnowledge, History(bool), Ledger,
    GoalSaved, Sources, Knowledge, Inspect, SkillSaved, Opened, Drafts, Kept, Service, Facts, Skills, Staged, Placed,
    Connections, SaveSoul, Found, BuiltIn, UserDesk }
pub struct Job { pub scope: String, pub seq: u64, pub kind: Kind, pub work: Work }
impl Job {
    /// The job asks a program outside NovaOS (the agent's CLI, `tg`) about connections: it may wait for the network
    /// or a keyring as long as that program's own limit. The window runs such jobs on a worker of their own, so the
    /// page's disk and service jobs (a path's facts, a save) never stand behind them (#2252).
    pub fn outside(&self) -> bool { matches!(self.work, Work::Connections(_) | Work::Turn { .. } | Work::AddServer { .. }) }
}
pub enum Work {
    Agent(Request),
    Ledger { scope: Scope, projects: Vec<Project> },
    Sources { project: Option<Project>, roots: Vec<String> },
    Knowledge(Project),
    /// The launch text: `additions` carries the built-in manager role when it is known.
    Preview { scope: Scope, instructions: String, additions: Option<String>, inherit: bool, project: String },
    /// The general rules every project inherits.
    Defaults,
    /// A new skill from the kit's template, where `reach` says, opened in the Editor.
    CreateSkill { name: String, reach: skills::Reach, scope: Scope, project: Option<Project> },
    /// The scope's skills grouped by who gets them.
    Skills { scope: Scope, project: Option<Project>, roots: Vec<String> },
    /// Fetch and check a skill source (`source`, from folder `cwd`).
    Stage(String, String),
    /// Install a checked skill.
    Place { staged: std::sync::Arc<skills::Staged>, index: usize, reach: skills::Reach, scope: Scope, project: Option<Project> },
    /// The MCP servers and connectors the Dispatcher of this folder gets.
    Connections(Option<String>),
    Turn { folder: String, name: String, on: bool },
    AddServer { folder: Option<String>, name: String, how: String, user: bool },
    Open(String, Vec<String>),
    /// Read the kept drafts.
    Drafts,
    /// Keep (or forget) one scope's draft.
    Keep(String, Option<drafts::Kept>),
    /// What the install log and the old service say, to explain an older service.
    Service,
    /// Disk facts of manual knowledge paths.
    Facts(Option<String>, Vec<String>),
    /// «Добавить по ссылке»: the page, fetched once.
    Fetch(String),
}
pub enum Answer {
    Agent(Box<Message>, Vec<String>), Ledger(Vec<GoalRow>), Sources(Vec<(String, String, bool)>, String),
    Knowledge(u64, Vec<String>, Vec<nova_settings::dispatcher::PathRow>), Text(String, Vec<String>), Done(String),
    Drafts(drafts::Drafts), Service(super::service::Update), Facts(Vec<String>, Vec<nova_settings::dispatcher::PathRow>),
    Skills(Vec<skills::SkillRow>, Vec<String>), Staged(std::sync::Arc<skills::Staged>), Placed(std::path::PathBuf, String),
    Connections(Vec<connections::Connection>, String),
    Found(Vec<nova_settings::dispatcher::Found>),
}
pub struct Reply { pub scope: String, pub seq: u64, pub kind: Kind, pub result: Result<Answer, String> }

pub fn run(job: Job) -> Reply {
    let result = execute(job.work);
    Reply { scope: job.scope, seq: job.seq, kind: job.kind, result }
}
fn ask(request: Request) -> Result<Message, String> {
    let (mut client, _) = Client::connect(&nova_agent::wire::socket_path(), None).map_err(|e| format!("Служба Диспетчера недоступна: {e}"))?;
    client.request(&request).map_err(|e| e.to_string())
}
fn execute(work: Work) -> Result<Answer, String> {
    match work {
        Work::Agent(request) => {
            let message = ask(request)?;
            let mut lines = Vec::new();
            if let Message::DispatcherSettings { snapshot } = &message {
                if let Some(page) = &snapshot.history {
                    for item in &page.items {
                        lines.push(format!("Ревизия {} · {} · {}", item.revision, at(item.at_ms), item.reason));
                        let diff = item.diff();
                        lines.extend(diff.hunks.lines().map(String::from));
                        if diff.cut {
                            lines.push("Полное содержимое до изменения:".into());
                            lines.push(serde_json::to_string_pretty(&item.before).map_err(|e| e.to_string())?);
                            lines.push("Полное содержимое после изменения:".into());
                            lines.push(serde_json::to_string_pretty(&item.after).map_err(|e| e.to_string())?);
                        }
                    }
                }
                if let Some(page) = snapshot.project.as_ref().and_then(|p| p.history.as_ref()) {
                    for item in &page.items {
                        lines.push(format!("Ревизия {} · {} · {} · {}", item.revision, at(item.at_ms), item.author, item.reason));
                        let diff = item.diff();
                        lines.extend(diff.hunks.lines().map(String::from));
                        if diff.cut {
                            lines.push(format!("Полный текст до изменения:\n{}", item.before));
                            lines.push(format!("Полный текст после изменения:\n{}", item.after));
                        }
                    }
                }
            }
            Ok(Answer::Agent(Box::new(message), lines))
        }
        Work::Ledger { scope, projects } => {
            let Message::Ledger { entries } = ask(Request::Ledger)? else { return Err("Служба не вернула журнал.".into()) };
            let Message::Sessions { sessions, .. } = ask(Request::List)? else { return Err("Служба не вернула список чатов.".into()) };
            let entries = entries.into_iter().filter(|entry| {
                let Some(info) = sessions.iter().find(|s| s.id == entry.id) else { return false };
                let project = nova_agent::projects::member::project_of(info,
                    |id| sessions.iter().find(|s| s.id == id), &projects);
                match &scope { Scope::Defaults => false, Scope::System => project.is_none(),
                    Scope::Project { id } => project.is_some_and(|p| &p.id == id) }
            }).map(|entry| {
                let mut row = GoalRow { id: entry.id, title: entry.title, hidden: entry.words_hidden, ..Default::default() };
                if let Some(goal) = entry.goal {
                    row.goal = goal.goal; row.criterion = goal.done_when; row.status = status(goal.status).into();
                    for note in goal.notes { row.history.push(format!("{} · {}", at(note.at), note.text)); }
                    for old in goal.history {
                        row.history.push(format!("{} · прежняя цель: {} · {} · {}", at(old.at), old.goal, old.done_when, status(old.status)));
                        row.history.extend(old.notes.into_iter().map(|note| note.text));
                    }
                }
                if row.hidden { row.goal = "Содержимое скрыто".into(); }
                row
            }).collect();
            Ok(Answer::Ledger(entries))
        }
        Work::Sources { project, roots } => sources::inventory(project, roots),
        Work::Knowledge(mut project) => {
            project.knowledge_auto = Some(true);
            let found = project.knowledge_base();
            let facts = knowledge::facts(project.folder().map(std::path::Path::new), &found);
            Ok(Answer::Knowledge(project.revision, found, facts))
        }
        Work::Facts(folder, paths) => {
            let facts = knowledge::facts(folder.as_deref().map(std::path::Path::new), &paths);
            Ok(Answer::Facts(paths, facts))
        }
        Work::Drafts => drafts::read(&drafts::path()).map(Answer::Drafts),
        Work::Keep(scope, kept) => drafts::keep(&drafts::path(), &scope, kept).map(|()| Answer::Done(String::new())),
        Work::Service => {
            let log = std::fs::read_to_string(nova_paths::xdg::state_home().join("nova").join("apply.json")).ok();
            let mut update = super::service::update_from(log.as_deref());
            if let Ok(Message::Sessions { sessions, .. }) = ask(Request::List) {
                update.working = Some(sessions.iter().filter(|s| s.state == nova_agent::wire::State::Working).count());
            }
            Ok(Answer::Service(update))
        }
        Work::Preview { scope, instructions, additions, inherit, project } => {
            let mut sections = vec![];
            if let Some(manager) = additions { sections.push(format!("── Встроенная роль менеджера NovaOS ──\n{manager}")); }
            if matches!(scope, Scope::Project { .. }) && inherit {
                let general = defaults()?;
                if !general.trim().is_empty() { sections.push(format!("── Общие правила всех проектов ──\n{general}")); }
            }
            if !instructions.trim().is_empty() { sections.push(format!("── Правила Диспетчера ──\n{instructions}")); }
            if matches!(scope, Scope::Project { .. }) && !project.trim().is_empty() {
                sections.push(format!("── Инструкции проекта (все агенты проекта) ──\n{project}"));
            }
            Ok(Answer::Text("Что получит Диспетчер · с несохранённым текстом".into(),
                sections.join("\n\n").lines().map(String::from).collect()))
        }
        Work::Defaults => {
            let general = defaults()?;
            let lines = if general.trim().is_empty() { vec!["Общих правил пока нет.".into()] } else { general.lines().map(String::from).collect() };
            Ok(Answer::Text("Общие правила всех проектов".into(), lines))
        }
        Work::CreateSkill { name, reach, scope, project } => {
            let file = skills::create(&name, reach, &scope, project.as_ref())?;
            open("nova-editor", vec![file.display().to_string()])?;
            Ok(Answer::Placed(file, format!("Навык «{name}» создан и открыт в Редакторе.")))
        }
        Work::Skills { scope, project, roots } => { let (rows, notes) = skills::list(&scope, project.as_ref(), &roots); Ok(Answer::Skills(rows, notes)) }
        Work::Stage(source, cwd) => skills::stage(&source, std::path::Path::new(&cwd)).map(|s| Answer::Staged(std::sync::Arc::new(s))),
        Work::Place { staged, index, reach, scope, project } => {
            let file = skills::place(&staged, index, reach, &scope, project.as_ref())?;
            Ok(Answer::Placed(file, "Навык установлен. Работающий Диспетчер увидит его при следующем запуске.".into()))
        }
        Work::Connections(folder) => {
            let list = connections::list(folder.as_deref().map(std::path::Path::new), &connections::Tools::real(None))?;
            Ok(Answer::Connections(list, String::new()))
        }
        Work::Turn { folder, name, on } => {
            let tools = connections::Tools::real(None);
            connections::turn(std::path::Path::new(&folder), &name, on, &tools)?;
            let list = connections::list(Some(std::path::Path::new(&folder)), &tools)?;
            let said = if on { format!("«{name}» снова включён в этом проекте.") } else { format!("«{name}» выключен в этом проекте.") };
            Ok(Answer::Connections(list, format!("{said} Диспетчер и задачи проекта получат это при следующем запуске.")))
        }
        Work::AddServer { folder, name, how, user } => {
            let tools = connections::Tools::real(None);
            let scope = if user { crate::kit::servers::Scope::User } else { crate::kit::servers::Scope::Project };
            let form = connections::AddForm { name, how, env: String::new(), sse: false, scope };
            let said = connections::add(folder.as_deref().map(std::path::Path::new), form, &tools)?;
            let list = connections::list(folder.as_deref().map(std::path::Path::new), &tools)?;
            Ok(Answer::Connections(list, said))
        }
        Work::Open(program, args) => { open(&program, args)?; Ok(Answer::Done(String::new())) }
        Work::Fetch(url) => fetch::fetch(&url).map(Answer::Found),
    }
}
fn open(program: &str, args: Vec<String>) -> Result<(), String> {
    let mut command = std::process::Command::new(nova_launch::sibling(program));
    command.args(args);
    nova_launch::spawn_reaped(&mut command).map(|_| ()).map_err(|e| format!("Не удалось открыть приложение: {e}"))
}
/// The general rules (Defaults) as one text.
fn defaults() -> Result<String, String> {
    match ask(Request::DispatcherSettings { command: Box::new(Command::Get { scope: Scope::Defaults }) })? {
        Message::DispatcherSettings { snapshot } => Ok(super::saving::rules_text(&snapshot.effective)),
        Message::Error { message } => Err(message),
        _ => Err("Служба не вернула общие правила.".into()),
    }
}
/// Unix ms as «сегодня 21:50» or a date: when a draft was kept or a search ran.
pub fn when(ms: i64) -> String {
    let Some(t) = nova_time::local_ms(ms) else { return ms.to_string() };
    when_at(t, nova_time::today())
}
/// `t` on the wall clock as [`when`] says it on day `today`.
fn when_at(t: jiff::civil::DateTime, today: jiff::civil::Date) -> String {
    if t.date() == today { format!("сегодня {}", t.strftime("%H:%M")) } else { day_time(t) }
}
/// Unix ms as the user's local date and time; an impossible stamp is shown as it is.
fn at(ms: i64) -> String {
    nova_time::local_ms(ms).map_or_else(|| ms.to_string(), day_time)
}
/// «25.11.2026 09:05».
fn day_time(t: jiff::civil::DateTime) -> String {
    t.strftime("%d.%m.%Y %H:%M").to_string()
}
fn status(status: nova_agent::ledger::Status) -> &'static str {
    use nova_agent::ledger::Status::*;
    match status { Open => "В работе", Unclear => "Уточнение", Reached => "Достигнута", Dropped => "Отменена", Unknown => "Неизвестен" }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_read_as_today_or_a_date() {
        let wall = |s: &str| jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap();
        let today = wall("2026-11-25 23:00").date();
        assert_eq!(super::when_at(wall("2026-11-25 09:05"), today), "сегодня 09:05");
        assert_eq!(super::when_at(wall("2026-11-24 23:59"), today), "24.11.2026 23:59");
        assert_eq!(super::day_time(wall("2027-01-02 00:00")), "02.01.2027 00:00");
    }

    #[test]
    fn audit_times_are_dates_not_raw_milliseconds() {
        let shown = super::at(1_794_764_163_472);
        assert!(shown.contains(".2026 "), "{shown}");
        assert_eq!(super::at(i64::MAX), i64::MAX.to_string());
    }
}
