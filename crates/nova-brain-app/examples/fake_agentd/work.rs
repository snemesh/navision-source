// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The work beside the turn, with `--work` (stage 5 of `docs/BRAIN-UI.md`):
//! session 10, «Найди медленные тесты», where the agent sent a subagent to
//! look (its steps, its last words, done in 14 s) and left `sleep 300 &&
//! echo готово` running in the background — the «Фоновые задачи» pane lists it with
//! «Остановить» — and each message has a checkpoint, so «Вернуть сюда»
//! asks which files would change; session 11, in plan mode, waits for its
//! plan to be accepted («Принять план»).
//!
//! What the window asks of them is played here: stopping a job ends it,
//! a rewind answers with its files (a dry run) or that they are back, a
//! new mode is the session's at once, an accepted plan leaves plan mode.

use super::*;
use nova_agent::{Job, JobKind, JobState, Rewound};

/// The sessions of the scene.
pub(crate) const SUBAGENTS: u64 = 10;
pub(crate) const PLANNING: u64 = 11;
/// The plan's approval in session 11.
pub(crate) const PLAN_APPROVAL: &str = "plan-1";

const NOTE: &str = "Правки, сделанные командами (Bash) и подагентами, не откатываются: Claude Code хранит только то, что меняли его Edit и Write.";

fn job(id: &str, kind: JobKind, title: &str, state: JobState, call: Option<&str>, steps: u32) -> Item {
    agent(Event::Job(Job { id: id.into(), kind, title: title.into(), state, call: call.map(String::from), steps, output: None }))
}

fn sub(event: Event) -> Item {
    agent(Event::Sub { parent: "agent-1".into(), event: Box::new(event) })
}

pub(crate) fn with_work(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    w.sessions.insert(0, session(SUBAGENTS, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Найди медленные тесты", State::Idle));
    w.sessions.insert(0, SessionInfo { autonomy: Autonomy::Plan, ..session(PLANNING, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Раздели window.rs на модули", State::Waiting) });
    let began = now_ms() - 60_000;
    let call = Tool::Other { name: nova_agent::SUBAGENT_TOOL.into(), input: serde_json::json!({ "subagent_type": "Explore", "description": "Найти медленные тесты", "prompt": "Найди тесты дольше секунды в crates/" }) };
    let items = vec![
        Item::user("Найди медленные тесты и запусти долгую проверку в фоне"),
        agent(Event::Checkpoint { id: "cp-1".into() }),
        agent(Event::TurnStarted),
        agent(Event::ToolStarted { id: "agent-1".into(), tool: call }),
        job("a1", JobKind::Agent, "Найти медленные тесты", JobState::Running, Some("agent-1"), 0),
        sub(Event::ToolStarted { id: "s1".into(), tool: Tool::Search { query: "#[test]".into() } }),
        sub(Event::ToolFinished { id: "s1".into(), ok: true, output: String::new() }),
        sub(Event::ToolStarted { id: "s2".into(), tool: Tool::Command { command: "cargo test -p nova-files -- --report-time".into(), cwd: None } }),
        sub(Event::ToolFinished { id: "s2".into(), ok: true, output: String::new() }),
        sub(Event::Text { id: "sm".into(), delta: "Дольше секунды идут три теста nova-files: копия на 1 ГБ (4,2 с), корзина (1,6 с) и архивы (1,1 с).".into() }),
        agent(Event::ToolFinished { id: "agent-1".into(), ok: true, output: "Нашёл три медленных теста".into() }),
        job("a1", JobKind::Agent, "Найти медленные тесты", JobState::Done, Some("agent-1"), 2),
        agent(Event::ToolStarted { id: "bg".into(), tool: Tool::Command { command: "sleep 300 && echo готово".into(), cwd: None } }),
        job("b1", JobKind::Command, "sleep 300 && echo готово", JobState::Running, Some("bg"), 0),
        agent(Event::ToolFinished { id: "bg".into(), ok: true, output: "Command running in background with ID: b1".into() }),
        agent(Event::Text { id: "m1".into(), delta: "Подагент нашёл три медленных теста — все в `nova-files`. Долгая проверка идёт в фоне: её видно в панели «Фоновые задачи».".into() }),
        agent(Event::TurnFinished { ok: true, error: None }),
        Item::user("Ускорь копию на 1 ГБ"),
        agent(Event::Checkpoint { id: "cp-2".into() }),
        agent(Event::ToolStarted { id: "e1".into(), tool: Tool::Edit { path: format!("{nova}/crates/nova-files/src/ops/copy.rs"), diff: None, files: vec![FileDiff::edits(&format!("{nova}/crates/nova-files/src/ops/copy.rs"), &[("const BUF: usize = 64 * 1024;", "const BUF: usize = 1024 * 1024;")], DIFF_LIMIT)] } }),
        agent(Event::ToolFinished { id: "e1".into(), ok: true, output: String::new() }),
        agent(Event::Text { id: "m2".into(), delta: "Буфер копии теперь 1 МБ: тест идёт 1,3 с вместо 4,2.".into() }),
        agent(Event::TurnFinished { ok: true, error: None }),
    ];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: began + k as i64 * 1000, item }).collect();
    w.journals.insert(SUBAGENTS, journal);
    let plan = "## План: разделить window.rs\n\n1. Вынести клавиши в `window/keys.rs`.\n2. Вынести меню в `window/menu.rs`.\n3. Прогнать `cargo test -p nova-brain-app`.";
    let items = vec![
        Item::user("Раздели window.rs на модули, сначала план"),
        agent(Event::Checkpoint { id: "cp-3".into() }),
        agent(Event::TurnStarted),
        agent(Event::ToolStarted { id: "r1".into(), tool: Tool::Read { path: format!("{nova}/crates/nova-brain-app/src/window.rs") } }),
        agent(Event::ToolFinished { id: "r1".into(), ok: true, output: String::new() }),
        agent(Event::Approval(Approval { id: PLAN_APPROVAL.into(), tool: Tool::Other { name: nova_agent::PLAN_TOOL.into(), input: serde_json::json!({ "plan": plan }) }, reason: None })),
    ];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: began + k as i64 * 1000, item }).collect();
    w.journals.insert(PLANNING, journal);
    w.pending.insert(PLANNING, vec![PLAN_APPROVAL.into()]);
}

/// Stop job `job` of session `id`: its last word, stopped.
pub(crate) fn stop_job(w: &mut World, id: u64, job_id: &str) -> Message {
    let last = w.journals.get(&id).and_then(|j| {
        j.iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::Job(j) } if j.id == job_id => Some(j.clone()),
            _ => None,
        })
    });
    match last {
        Some(job) if job.state.running() => {
            w.push(id, agent(Event::Job(Job { state: JobState::Stopped, ..job })), false);
            Message::Ok
        }
        _ => Message::Error { message: "эта задача уже не идёт".into() },
    }
}

