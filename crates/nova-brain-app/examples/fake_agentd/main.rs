// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A stand-in for `nova-agentd` with a canned conversation: screenshots
//! and checks of the Помощник window without real agents or the user's
//! service.
//!
//! ```text
//! cargo run --release -p nova-brain-app --example fake_agentd -- /tmp/run/nova/agent.sock
//! ```
//!
//! Session 1 waits for a permission after a markdown answer and two tool
//! calls; 2 is an older chat whose last turn failed (a rate limit), 3
//! waits for a dangerous permission (`rm -rf`); 4 fixes a test: a plan, a picture the
//! user gave (a PNG made at start in the temporary folder), edits as diffs
//! and an edit waiting for a permission; 5 asked «Какие у меня проекты?»
//! and got a rich Markdown answer (`rich.md` next to this folder: headings,
//! emphasis, links and paths, nested and task lists, a quote, a rule, a
//! wide table, code in five languages, an SVG chart, HTML and mermaid
//! previews). A message to session 5, or one that asks about projects, is
//! answered with that answer streamed in pieces; a message to any other
//! session is answered by a plan, an edit and a short reply streamed in
//! pieces (one every `--piece-ms`, 120 ms by default), the way an agent types;
//! a message about Docker waits for a permission to install it instead
//! (the command bar's «Спросить Nova» checks), and one about a format asks
//! which one with options (`AskUserQuestion`), answered with `Reply`;
//! answering the permission runs the command. New sessions are made as
//! asked. Files given with a message are not copied: the journal keeps
//! their paths as given, and the reply names them first.
//!
//! The dispatcher (`Request::Dispatcher`) is made on first ask; with
//! `--dispatcher` it is there from the start (session 6) with two tasks
//! under it (7 runs a plan, 8 waits for a permission) and a conversation
//! that has the service's «[обновления задач]» in it. A message to it is
//! answered shortly, as its instructions ask: one that asks for a task
//! starts one (a session under it), whose end comes back later as an
//! update and is told by the dispatcher; «да» lets the waiting task go on.
//!
//! Projects are kept in memory (`projects.rs`): a project's dispatcher
//! starts its tasks on the CLI of the project's tasks role, as the service
//! does.
//!
//! With `--mockup`, session 9 is the scene of the approved mockup
//! (`design/brain/index.html`, `mockup.rs`): its agent at work on a plan.
//!
//! Windows following the session list (`Request::FollowSessions`) hear
//! every session opened, changed or closed, by any client (`listing.rs`).
//!
//! The CLIs' own sessions (`Request::History`) are a few canned ones in
//! the user's projects (`history.rs`); a chat put in a worktree gets a
//! worktree's folder name, without git.
//! With `--dispatcher --rounds`, session 6 goes on with rounds and updates the
//! dispatcher keeps silent on, then the result (`dispatcher.rs`).
//! With `--work`, sessions 10 and 11 show the work beside the turn
//! (`work.rs`): a subagent and a background job, checkpoints to go back
//! to, and a plan waiting in plan mode.
//! With `--forge DIR`, session 10 is the branch on its way out (`forge.rs`):
//! a repository in `DIR/work`, a dev server, an agent that writes the
//! commit message and the pull request the panes ask for.
//! With `--terminal`, session 12 is the scene of «Терминал» (`terminal.rs`):
//! a folder `ls --color` paints, `colors.sh`, and the agent's tab running
//! a stand-in for `cargo test`.
//! With `--repeat`, session 13 is a task that repeats and session 21 one run
//! by GitHub events (`repeat.rs`).
//! With `--links DIR`, session 14 answers with a path that has spaces in
//! it, to a recording made in `DIR` (`links.rs`).
//! With `--review DIR`, session 15 is the scene of reviewing a session's
//! work (`review.rs`): its changes, its context, its answers to comments.
//! With `--subtasks`, session 30 is a chat with its own subtasks (`subtasks.rs`).
//! With `--asks`, session 40 is a task that ended its turn asking in words (`asks.rs`).
//! With `--question`, session 41 is a dispatcher's task waiting on a question with options (`question.rs`).
//! With `--rhythm FILE` (`[[ms, chars, bytes], …]`), the rich answer comes in
//! that recorded stream's pieces and pauses (`rhythm.rs`).
//! A connection to `SOCKET.drop` is a restart as the clients see it (`restart.rs`).
//! «Обновить» of the limit chip's menu (`Request::RefreshLimits`) reads
//! the demo account's limits anew after a short wait (`usage.rs`); with
//! `NOVA_FAKE_LIMITS=fail` it says the sign-in expired instead.
//! With `--limit`, session 16 is a chat the subscription's limit stopped,
//! going on by itself at the next reset (`limit.rs`).
//! With `--queue`, sessions 22 and 23 show the queue over the composer
//! (`queue.rs`): one working with two messages queued, one held.
//! With `--switch` (not with `--queue`), sessions 22 and 23 are the scene of another agent
//! taking a chat over (`switch.rs`).

