// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The hub's own thread: it owns the [`Hub`] and takes everything in as
//! messages, one at a time.
//!
//! Client threads send requests with a channel for the reply, agents'
//! followers send their events, the writer thread sends journals read back
//! from disk, a profile's reader the server and key it read, the host
//! door agents' commands out of their cage, the memory watcher says when memory runs low. Between
//! messages the thread sleeps until the hub's next deadline (an idle agent
//! to stop, a quiet agent to warn about), or without a timer when there
//! is none.

use crate::{files::Stored, hub::Hub, server::Client};
use nova_agent::{
    wire::{Entry, Message, Request},
    Endpoint, Event,
};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::Instant,
};

pub enum Msg {
    #[cfg(test)]
    PhoneD1Read {client:Client,read:crate::phone::d1_fixture::Read,guard:crate::phone::d1_fixture::Guard,
        reply:Sender<Result<crate::phone::d1_fixture::Captured,String>>},
    /// One turn of the phone owner (`phone::owner::run`): the release guard and its gated effect, in the actor.
    #[cfg(any(test, feature = "phone-owner"))]
    PhoneTurn(Box<dyn FnOnce(&mut Hub) + Send>),
    #[cfg(test)]
    PhoneD1Control {change:crate::phone::d1_fixture::OwnerControl,reply:Sender<Result<(),String>>},
    #[cfg(test)]
    PhoneD1 { client: Client, project: Option<String>, req: Option<Request>, say: bool, files: Vec<crate::files::Stored>,
        guard: Box<dyn FnOnce(&Hub)->bool + Send>, reply: Sender<Message> },
    PhoneList { permit: crate::phone::authority::Permit, client: Client, project: String, request: Request,
        reply: Sender<Result<nova_phone::Body, nova_phone::ErrorCode>> },
    PhonePersist { path: std::path::PathBuf, line: String, done: Box<dyn FnOnce() + Send> },
    PhoneDisk(Box<dyn FnOnce() + Send>),
    PhoneCheck { project: String, session: u64, reply: Sender<bool> },
    Phone { permit: crate::phone::authority::Permit, client: Client, project: String, req: Request, reply: Sender<Message> },
    PhoneOverview { permit: crate::phone::authority::Permit, reply: Sender<Vec<nova_phone::Project>> },
    PhoneFlush(Sender<()>),
    PhoneGone { authority: std::sync::Arc<crate::phone::authority::Authority>, client: u64 },
    PhoneReduce { authority: std::sync::Arc<crate::phone::authority::Authority>, device: crate::phone::Device,
        reply: Sender<Result<(), String>> },
    PhoneRevoke { authority: std::sync::Arc<crate::phone::authority::Authority>, device: String, reply: Sender<Result<(), String>> },
    ProjectChanged(Box<crate::hub::project_io::Completed>),
    /// `projects.json` changed on disk ([`crate::projects_watch`]).
    ProjectsFile,
    /// A project's board was written, or could not be (`hub/board`): the next one goes.
    BoardSaved { project: String, error: Option<String> },
    /// A client's request; the reply goes back on `reply`, now or later.
    Request { client: Client, req: Request, reply: Sender<Message> },
    /// A user message whose files the client's thread copied ([`crate::files`]).
    Say {
        id: u64,
        text: String,
        files: Vec<Stored>,
        follow: nova_agent::follow::Follow,
        aside: Option<nova_agent::aside::Carried>,
        reaction: Option<nova_agent::reaction::Reaction>,
        reply: Sender<Message>,
    },
    /// Session `id`'s folder, for a client's thread sending its files on
    /// to a host (`None`: no such session).
    Folder { id: u64, reply: Sender<Option<String>> },
    /// The client is gone.
    Gone(u64),
    /// An event of session `.0`'s agent of generation `.1`, and its place
    /// in that agent's lane, freed when the message is dropped
    /// ([`crate::hub::Credit`]).
    Event(u64, u32, Event, crate::hub::Credit),
    /// Session `.0`'s journal as read from disk for load `.1` (a load the
    /// hub no longer waits for is ignored).
    Loaded(u64, u64, Vec<Entry>),
    /// Reopened task's last confirmed evidence, read on the writer thread.
    ProjectRecordRestored(u64, Box<crate::hub::project_summary::Observed>),
    /// Session `.0`'s CLI session read back for load `.1`: its entries and
    /// their lines ([`crate::hub`]'s `past`).
    Past(u64, u64, Vec<Entry>, String),
    /// Session `.0`'s LLM profile, read for its agent's start of generation `.1`.
    /// A profile read, and the window its server holds.
    Resolved(u64, u32, Result<Endpoint, String>, Option<u64>),
    /// Filesystem discovery for a particular agent start completed.
    Prepared(u64, u32, Box<crate::hub::Prepared>),
    /// A save changed the soul of these running Dispatchers: their quick block and the note ([`crate::hub::Hub::on_soul`]).
    Soul(Vec<(u64, Option<String>, String)>),
    /// Session `.0`'s handoff to another CLI, made for generation `.1`.
    Handoff(u64, u32, crate::hub::Built),
    /// A step of a dispatcher's digest ([`crate::hub::Compacted`]).
    Compact(u64, crate::hub::Compacted),
    /// A short name for session `.0`, made by a model ([`crate::hub::Naming`]).
    Named(u64, String),
    /// Session `.0`'s quick phrase for its talk's turn `.1` (none: nothing to say).
    Quick(u64, u64, Option<String>),
    /// Whom phrase `.1` the talk with session `.0` heard was said to ([`crate::hub::Hub::on_whom`]).
    Whom(u64, u64, nova_agent::whom::Whom),
    /// The service model's word on whether session `.0`'s turn that ended
    /// at journal entry `.1` asks the person: the question, or `None`
    /// ([`crate::hub`]'s `asks`).
    Judged(u64, u64, Option<String>),
    /// What profile `.1`'s server named session `.0` (`None`: nothing).
    NamedOn(u64, String, Option<String>),
    /// The known issues of session `.0`'s folder, read for its bug hunt's run ([`crate::hub`]'s `known`).
    Issues(u64, Result<Vec<nova_agent::known::Issue>, String>),
    /// A GitHub event and the sessions waiting for it whose folder is its
    /// repository's ([`crate::hub`]'s `trigger`).
    Github(Box<nova_agent::trigger::GithubEvent>, Vec<u64>),
    /// CI failed on a default branch, and the (dispatcher, task) of open work
    /// in its repository ([`crate::hub`]'s `ci_news`).
    CiFailed(Box<nova_agent::trigger::GithubEvent>, Vec<(u64, u64)>),
    /// A pull request the merge train took off, and who made it ([`crate::hub::returned`]).
    Returned(Box<nova_agent::trigger::GithubEvent>, Box<crate::hub::returned::Owner>),
    /// Whether a waiting return still stands, by its key (`Some`: why not).
    ReturnedChecked(String, Option<&'static str>),
    /// A closed session as read from disk to be reopened (`None`: no such
    /// closed session), and who asked ([`crate::hub::Hub::on_reopened`]).
    Reopened(Box<crate::hub::Reopening>, Option<Box<nova_agent::wire::SessionInfo>>),
    /// The closed sessions, each with when it was archived, read for
    /// dispatcher `.0`'s archive ([`crate::hub::Hub::on_archived`]).
    Archived(u64, Vec<(nova_agent::wire::SessionInfo, i64)>, std::sync::mpsc::Sender<nova_agent::wire::Message>),
    /// A session's work read before it is archived ([`crate::hub::Hub::on_done_checked`]).
    DoneChecked(Box<crate::hub::Checking>),
    /// A chat's work read for «Проверить и закрыть» ([`crate::hub::Hub::on_close_looked`]).
    CloseLooked(Box<crate::hub::Looked>),
    /// Closed session `.0` as read from disk to be erased for good (`None`:
    /// no such closed session), and who asked ([`crate::hub::Hub::on_erasing`]).
    Erasing(u64, Option<Box<nova_agent::wire::SessionInfo>>, std::sync::mpsc::Sender<nova_agent::wire::Message>),
    /// Session `.0` is erased for good, all of it ([`crate::hub::Hub::on_erased`]).
    Erased(u64),
    /// The closed sessions that went to the archive with session `.0`, read
    /// to come back with it; `.1`: the dispatcher bringing it ([`crate::hub::Hub::on_back_with`]).
    BackWith(u64, Option<u64>, Vec<nova_agent::wire::SessionInfo>),
    /// The account each CLI is signed in to ([`crate::hub::ask_accounts`]).
    Accounts(Vec<(crate::hub::Login, String)>),
    /// The limits of login `.0` as its provider told them now, with the
    /// account they are of, or why not ([`crate::hub::Hub::on_usage`]).
    Usage(crate::hub::Login, Result<(String, nova_agent::usage::Fetched), String>),
    /// An agent's command out of its cage ([`crate::host`]).
    Host(crate::hub::host::Ask),
    /// The host door's connection `.0` closed.
    HostGone(u64),
    /// Session `.0`'s worktree, made or not ([`crate::hub::Isolated`]).
    Isolated(u64, crate::hub::Isolated),
    /// Reopened session `.0`'s worktree, made again or not ([`crate::hub::Restore`]).
    Restored(u64, crate::hub::Restore),
    /// Session `.0` moved to another folder, or why not ([`crate::hub::Relocated`]).
    Relocated(u64, Box<crate::hub::Relocated>),
    /// A thread asks to destroy something in checkout `.0` and waits for
    /// the answer ([`crate::hub::Hub::on_lease`]).
    Lease(std::path::PathBuf, Option<u64>, crate::hub::LeaseAnswer),
    /// The lease on checkout `.0` is let go ([`crate::hub::Hub::on_removed`]).
    Removed(std::path::PathBuf),
    /// A sweep of «Освободить место» ended ([`crate::hub::Hub::on_reclaimed`]).
    Reclaimed,
    /// A step of closed session `.0`'s command on archive, and the notice
    /// it is worth when it failed ([`crate::hub::Hub::on_settle`]).
    Settle(u64, nova_agent::Event, Option<String>),
    /// The agent CLIs' own sessions, read anew by reading thread `.0` ([`crate::hub::history`]).
    History(u64, Vec<nova_agent::history::Past>),
    /// The kernel says memory is short.
    Pressure,
    /// The disk refused a write to the file at `.0` (the error), or takes
    /// them again (`None`) ([`crate::journal::Trouble`]).
    Disk(std::path::PathBuf, Option<String>),
    /// The wall clock jumped: the machine woke, or the time was set ([`crate::clock`]).
    Clock,
    /// Session `.0`'s files went back to a git checkpoint, or would
    /// ([`crate::hub::Hub::on_rewound`]).
    Rewound(u64, nova_agent::Rewound),
    /// «Охрана»'s review of session `.0`'s changes ([`crate::hub`]'s `guard`).
    Reviewed(u64, Result<Vec<nova_agent::guard::Finding>, String>),
    /// An observer's answer about task `.0`'s turn, for its dispatcher `.1` ([`crate::hub`]'s `observe`).
    Observed(u64, u64, Result<nova_agent::observe::Seen, String>),
    /// The scribe's journal of dispatcher `.0` after its turn ([`crate::hub`]'s `scribe`).
    Scribed(u64, Result<nova_agent::scribe::Journal, String>),
    /// An observer's answer about dispatcher `.0`'s turn: «Честность отчёта», «Цель» or «Роли» ([`crate::hub`]'s `honesty`).
    Reported(u64, nova_agent::observe::Direction, Result<nova_agent::observe::Seen, String>),
    /// A skill or plugin put where Claude Code loads it past «Настроить»,
    /// and its check ([`crate::installs`]).
    Installed(Box<crate::installs::Found>),
    /// «Задачи на других устройствах» turned on or off in `settings.json` ([`crate::settings_watch`]).
    RemoteAccess(bool),
    /// Write everything down and stop; say when done.
    Stop(Sender<()>),
}

pub fn run(mut hub: Hub, inbox: Receiver<Msg>) {
    loop {
        let msg = match hub.next_deadline() {
            Some(at) => match inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match inbox.recv() {
                Ok(msg) => Some(msg),
                Err(_) => return,
            },
        };
        let now = Instant::now();
        if let Some(msg) = msg {
            if !dispatch(&mut hub, msg, now) {
                return;
            }
        }
        hub.tick(now);
    }
}

/// Take one message in. False when the hub is to stop.
pub fn dispatch(hub: &mut Hub, msg: Msg, now: Instant) -> bool {
    match msg {
        #[cfg(any(test, feature = "phone-owner"))]
        Msg::PhoneTurn(turn) => turn(hub),
        #[cfg(test)]
        Msg::PhoneD1Control {change,reply}=>{let _=reply.send(change(hub));}
        #[cfg(test)]
        Msg::PhoneD1Read {client,read,guard,reply}=>{let _=reply.send(crate::phone::d1_fixture::read_in_actor(hub,&client,read,guard));}
        #[cfg(test)]
        Msg::PhoneD1 {client,project,req,say,guard,files,reply}=>{
            let allowed=client.phone.as_ref().is_some_and(|p|p.client_is(client.id)&&p.allows(project.as_deref())&&(!say||p.say_allowed()));
            if !allowed || !guard(hub) {let _=reply.send(Message::Error {message:"D1 fixture proof/scope denied".into()});}
            else {
                if let Some(permit)=&client.phone {hub.phone_read_scope(client.id,project.clone().unwrap_or_default(),permit.clone());}
                match req {
                    Some(Request::Say {id,text,..}) if !files.is_empty()=>hub.phone_files(&client,project.as_deref().unwrap_or_default(),id,text,files,reply,now),
                    Some(req)=>hub.phone(&client,project.as_deref().unwrap_or_default(),req,reply,now),
                    None=>{let _=reply.send(Message::Ok);}
                }
            }
        }
        Msg::ProjectChanged(completed) => hub.on_project_changed(*completed),
        Msg::ProjectsFile => hub.on_projects_file(),
        Msg::BoardSaved { project, error } => hub.on_board_saved(project, error),
        Msg::Phone { permit, mut client, project, req, reply } => {
            if permit.client_is(client.id) && permit.allows(Some(&project)) && (!matches!(req, Request::Say { .. }) || permit.say_allowed()) {
                client.phone = Some(permit);
                hub.phone(&client, &project, req, reply, now);
            }
            else { let _ = reply.send(Message::Error { message: "revoked phone authority".into() }); }
        }
        Msg::PhoneOverview { permit, reply } => {
            let projects = if permit.allows(None) {
                let projects = hub.phone_overview(permit.projects());
                hub.phone_read_scope(permit.client(), String::new(), permit); projects
            } else { vec![] };
            let _ = reply.send(projects);
        }
        Msg::PhoneGone { authority, client } => { hub.drop_client(client); authority.gone(client); }
        Msg::PhoneReduce { authority, device, reply } => {
            let result = authority.reduced(device).map(|clients| { for client in clients { hub.drop_client(client); } })
                .map_err(|e| e.to_string());
            let _ = reply.send(result);
        }
        Msg::PhoneRevoke { authority, device, reply } => {
            let result = authority.revoke(&device).map(|clients| { for client in clients { hub.drop_client(client); } })
                .map_err(|e| e.to_string());
            let _ = reply.send(result);
        }
        Msg::PhoneFlush(reply) => hub.phone_flush(reply),
        Msg::PhoneList { permit, client, project, request, reply } => {
            let result = if permit.client_is(client.id) && permit.allows(Some(&project)) {
                hub.phone_read_scope(client.id, project.clone(), permit);
                hub.phone_list(&client, &project, request)
            }
                else { Err(nova_phone::ErrorCode::Unauthorized) };
            let _ = reply.send(result);
        }
        Msg::PhoneDisk(work) => hub.phone_disk(work),
        Msg::PhonePersist { path, line, done } => hub.phone_persist(path, line, done),
        Msg::PhoneCheck { project, session, reply } => { let _ = reply.send(hub.phone_member(&project, session)); }
        Msg::Request { client, req, reply } => hub.handle(&client, req, reply, now),
        Msg::Say { id, text, files, follow, aside, reaction, reply } => {
            let text = crate::hub::brought::words(text, reaction.as_ref());
            hub.carry(id, crate::hub::Brought::new(aside, reaction));
            hub.say_with(id, &text, files, follow, reply, now)
        }
        Msg::Folder { id, reply } => {
            let _ = reply.send(hub.folder_of(id));
        }
        Msg::Gone(client) => hub.drop_client(client),
        Msg::Event(id, generation, event, _credit) => hub.on_event(id, generation, event, now),
        Msg::Loaded(id, load, entries) => hub.on_loaded(id, load, entries),
        Msg::Past(id, load, entries, lines) => hub.on_past(id, load, entries, lines),
        Msg::Resolved(id, generation, endpoint, served) => hub.on_resolved(id, generation, endpoint, served, now),
        Msg::Prepared(id, generation, prepared) => hub.on_prepared(id, generation, *prepared, now),
        Msg::Soul(changed) => hub.on_soul(changed),
        Msg::Handoff(id, generation, built) => hub.on_handoff(id, generation, built, now),
        Msg::Compact(id, back) => hub.on_compact(id, back),
        Msg::Named(id, name) => hub.on_named(id, name),
        Msg::Quick(id, turn, phrase) => hub.on_quick(id, turn, phrase),
        Msg::Whom(id, n, verdict) => hub.on_whom(id, n, verdict, now),
        Msg::Judged(id, seq, asks) => hub.on_judged(id, seq, asks, now),
        Msg::NamedOn(id, profile, name) => hub.on_named_on(id, &profile, name, now),
        Msg::Issues(id, issues) => hub.on_issues(id, issues, now),
        Msg::Github(event, ids) => hub.on_github_for(*event, ids, now),
        Msg::CiFailed(event, found) => hub.on_ci_failed_for(*event, found, now),
        Msg::Returned(event, owner) => hub.on_returned(*event, *owner, now),
        Msg::ReturnedChecked(key, stale) => hub.on_returned_checked(key, stale, now),
        Msg::Reopened(asked, info) => hub.on_reopened(*asked, info.map(|i| *i), now),
        Msg::ProjectRecordRestored(id, seen) => hub.on_project_record(id, *seen),
        Msg::Archived(by, closed, reply) => hub.on_archived(by, closed, reply),
        Msg::DoneChecked(c) => hub.on_done_checked(*c),
        Msg::CloseLooked(l) => hub.on_close_looked(*l),
        Msg::Erasing(id, info, reply) => hub.on_erasing(id, info.map(|i| *i), reply),
        Msg::Erased(id) => hub.on_erased(id),
        Msg::BackWith(root, by, gone) => hub.on_back_with(root, by, gone, now),
        Msg::Accounts(accounts) => hub.on_accounts(accounts),
        Msg::Usage(login, read) => hub.on_usage(login, read),
        Msg::Host(ask) => hub.on_host(ask, now),
        Msg::HostGone(token) => hub.host_gone(token, now),
        Msg::Isolated(id, made) => hub.on_isolated(id, made),
        Msg::Lease(path, by, answer) => hub.on_lease(path, by, answer),
        Msg::Removed(path) => hub.on_removed(path),
        Msg::Reclaimed => hub.on_reclaimed(),
        Msg::Restored(id, done) => hub.on_restored(id, done),
        Msg::Relocated(id, moved) => hub.on_relocated(id, *moved),
        Msg::Settle(id, event, failed) => hub.on_settle(id, event, failed),
        Msg::History(reader, sessions) => hub.on_history(reader, sessions),
        Msg::Rewound(id, rewound) => hub.on_rewound(id, rewound),
        Msg::Reviewed(id, result) => hub.on_reviewed(id, result),
        Msg::Observed(task, dispatcher, seen) => hub.on_observed(task, dispatcher, seen),
        Msg::Scribed(dispatcher, journal) => hub.on_scribed(dispatcher, journal),
        Msg::Reported(dispatcher, dir, seen) => hub.on_reported(dispatcher, dir, seen),
        Msg::Pressure => {
            let n = hub.drop_cold();
            trim();
            tracing::info!(journals = n, "memory is short: unused journals unloaded");
        }
        Msg::Clock => hub.on_clock(now),
        Msg::Installed(found) => hub.on_installed(*found),
        Msg::RemoteAccess(on) => hub.set_remote(on, now),
        Msg::Disk(path, err) => hub.on_disk(&path, err),
        Msg::Stop(done) => {
            hub.shutdown();
            let _ = done.send(());
            return false;
        }
    }
    true
}

/// Give freed memory back to the system.
fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only walks the allocator's own free lists.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn the_actor_answers_requests_and_writes_everything_down_on_stop() {
        let dir = scratch();
        let (w, inbox_rx) = World::detached(dir.clone());
        let (inbox, client, seen) = (w.inbox.clone(), w.client.clone(), w.seen_rx);
        let actor = std::thread::spawn(move || run(w.hub, inbox_rx));
        let ask = |req: Request| {
            let (reply, answer) = mpsc::channel();
            inbox.send(Msg::Request { client: client.clone(), req, reply }).unwrap();
            answer.recv_timeout(Duration::from_secs(5)).unwrap()
        };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id } = ask(Request::Create { provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: Default::default(), profile: None, role: Default::default(), parent: None }) else { panic!() };
        ask(Request::Attach { id, after: 0 });
        assert_eq!(ask(Request::say(id, "hi")), Message::Ok);
        assert_eq!(seen.recv_timeout(Duration::from_secs(5)).map(|l| l.contains("\"hi\"")), Ok(true));
        let (done, stopped) = mpsc::channel();
        inbox.send(Msg::Stop(done)).unwrap();
        stopped.recv_timeout(Duration::from_secs(5)).unwrap();
        actor.join().unwrap();
        assert_eq!(crate::journal::read(&dir.join(format!("{id}.jsonl"))).len(), 1, "on disk when the actor stops");
        let _ = std::fs::remove_dir_all(dir);
    }
}