/// Go back to `checkpoint` of session `id`: a dry run names the files.
pub(crate) fn rewind(w: &mut World, id: u64, checkpoint: String, dry: bool) -> Message {
    let busy = w.sessions.iter().any(|s| s.id == id && matches!(s.state, State::Working | State::Waiting));
    if busy && !dry {
        return Message::Error { message: "агент работает: дождитесь конца хода или остановите его, потом возвращайте файлы".into() };
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let files = match checkpoint.as_str() {
        "cp-1" => vec![format!("{home}/projects/NovaOS/crates/nova-files/src/ops/copy.rs"), format!("{home}/projects/NovaOS/target/slow-tests.txt")],
        _ => vec![format!("{home}/projects/NovaOS/crates/nova-files/src/ops/copy.rs")],
    };
    w.push(id, agent(Event::Rewound(Rewound { checkpoint, dry, files, error: None, note: Some(NOTE.into()) })), false);
    Message::Ok
}

/// The plan of session 11 answered: accepted, it leaves plan mode and works.
pub(crate) fn plan_answered(world: Arc<Mutex<World>>, id: u64, decision: Decision) {
    let mut w = world.lock().unwrap();
    let mode = match decision {
        Decision::Allow => Some(Autonomy::Ask),
        Decision::AllowSession => Some(Autonomy::AcceptEdits),
        Decision::Deny => None,
    };
    if let Some(mode) = mode {
        w.push(id, agent(Event::Mode { mode }), false);
        if let Some(s) = w.info(id) {
            s.autonomy = mode;
        }
    }
    let text = if mode.is_some() { "План принят — начинаю с первого шага." } else { "Хорошо, доработаю план: что поменять?" };
    w.push(id, agent(Event::Text { id: format!("plan-{}", now_ms()), delta: text.into() }), false);
    w.push(id, agent(Event::TurnFinished { ok: true, error: None }), false);
    w.set_state(id, State::Idle);
}