mod args;
mod restart;
mod asks;
mod question;
mod companion;
mod dispatcher;
mod erase;
mod history;
mod limit;
mod links;
mod listing;
mod forge;
mod mockup;
mod projects;
mod queue;
mod react;
mod remote;
mod repeat;
mod replies;
mod reclaim;
mod review;
mod rhythm;
mod scene;
mod shots;
mod states;
mod status;
mod subtasks;
mod switch;
mod tidy;
mod usage;
mod terminal;
mod work;
mod world;

use nova_agent::{
    wire::{Entry, Item, Message, Request, Role, SessionInfo, State, Summary, UPDATES},
    Approval, Autonomy, ChangeKind, Decision, Event, FileDiff, Limits, PlanItem, PlanStatus,
    Progress, Provider, Tool, DIFF_LIMIT,
};
use replies::*;
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use dispatcher::*;
use scene::*;
use world::*;

fn handle(world: &Arc<Mutex<World>>, client: u64, req: Request) -> Message {
    let mut w = world.lock().unwrap();
    let selected = match &req {
        Request::CreateOn(nova_agent::wire::ChatOn { login: Some(nova_agent::wire::TaskLogin::Account(id)), .. }) => Some(*id),
        _ => None,
    };
    match req {
        req @ (Request::ArchiveFinished { .. } | Request::Finished { .. } | Request::Subtask { .. } | Request::CloseCheck { .. }) => tidy::handle(&mut w, req),
        Request::Work { project } => status::work(&w, project),
        // Talking by voice: the stand-in has no quick voice.
        Request::Talk { .. } | Request::QuickSaid { .. } | Request::Unheard { .. } => Message::Ok,
        // A project dispatcher's tool asks it, never the window.
        Request::CreateTask { .. } | Request::FinishedTasks { .. } | Request::AskArchive { .. }
        | Request::CloseDone { .. } | Request::DispatcherSettings { .. } => {
            Message::Error { message: "the stand-in service has no dispatchers' tools".into() }
        }
        // Настройки → Телефон asks it, never Помощник's window.
        Request::PhoneAccess => Message::Error { message: "the stand-in service has no phone access".into() },
        req @ (Request::History | Request::Isolate { .. } | Request::Relocate { .. } | Request::Resume { .. } | Request::RemoveWorktree { .. }) => history::handle(&mut w, req),
        Request::RefreshLimits { .. } => {
            drop(w);
            usage::refresh(world)
        }
        Request::List => Message::Sessions {
            sessions: w.sessions.clone(),
            limits: w.limits(),
        },
        Request::Create {
            provider,
            cwd,
            model,
            autonomy,
            profile,
            parent,
            ..
        } | Request::CreateOn(nova_agent::wire::ChatOn { provider, cwd, model, autonomy, profile, parent, .. }) => {
            let id = w.next_id;
            w.next_id += 1;
            let mut s = session(id, provider, &cwd, model.as_deref(), "", State::Asleep);
            s.autonomy = autonomy;
            s.account = selected;
            s.profile = profile;
            s.parent = parent;
            w.sessions.insert(0, s);
            Message::Created { id }
        }
        Request::Attach { id, after } => {
            let Some(info) = w.sessions.iter().find(|s| s.id == id).cloned() else {
                return Message::Error {
                    message: format!("no session {id}"),
                };
            };
            let journal: Vec<Entry> = w.journals.get(&id).cloned().unwrap_or_default();
            let last_seq = journal.last().map_or(0, |e| e.seq);
            let pending = w.pending.get(&id).cloned().unwrap_or_default();
            if let Some((attached, tx)) = w.clients.get_mut(&client) {
                attached.insert(id);
                for entry in journal.into_iter().filter(|e| e.seq > after) {
                    let _ = tx.send(serde_json::to_string(&Message::Entry { id, entry }).unwrap());
                }
            }
            Message::Attached {
                info: Box::new(info),
                last_seq,
                pending,
            }
        }
        Request::Detach { id } => {
            if let Some((attached, _)) = w.clients.get_mut(&client) {
                attached.remove(&id);
            }
            Message::Ok
        }
        Request::Say { id, text, attachments, .. }
            if w.sessions
                .iter()
                .any(|s| s.id == id && s.role == Role::Dispatcher) =>
        {
            // Files go with a phrase said too (dropped while talking).
            w.push(id, Item::User { relayed: false, aloud: None, delivery: None,
                text: text.clone(), attachments, source: None, aside: None, reaction: None }, false);
            drop(w);
            match status::is_status(&text) {
                true => status::status_reply(world.clone(), id),
                false => dispatcher_reply(world.clone(), id, text),
            }
            Message::Ok
        }
        Request::Say { id, reaction: Some(r), .. } => {
            react::said(world.clone(), &mut w, id, r);
            Message::Ok
        }
        Request::Say { id, text, .. } if w.said_to_companion(id, &text) => Message::Ok,
        Request::Say { id, text, attachments, follow, aside, .. } if queue::said(&mut w, id, &text, &attachments, follow, aside.clone()).is_some() => Message::Ok,
        Request::Say {
            id,
            text,
            attachments,
            aside,
            ..
        } => {
            if let Some(s) = w.info(id) {
                if s.title.is_empty() {
                    s.title = text.chars().take(60).collect();
                }
            }
            let names: Vec<String> = attachments
                .iter()
                .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
                .collect();
            let rich = id == 5 || text.to_lowercase().contains("проект");
            let docker = text.to_lowercase().contains("docker");
            let format = text.to_lowercase().contains("формат");
            let forge = forge::forge_reply(world, id, &text) || review::review_reply(world, id, &text);
            w.push(
                id,
                Item::User { relayed: false, aloud: None, delivery: None,
                    text,
                    attachments,
                    source: None,
                    aside,
                    reaction: None,
                },
                false,
            );
            drop(w);
            if forge {
                return Message::Ok;
            }
            if rich {
                rich_reply(world.clone(), id);
                return Message::Ok;
            }
            if docker {
                ask_reply(world.clone(), id);
                return Message::Ok;
            }
            if format {
                question_reply(world.clone(), id);
                return Message::Ok;
            }
            let lead =
                (!names.is_empty()).then(|| format!("Получил вложения: {}. ", names.join(", ")));
            reply(world.clone(), id, None, lead);
            Message::Ok
        }
        Request::Reply { id, approval, answers } => {
            w.push(id, Item::Answered { approval: approval.clone(), decision: Decision::Allow }, false);
            w.pending.entry(id).or_default().retain(|a| *a != approval);
            if approval.starts_with("question") {
                drop(w);
                reply(world.clone(), id, None, Some(format!("Ответ: {}. ", answers.join("; "))));
            }
            Message::Ok
        }
        // A server's question answered aloud in a talk: the answer, then the words.
        Request::AnswerSaid { id, approval, decision, heard } => {
            w.push(id, Item::Answered { approval: approval.clone(), decision }, false);
            w.push(id, Item::Voiced { approval: approval.clone(), heard }, false);
            w.pending.entry(id).or_default().retain(|a| *a != approval);
            Message::Ok
        }
        Request::Answer {
            id,
            approval,
            decision,
        } => {
            w.push(
                id,
                Item::Answered {
                    approval: approval.clone(),
                    decision,
                },
                false,
            );
            w.pending.entry(id).or_default().retain(|a| *a != approval);
            drop(w);
            if approval == work::PLAN_APPROVAL {
                work::plan_answered(world.clone(), id, decision);
                return Message::Ok;
            }
            let then = (decision != Decision::Deny).then(|| {
                (
                    "t9".to_string(),
                    Tool::Command {
                        command: "sudo apt install -y docker.io".into(),
                        cwd: None,
                    },
                )
            });
            reply(world.clone(), id, then, None);
            Message::Ok
        }
        Request::Interrupt { id } => {
            w.push(
                id,
                agent(Event::TurnFinished {
                    ok: false,
                    error: Some("остановлено пользователем".into()),
                }),
                false,
            );
            w.set_state(id, State::Idle);
            Message::Ok
        }
        Request::Queued { id, n, action } => queue::act(&mut w, id, n, action),
        Request::ResumeQueue { id } => queue::resume(&mut w, id),
        Request::Close { id } => {
            if let Some(at) = w.sessions.iter().position(|s| s.id == id) {
                let closed = w.sessions.remove(at);
                w.archived.push(closed);
            }
            Message::Ok
        }
        // As the service: work in the tree is asked about first, then the whole tree goes.
        Request::CloseTree { id, with_work } => {
            use nova_agent::at_work::{seen_at_work, under, Working};
            let tree: Vec<u64> = std::iter::once(id).chain(under(&w.sessions, id)).collect();
            let working: Vec<Working> = w.sessions.iter().filter(|s| tree.contains(&s.id)).filter_map(|s| seen_at_work(s).map(|why| Working { id: s.id, title: s.title.clone(), why })).collect();
            if !working.is_empty() && !with_work {
                return Message::AtWork { id, going: tree.len(), working };
            }
            for k in tree {
                if let Some(at) = w.sessions.iter().position(|s| s.id == k) {
                    let closed = w.sessions.remove(at);
                    w.archived.push(closed);
                }
            }
            Message::Ok
        }
        // The conversations that have the text: the user's words and the agent's answers.
        Request::Find { text } => {
            let wanted = text.trim().to_lowercase();
            let has = |e: &Entry| match &e.item {
                Item::User { text, .. } => text.to_lowercase().contains(&wanted),
                Item::Agent { event: Event::Text { delta, .. } } => delta.to_lowercase().contains(&wanted),
                _ => false,
            };
            // The archive is searched as the list is.
            let all = w.sessions.iter().chain(&w.archived).map(|s| s.id);
            let ids = all.filter(|id| w.journals.get(id).is_some_and(|j| j.iter().any(has))).collect();
            Message::Found { text, ids }
        }
        Request::Delete { id } => erase::delete(&mut w, id),
        Request::Archive => Message::Archive { sessions: w.archived.iter().rev().cloned().collect(), closed_at: Default::default() },
        Request::Reopen { id, .. } => match w.archived.iter().position(|s| s.id == id) {
            Some(at) => {
                let mut back = w.archived.remove(at);
                back.state = State::Asleep;
                w.sessions.push(back);
                Message::Ok
            }
            None if w.sessions.iter().any(|s| s.id == id) => Message::Ok,
            None => Message::Error { message: format!("no session {id}") },
        },
        // A new mode is the session's at once, as a CLI that switches live.
        Request::Configure { id, autonomy, .. } => {
            if let Some(mode) = autonomy {
                if let Some(s) = w.info(id) {
                    s.autonomy = mode;
                }
                w.push(id, agent(Event::Mode { mode }), false);
            }
            Message::Ok
        }
        Request::StopJob { id, job } => work::stop_job(&mut w, id, &job),
        Request::Rewind { id, checkpoint, dry } => work::rewind(&mut w, id, checkpoint, dry),
        // No CLI runs here to ask.
        Request::Mcp { .. } | Request::Asked { .. } => Message::Error { message: "no agent runs in the stand-in service".into() },
        Request::CheckBack { .. } | Request::SettleItem { .. } | Request::Routines | Request::TellUser { .. } => Message::Ok,
        // Kept as set; a run now is its task told again, done at once.
        Request::Repeat { id, repeat } => match w.info(id) {
            Some(s) => {
                s.repeat = repeat;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::CancelResume { id } => limit::cancel(&mut w, id),
        Request::RunNow { id } => {
            let now = nova_agent::repeat::zone::at(&nova_agent::repeat::zone::Local, jiff::Timestamp::now());
            let Some(repeat) = w.info(id).and_then(|s| s.repeat.as_mut()) else {
                return Message::Error { message: format!("session {id} does not repeat") };
            };
            repeat.started(now);
            repeat.ended(now);
            let told = repeat.told();
            w.push(id, Item::said_by(nova_agent::repeat::SOURCE, told), false);
            Message::Ok
        }
        // «Кто делает»: kept as asked; the CLI is not checked here.
        Request::UseProfile { id, profile } => match w.info(id) {
            Some(s) => {
                s.profile = profile;
                s.model = None;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::UseAccount { id, account } => match w.info(id) {
            Some(s) => {
                s.account = account;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        // Another CLI takes the chat over: its mark, as the service journals it.
        Request::UseAgent { id, provider, profile, model, login } => {
            let Some(s) = w.info(id) else { return Message::Error { message: format!("no session {id}") } };
            let from = s.provider;
            s.account = match login { Some(nova_agent::wire::TaskLogin::Account(id)) => Some(id), _ => None };
            (s.provider, s.profile, s.model) = (provider, profile.clone(), model);
            let handed = nova_agent::handoff::Handed { from, to: provider, profile, kept: 4, total: 4, file: None, lost: false, compacted: None };
            w.push(id, Item::Handoff { handed }, false);
            Message::Ok
        }
        Request::Rename { id, title } => match w.info(id) {
            Some(s) => {
                s.title = title;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        // «/btw» and the guess, as a model would answer them.
        Request::Aside { .. } => Message::Said {
            text: "**PTY** — псевдотерминал: пара устройств, где программа видит обычный терминал, а читает и пишет его другая программа — \
                   здесь `nova-term`. Поэтому `ls` красит вывод, а `sudo` спрашивает пароль, как в настоящем окне терминала."
                .into(),
        },
        Request::Next { .. } => Message::Said { text: "Запусти тесты ещё раз".into() },
        // This UI client uses the full door, as its counterpart does with the real service.
        Request::TurnInput { .. } => Message::Error { message: "this request belongs to the calling secretary or dispatcher".into() },
        // The text of the file `FAKE_SUMMARY` names, when it is set (a real
        // chat's summary for a picture), else one of the built-in shape.
        Request::Summary { .. } => Message::Said {
            text: std::env::var_os("FAKE_SUMMARY").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| {
                "Тест падал из-за разбора пути с пробелом; разбор починен, PR #42 ждёт CI.\n\n\
                 ## Сделано\n- Нашли причину падения теста\n- Починили разбор пути в `path.rs`\n\n\
                 ## Проблемы\n- CI долго стоял в очереди — решено\n\n## Дальше\n- Дождаться зелёного CI и поставить метку `train`\n\n\
                 VERDICT: wait — ждёт зелёного CI"
                    .into()
            }),
        },
        Request::Github { .. } => Message::Ok,
        Request::Decisions => Message::Decisions { decisions: Vec::new() },
        Request::Ledger => Message::Ledger { entries: Vec::new() },
        Request::ProjectSummary { .. } | Request::ProjectEvidence { .. } => Message::Error { message: "the stand-in keeps no project journals".into() },
        Request::Goal { .. } | Request::Board { .. } => Message::Error { message: "the stand-in keeps no ledger and no board".into() },
        Request::Drain { .. } => Message::Error { message: "the stand-in service is not restarted for a release".into() },
        Request::Holding => Message::Holding { holding: 0 },
        Request::ProjectInstructions { .. } => Message::Error { message: "the stand-in keeps no projects' instructions".into() },
        Request::Reclaim { dry_run, ids } => reclaim::reclaimed(dry_run, &ids),
        Request::Snooze { id, until } => match w.info(id) {
            Some(s) => {
                s.snoozed = until;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::NotAQuestion { id } => match w.info(id).and_then(|s| s.asks.take()) {
            Some(_) => Message::Ok,
            None => Message::Error { message: format!("session {id} waits for no answer in words") },
        },
        // The user's «Забрать» on a task's card: the lease goes, as the service takes it back.
        Request::UserDesk { act: nova_agent::user_desk::Act::Revoke { task } } => match w.info(task) {
            Some(s) => {
                s.user_desk = None;
                Message::UserDesk { state: Box::default() }
            }
            None => Message::Error { message: format!("no session {task}") },
        },
        Request::UserDesk { .. } => Message::UserDesk { state: Box::default() },
        Request::Autopilot { id, on } => match w.info(id) {
            Some(s) => {
                s.autopilot = on;
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::Rest { id, rest } => match w.info(id) {
            Some(s) => {
                s.rest = rest;
                Message::Ok
            }
            None => Message::Error {
                message: format!("no session {id}"),
            },
        },
        Request::Effort { id, effort } => {
            if let Some(s) = w.sessions.iter_mut().find(|s| s.id == id) {
                s.effort = effort.filter(|e| !e.is_empty());
            }
            Message::Ok
        }
        // The dispatcher (of a project): the one there, else a new one.
        Request::Dispatcher { project, .. } => w.dispatcher(project),
        Request::Companion { of } => w.companion(of),
        // Built from its journal as the service builds it.
        Request::Brief { id } => match w.sessions.iter().find(|s| s.id == id).cloned() {
            Some(info) => {
                let entries = w.journals.get(&id).cloned().unwrap_or_default();
                let pending = w.pending.get(&id).cloned().unwrap_or_default();
                Message::Brief { brief: nova_agent::Brief::of(&info, &entries, &pending) }
            }
            None => Message::Error { message: format!("no session {id}") },
        },
        Request::Projects => Message::Projects {
            projects: w.projects.clone(),
        },
        Request::SaveProject { project } => w.save_project(*project),
        Request::DeleteProject { id } => w.delete_project(&id),
        Request::JoinProject { id, project } => w.join_project(id, project),
        Request::FollowSessions => w.follow_sessions(client),
        // The counts as they are now, and a new summary whenever a state changes.
        Request::Watch => {
            w.watchers.insert(client);
            Message::Summary {
                summary: w.summary(),
            }
        }
    }
}

fn serve(world: Arc<Mutex<World>>, client: u64, stream: UnixStream) {
    let Ok(mut out) = stream.try_clone() else {
        return;
    };
    let (tx, rx) = mpsc::channel::<String>();
    restart::opened(client, &stream);
    world
        .lock()
        .unwrap()
        .clients
        .insert(client, (HashSet::new(), tx.clone()));
    std::thread::spawn(move || {
        for mut line in rx {
            line.push('\n');
            if out.write_all(line.as_bytes()).is_err() {
                return;
            }
        }
    });
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        let reply = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                let reply = handle(&world, client, req);
                world.lock().unwrap().tell_listed();
                reply
            }
            Err(err) => Message::Error {
                message: format!("bad request: {err}"),
            },
        };
        if tx.send(serde_json::to_string(&reply).unwrap()).is_err() {
            break;
        }
    }
    world.lock().unwrap().clients.remove(&client);
    restart::closed(client);
}

fn main() {
    let args = args::Args::parse();
    let socket = &args.socket;
    if let Some(dir) = socket.parent() {
        std::fs::create_dir_all(dir).expect("socket folder");
    }
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).expect("bind the socket");
    eprintln!("fake nova-agentd on {}", socket.display());
    restart::listen(socket);
    let mut w = world(args.piece);
    args.fill(&mut w);
    w.live = true;
    let world = Arc::new(Mutex::new(w));
    if args.marks {
        states::stop_later(world.clone());
    }
    for (n, stream) in listener.incoming().enumerate() {
        let Ok(stream) = stream else { continue };
        let world = world.clone();
        std::thread::spawn(move || serve(world, n as u64 + 1, stream));
    }
}
