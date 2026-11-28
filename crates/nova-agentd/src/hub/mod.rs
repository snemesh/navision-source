// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions and the clients attached to them: the clients' requests.
//!
//! The hub is plain state, driven by one thread ([`crate::actor`]) with
//! the time passed in, so tests drive it directly. Agents' lives (start,
//! events, sleep, the watchdog) are in [`agents`].
//!
//! A journal nobody needs is unloaded: a session that sleeps and that no
//! client watches keeps only its last seq in memory. Attaching to it (or a
//! brief of it) reads the journal back on the writer thread; the reply
//! waits until then. The dispatcher and its tasks are in [`dispatch`],
//! what it may ask by its own door in [`door`]; agents' commands out of
//! their cage in [`host`]; short names for chats, made by a small model,
//! in [`name`]; the latest limits of each account, in [`limits`], read
//! from the providers when the window asks, in [`usage`];
//! «Охрана», which warns about risky steps of the agents, in [`guard`];
//! the chat a session continued from a CLI's own had there, in [`past`];
//! a dispatcher's rounds over its tasks and its rest, in [`rounds`];
//! archiving a session only once its work is done, in [`close_done`];
//! answers to an agent's question with options, in [`reply`]; the
//! dispatchers' updates, rounds and the messages waiting for a server,
//! kept over a restart of the service, in [`promises`]; going on by itself
//! after the subscription's limit, in [`resume`]; subtasks of an ordinary
//! task in [`subtask`], what their parent hears in [`parents`], what a task
//! may ask by its door in [`task_door`]; what one session does with its
//! journal and the clients watching it, in [`slot`].

mod agents;
mod archivable;
mod at_rest;
mod board;
mod archive;
mod cut_short;
mod honesty;
mod observe;
mod scribe;
mod scribe_items;
mod secretary;
mod voice_down;
mod voice_feed;
mod thoughts;
mod archive_ask;
mod ask_ids;
mod asked_server;
mod at_risk;
pub(crate) mod autopilot;
mod aside;
pub(crate) mod brought;
mod asked;
mod asks;
mod ci_news;
mod close_check;
mod close_done;
mod companion;
mod compact;
mod configure;
mod create;
mod create_task;
mod context;
mod control;
mod decisions;
// The phone's profile «Decisions»: pending cards and the answer through the existing consumers.
#[cfg(any(test, feature = "phone-owner"))]
pub(crate) mod phone_cards;
// The phone's activity: when a card was asked (docs/phone/b2-activity.md).
#[cfg(any(test, feature = "phone-owner"))]
mod phone_activity;
/// Secrets in a text masked as they leave the journal (handoff, summary, the phone's activity).
#[cfg(any(test, feature = "phone-owner"))]
pub(crate) use guard::masked;
mod disk;
#[cfg(test)] // the writer's owed writes as a chat lives them
mod disk_owed;
mod dispatch;
mod dispatcher_settings;
mod snapshots;
pub(crate) mod dispatch_access;
pub(crate) mod dispatch_skills;
mod door;
mod drain;
mod erase;
mod find;
mod follow_up;
mod guard;
mod installs;
mod handoff;
mod known;
pub(crate) mod ledger;
mod project_instructions;
pub(crate) mod project_summary;
pub(crate) mod project_io;
mod project_transaction;
#[cfg(test)]
mod project_io_tests;
pub mod host;
pub mod history;
mod limits;
mod login;
mod loading;
mod lifecycle;
mod lost;
mod usage;
mod voiced;
mod voiced_task;
mod voiced_asks;
mod listing;
mod name;
mod next;
mod notices;
mod outcome;
mod owed;
mod parents;
mod past;
mod pick;
mod profile;
mod projects;
mod interrupt;
mod published;
mod remote_keep;
mod promises;
mod queue;
mod quick;
mod quiet;
mod finished;
mod finished_tasks;
mod reclaim;
mod relocate;
mod renew;
mod release;
mod reply;
pub(crate) mod rounds;
mod repeat;
pub mod returned;
mod resume;
mod routines;
mod say;
mod shutdown;
mod phone;
mod phone_lists;
#[cfg(any(test, feature = "phone-owner"))]
pub(crate) mod phone_manage;
mod scope;
mod slot;
mod soul;
mod snooze;
mod subtask;
mod summary;
mod switch;
mod task_door;
#[cfg(test)]
mod third;
mod trigger;
mod transition;
mod user_desk;
mod turn;
mod turn_input;
mod update_facts;
pub(crate) mod updates;
#[cfg(test)]
pub mod world;
mod whom;
mod work;
mod worktree;

pub use agents::{Agent, Credit, Prepared, Ready, Starter};
pub use brought::Brought;
pub use archive::Reopening;
pub use close_check::Looked;
pub use close_done::Checking;
pub use compact::Back as Compacted;
pub use dispatch::Models;
#[cfg(test)]
pub use door::REFUSED;
pub use handoff::Built;
pub use limits::{ask_accounts, Login};
pub use name::Naming;
pub use quick::{CliVoices, QuickLog};
pub use profile::{serve_by_curl, Resolver};
pub use relocate::Relocated;
pub use worktree::{lease::Answer as LeaseAnswer, Isolated, Restore};
use loading::Wants;
use say::Said;
use slot::no_session;
#[cfg(test)]
use slot::REPLAY_CHUNK;

use crate::{
    actor::Msg,
    doors::Door,
    journal::{Journal, Store},
    server::Client,
};
use nova_agent::{
    wire::{Item, Message, Request, Role, SessionInfo, State, Summary},
    Endpoint,
};
use std::{
    collections::BTreeMap,
    sync::mpsc::Sender,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub struct Hub {
    dispatcher_settings: agents::SettingsStore,
    dispatcher_applied: std::collections::HashMap<u64, (u32, nova_agent::dispatcher_settings::Revision)>,
    store: Store,
    sessions: BTreeMap<u64, Slot>,
    phone_scopes: BTreeMap<u64, (u64, String, crate::phone::authority::Permit)>,
    /// Answers said aloud to tasks that have not gone on with them yet ([`voiced_asks`]).
    untaken: voiced_asks::Untaken,
    next_id: u64,
    start: Starter,
    /// What is done to an agent's config before it starts ([`Ready`]): nothing, until [`Hub::set_ready`].
    ready: Ready,
    /// Reads a session's LLM profile and key, off the actor ([`profile`]),
    /// and asks its server its window.
    resolver: Resolver,
    serve: profile::Serve,
    /// The actor's queue: agents' events and journals read back go there.
    inbox: Sender<Msg>,
    /// Clients watching the [`Summary`], and the summary they were told last.
    watchers: Vec<Client>,
    told: Summary,
    /// The sessions whose notices the watchers heard ([`notices`]).
    noticed: notices::Told,
    /// Windows following the session list ([`listing`]).
    listing: listing::Followers,
    /// The last journal load asked for ([`Slot::loading`]).
    loads: u64,
    /// Who names chats after their first message ([`name`]).
    naming: Naming,
    /// What says the talks' quick phrases ([`quick`]).
    quick_voices: std::sync::Arc<dyn quick::Voices>,
    /// The latest limits of each account ([`limits`]), and the account
    /// each CLI is signed in to now.
    limits: Vec<nova_agent::wire::AccountLimits>,
    accounts: std::collections::HashMap<limits::Login, String>,
    /// The CLIs are being asked who is signed in ([`limits::ask_accounts`]).
    asking_accounts: bool,
    /// Who asks them: [`limits::ask_accounts`], which runs every installed
    /// CLI; a test's hub asks nobody (`Hub::set_account_asker`).
    account_asker: limits::Asker,
    /// The limits being read from the providers, and who waits ([`usage`]).
    usage: usage::Refresh,
    /// The user's subscriptions of their own: which one a new session runs on ([`pick`]).
    logins: nova_agent::accounts::Accounts,
    /// The voice's and its tasks' models, read as each agent starts ([`dispatch`]).
    models: Models,
    /// Agents' commands out of their cage waiting for the user, by
    /// approval id ([`host`]).
    host: std::collections::HashMap<String, host::Waiting>,
    /// Dispatchers' asks to archive waiting for the user, by approval id
    /// ([`archive_ask`]).
    archive_asks: std::collections::HashMap<String, archive_ask::Waiting>,
    /// The ids of both kinds of cards, never an earlier run's ([`ask_ids`]).
    ask_ids: ask_ids::AskIds,
    /// Where the user's projects are kept ([`projects`]): memory until the
    /// daemon gives the file ([`Hub::set_projects`]).
    project_io: project_io::State,
    /// The projects' boards ([`board`]): memory until the daemon gives the folder ([`Hub::set_boards`]).
    boards: board::Boards,
    /// The projects as last loaded or saved: which project a session is of
    /// ([`scope`]) is asked on every list, and reads no disk.
    catalog: Vec<nova_agent::projects::Project>,
    /// Sessions whose worktree is being made, and who waits ([`worktree`]).
    preparing: std::collections::HashMap<u64, worktree::After>,
    /// Checkouts leased to the threads that destroy in them, and the
    /// reopened sessions waiting for one ([`worktree::lease`]).
    leases: worktree::Leases,
    /// Sessions being erased for good: none comes back meanwhile ([`erase`]).
    erasing: std::collections::HashSet<u64>,
    /// Closed sessions whose project's command on archive runs ([`worktree`]).
    settling: worktree::Settling,
    /// A sweep of «Освободить место» runs ([`reclaim`]).
    reclaiming: bool,
    /// The CLIs' own sessions and who follows them ([`history`]).
    history: history::Follow,
    /// «Охрана»: what it keeps of each session ([`guard`]).
    guard: guard::Guard,
    /// The dispatchers' observers ([`observe`]).
    observing: observe::Observing,
    /// Each project dispatcher's journal kept from the side ([`scribe`]).
    scribing: scribe::Scribing,
    /// Dispatchers told the person's words by their secretary, whose answer goes back to it ([`secretary`]). Not kept
    /// over a restart: the secretary then looks with `task_status` itself.
    relays: std::collections::BTreeSet<u64>,
    /// Reads a CLI's session back for one continued here ([`past`]).
    past_reader: past::Reader,
    /// How many tasks each profile's server takes, and the messages
    /// waiting for one ([`queue`]).
    slots: queue::Slots,
    held: queue::Queue,
    /// Who asked to make way for a restart ([`drain`]).
    drain: drain::Drain,
    /// The old routines, moved to repeating chats ([`routines`]).
    routines: routines::Routines,
    /// Repeating tasks and their runs ([`repeat`]).
    repeats: repeat::Repeats,
    /// Bug hunts' runs waiting for the known issues ([`known`]).
    known: known::Known,
    /// Where a project status's pull requests come from ([`work`]).
    pulls: work::Pulls,
    /// Where merged work is installed, for «Проверить и закрыть» ([`close_check`]).
    installs: std::sync::Arc<dyn close_check::install::Installs>,
    /// Where the repositories of tasks run by GitHub events come from ([`trigger`]).
    repos: std::sync::Arc<dyn nova_agent::trigger::repo::RepoSource>,
    /// Pull requests the merge train took off, told to who made them ([`returned`]).
    returned: returned::Returned,
    owners: std::sync::Arc<dyn returned::Owners>,
    /// The updates, rounds and waiting messages as last written down, kept
    /// over a restart ([`promises`]).
    promises: promises::Promises,
    /// Sessions going on after the limit, and when ([`resume`]).
    resumes: resume::Resumes,
    /// When the snoozed sessions come back ([`snooze`]).
    snoozes: snooze::Snoozes,
    /// The sessions the disk does not keep now ([`disk`]).
    unwritten: disk::Unwritten,
    remote: remote_keep::Remote, // «Задачи на других устройствах» ([`remote_keep`])
    /// The user's desktop lent to tasks ([`user_desk`]).
    user_desk: user_desk::Desk,
}

struct Slot {
    info: SessionInfo,
    journal: Journal,
    /// Last project view this session read and its most recent journalled outcome.
    project_reads: project_summary::Reads,
    evidence: project_summary::Observed,
    agent: Option<Box<dyn Agent>>,
    generation: u32,
    /// Approvals waiting for an answer, oldest first.
    pending: Vec<String>,
    /// Those of them that are an MCP server's own question, the person's
    /// alone to answer ([`voiced`]): known from the card itself as it comes,
    /// not looked up in a journal that may not hold it.
    persons: Vec<String>,
    subscribers: Vec<Client>,
    /// Attaches and briefs waiting for the journal to be read back.
    waiting: Vec<(Client, Wants, Sender<Message>)>,
    /// The load of the journal under way: its answer is taken only while
    /// the journal was not unloaded again meanwhile.
    loading: Option<u64>,
    limits: Option<(i64, String)>,
    /// Its CLI session's past being read into the journal ([`past`]).
    past: past::Past,
    /// When the agent last said something (or was told to work).
    quiet_since: Instant,
    /// The watchdog spoke up in this turn.
    warned: bool,
    /// When «Стоп» was asked of its working agent, until the turn ends or
    /// the agent goes: past [`agents::STOP_ACK`] the service stops the agent
    /// ([`interrupt`]).
    stop_asked: Option<Instant>,
    /// Its agent's turn runs: a question answered sends it back to work,
    /// else (one out of the cage after the turn) back to rest.
    turn: bool,
    /// Its turns so far: which one runs ([`Slot::this_turn`]).
    turns: u64,
    /// The active service turn and the journal position assigned to its original request.
    request_origin: Option<(u64, u64)>,
    /// The turn the person's own words reached its agent in ([`Slot::person_spoke`]).
    person_turn: Option<u64>,
    /// The settings changed while the agent worked (or ran commands): stop
    /// it when a turn ends with none running, else when it sleeps.
    reconfigure: bool,
    /// The login its running CLI was started on ([`login`]).
    on: login::On,
    /// The profile's server and key while its agent runs (read anew for
    /// every start, so an edited profile applies from the next one).
    endpoint: Option<Endpoint>,
    /// The generation whose profile is being read, since when, and the
    /// messages said meanwhile, for the agent it starts.
    resolving: Option<u32>,
    resolving_since: Instant,
    queued: Vec<Said>,
    /// Its messages wait for its profile's server ([`queue`]).
    held: bool,
    /// A dispatcher's tasks' news, or a task's subtasks', not told yet
    /// ([`dispatch`], [`parents`]).
    updates: updates::Updates,
    /// Whether its agent may start subtasks ([`subtask`]), as marked at its
    /// creation and the service's start; its key as a subtask; whether it
    /// was stopped ([`parents`]).
    delegates: bool,
    sub: subtask::Sub,
    heard: parents::Heard,
    /// A dispatcher's next round over its tasks ([`rounds`]).
    round: rounds::Round,
    /// Command lines out of the cage the user allowed for the session,
    /// until the agent stops ([`host`]).
    host_allowed: Vec<String>,
    /// Commands out of the cage the user allowed when the CLI asked ([`asked`]).
    asked: asked::Asked,
    /// Its project as last kept ([`SessionInfo::project`]), whose roles and
    /// instructions its agent starts with; `None`: none, or one forgotten.
    project: Option<nova_agent::projects::Project>,
    /// The files of the messages it queued ([`follow_up`]).
    later: follow_up::Later,
    /// A side question's answer the user brings back with their next
    /// message, and the reaction that message is ([`Hub::carry`]).
    carried: brought::Brought,
    /// Its soul as its voices have it now ([`soul`]).
    soul: soul::Voices,
    /// The generation whose handoff is being made ([`handoff`]).
    handing_wait: Option<u32>,
    /// Messages journaled once the handoff's mark is, which goes before them.
    after_mark: Option<Vec<Item>>,
    /// What the running agent was told and has not shown it heard ([`lost`]).
    unheard: lost::Unheard,
    /// What its CLI offers after `/`, as last journaled (a hash of it):
    /// each start of the CLI tells it again, and only a change is kept.
    commands: Option<u64>,
    /// A window talks with it by voice, and its quick voice ([`quick`]).
    talk: quick::Talk,
    /// Words its talk's microphone heard, waiting to be told whom they were said to ([`whom`]).
    whom: whom::Whom,
    /// Its conversation compacted ahead of the window's end ([`compact`]).
    compact: compact::Compact,
    keep: remote_keep::Keep, // its CLI kept running for Claude's apps ([`remote_keep`])
    /// A dispatcher's turn its provider cut was told back to it once ([`cut_short`]).
    told_cut: bool,
    /// A voice's talk, for the chat it is about ([`voice_feed`]).
    feed: voice_feed::Feed,
    /// A secretary's thoughts of the dispatcher's news and which the person heard ([`thoughts`]).
    thoughts: thoughts::Thoughts,
}

impl Hub {
    /// What is done to every agent's config before it starts, off the actor ([`Ready`]).
    pub fn set_ready(&mut self, ready: Ready) {
        self.ready = ready;
    }

    pub fn new(store: Store, start: Starter, resolver: Resolver, inbox: Sender<Msg>) -> Hub {
        let mut sessions = BTreeMap::new();
        let mut cuts = Vec::new();
        let mut interrupted_updates = Vec::new();
        for mut info in store.load() {
            // The service stopped (or fell) in the middle of its turn: the
            // CLI went with it, and the chat says so, or the user's last
            // message would stand there unanswered without a word why.
            let cut = matches!(info.state, State::Working | State::Waiting);
            // It fell under a card nobody answered (a stop keeps what the card asked, [`decisions`]).
            if info.state == State::Waiting && info.asks.is_none() && decisions::keeps_lost_card(&info) {
                info.asks = Some(crate::words::decisions::card_lost_unknown().into());
            }
            let resume_updates = info.role == Role::Dispatcher && info.autopilot && info.state != State::Waiting;
            info.state = State::Asleep;
            // A talk was the old service's: the window talks again with this one, if at all.
            info.talk = false;
            follow_up::held_when_back(&mut info);
            let journal = store.journal(info.id);
            let mut slot = Slot::new(info, journal);
            if resume_updates {
                interrupted_updates.push(slot.info.id);
            }
            slot.load_observations();
            if cut {
                tracing::info!(id = slot.info.id, "a turn was cut by the service's restart");
                slot.record(Item::Agent { event: nova_agent::Event::Error(crate::words::chat::cut_by_restart().into()) });
                // Asleep on disk too (said once, not at every start), once its parent was told ([`outcome`]).
                cuts.push(slot.info.id);
            }
            sessions.insert(slot.info.id, slot);
        }
        let next_id = store.last_id() + 1;
        let limits = store.load_limits();
        let mut hub = Hub {
            dispatcher_settings: agents::settings_store(std::sync::Arc::new(nova_agent::dispatcher_settings::store::FileStore::of_user())),
            dispatcher_applied: Default::default(),
            store,
            sessions,
            next_id,
            start,
            ready: std::sync::Arc::new(|_: &mut nova_agent::Config, _: Role| Ok(())),
            resolver,
            serve: std::sync::Arc::new(|_: &Endpoint| None),
            inbox,
            watchers: Vec::new(),
            told: Summary::default(),
            noticed: Default::default(),
            listing: Default::default(),
            loads: 0,
            naming: Naming::default(),
            quick_voices: std::sync::Arc::new(quick::Silent),
            limits,
            accounts: Default::default(),
            asking_accounts: false,
            account_asker: std::sync::Arc::new(limits::ask_accounts),
            usage: Default::default(),
            logins: nova_agent::accounts::Accounts::user(),
            host: Default::default(),
            archive_asks: Default::default(),
            ask_ids: ask_ids::AskIds::new(),
            models: dispatch::from_settings(),
            project_io: Default::default(),
            boards: Default::default(),
            catalog: Vec::new(),
            phone_scopes: Default::default(),
            untaken: Default::default(),
            preparing: Default::default(),
            leases: Default::default(),
            erasing: Default::default(),
            settling: Default::default(),
            reclaiming: false,
            history: Default::default(),
            guard: Default::default(),
            observing: Default::default(),
            scribing: Default::default(),
            relays: Default::default(),
            past_reader: past::of_user(),
            slots: queue::from_profiles(),
            held: Default::default(),
            drain: Default::default(),
            routines: Default::default(),
            repeats: Default::default(),
            known: Default::default(),
            pulls: Default::default(),
            installs: std::sync::Arc::new(close_check::install::NovaRelease::default()),
            repos: std::sync::Arc::new(nova_agent::trigger::repo::Git),
            returned: Default::default(),
            owners: std::sync::Arc::new(returned::Real),
            promises: Default::default(),
            resumes: Default::default(),
            snoozes: Default::default(),
            unwritten: Default::default(),
            remote: Default::default(),
            user_desk: Default::default(),
        };
        hub.mark_delegates();
        hub.free_dispatchers_once();
        hub.revive_promises(Instant::now());
        hub.recover_interrupted_updates(&interrupted_updates);
        hub.cut_endings(&cuts, Instant::now());
        hub.load_repeats(Instant::now());
        hub.load_resumes(Instant::now());
        hub.load_snoozes(Instant::now());
        // Told at the first tick: the projects (and so whose work is whose) are set by then.
        hub.promises.running = std::env::current_exe().ok().and_then(|exe| release::of_exe(&exe));
        hub.told = hub.summary();
        hub
    }

    /// A client's request. The reply goes to `reply`: at once, or once the
    /// journal of a session being attached is read back.
    pub fn handle(&mut self, client: &Client, req: Request, reply: Sender<Message>, now: Instant) {
        let refused = self.door_refusal(client, &req).or_else(|| self.persons_refusal(client, &req));
        if let Some(message) = refused.or_else(|| self.voiced_refusal(client, &req)).or_else(|| self.preparing_refusal(&req)) {
            let _ = reply.send(Message::Error { message });
            return;
        }
        // What a dispatcher on autopilot decides in the user's name is written down ([`autopilot`]).
        let decided = self.autopilot_deciding(client, &req);
        let result = match req {
            Request::List => Ok(Some(Message::Sessions { sessions: self.list_for(client), limits: self.account_limits() })),
            // Only a dispatcher's tasks are created with a parent: a chat's
            // subtasks come by `Subtask`, whose limits the hub keeps.
            Request::Create { parent: Some(p), .. } | Request::CreateOn(nova_agent::wire::ChatOn { parent: Some(p), .. })
                if !self.sessions.get(&p).is_some_and(|s| s.info.role == Role::Dispatcher) => {
                Err(format!("session {p} is no dispatcher: a task starts subtasks by `Subtask`"))
            }
            Request::Create { provider, cwd, model, autonomy, profile, role, parent } => {
                let profile = profile.filter(|p| !p.trim().is_empty());
                // A project's task runs the agent of the project's tasks role.
                let (provider, model, profile, project) = self.task_agent(parent, provider, model, profile);
                // Else the agent «Роли» chose for chats or for the voice's tasks.
                let of = Self::creation_role(project.as_ref(), parent, role);
                let (provider, profile) = self.as_the_voice_runs(parent, provider, profile, of);
                let place = self.place(of, provider, profile, model);
                let place = self.on_role_login(place, project.as_ref().and_then(|p| p.roles.tasks.as_ref()));
                self.create_at(place, &cwd, autonomy, role, parent).map(|id| {
                    self.join_project(id, project);
                    // A task in git works in a worktree of its own.
                    self.task_tree(id, parent, &reply)
                })
            }
            Request::CreateOn(chat) => self.create_on(chat, &reply),
            Request::CreateTask { parent, cwd, autonomy, agent } => self.create_task(parent, &cwd, autonomy, agent, &reply),
            // An older window's «Проверить и закрыть»: the service's own check first.
            Request::Subtask { parent, closes: true, .. } | Request::CloseCheck { id: parent } => self.close_check(parent, reply.clone()),
            Request::Subtask { parent, task, provider, profile, model, cwd, plan, key, closes } => {
                let asked = subtask::Asked { parent, task, provider, profile, model, cwd, plan, key, closes, account: None, effort: None };
                self.subtask(asked, &reply, now)
            }
            Request::Dispatcher { provider, model, autonomy, project } => self.dispatcher(provider, model, autonomy, project).map(|id| Some(Message::Created { id })),
            Request::Companion { of } => self.companion(of).map(|id| Some(Message::Created { id })),
            Request::DispatcherSettings { command } => self.dispatcher_settings_request(client, *command, reply.clone()).map(|()| None),
            Request::Projects => self.projects().map(|projects| Some(Message::Projects { projects })),
            Request::SaveProject { project } => self.save_project(*project, reply.clone()).map(|()| None),
            Request::DeleteProject { id } => self.delete_project(id, reply.clone()).map(|()| None),
            Request::JoinProject { id, project } => self.join(id, &project).map(|()| Some(Message::Ok)),
            Request::Brief { id } => self.brief(client, id, reply.clone()),
            Request::Attach { id, after } => self.attach(client, id, after, reply.clone()),
            Request::Detach { id } => {
                if let Some(slot) = self.sessions.get_mut(&id) {
                    slot.subscribers.retain(|c| c.id != client.id);
                    slot.waiting.retain(|(c, ..)| c.id != client.id);
                    slot.cool();
                }
                Ok(Some(Message::Ok))
            }
            Request::Say { id, text, attachments, follow, aside, reaction, heard } => match client.door {
                // Only the microphone's own words are judged: not typed text, files or a reaction (#1771).
                Door::Full if heard && attachments.is_empty() && aside.is_none() && reaction.is_none() => {
                    let person = self.agent_above(client).is_none();
                    self.say_heard(id, &text, follow, client.delivery.clone(), person, now)
                }
                Door::Full => {
                    let text = brought::words(text, reaction.as_ref());
                    let mut brought = brought::Brought::new(aside, reaction);
                    brought.delivery = client.delivery.clone();
                    brought.person = self.agent_above(client).is_none();
                    self.carry(id, brought);
                    self.say_following(id, &text, say::uncopied(attachments), follow, now)
                }
                Door::Dispatcher => self.say(id, &text, &say::uncopied(attachments), now),
                Door::Task => self.say_by_task(self.asking_task(client), id, &text, say::uncopied(attachments), now),
            }
            .map(|()| Some(Message::Ok)),
            Request::Queued { id, n, action } => self.queued(id, n, action, now).map(|()| Some(Message::Ok)),
            Request::ResumeQueue { id } => self.resume_queue(id, now).map(|()| Some(Message::Ok)),
            Request::Answer { id, approval, decision } => {
                // Its own ask to archive answered by the dispatcher (on autopilot) is not the person's word.
                let by_dispatcher = client.door == Door::Dispatcher && self.asks_archive(id, &approval);
                self.answer_by(id, &approval, decision, by_dispatcher, now).map(|()| Some(Message::Ok))
            }
            Request::AnswerSaid { id, approval, decision, heard } => self.answer_said(id, &approval, decision, &heard, now).map(|()| Some(Message::Ok)),
            Request::Asked { id } => self.asked_aloud(id).map(Some),
            Request::Reply { id, approval, answers } => self.reply(id, &approval, answers, now).map(|()| Some(Message::Ok)),
            Request::Interrupt { id } => self.stop_tree(id, now).map(|()| Some(Message::Ok)),
            Request::Talk { id, on, paused } => self.talk_judged(client, id, on, paused, now).map(|()| Some(Message::Ok)),
            Request::QuickSaid { id, turn, text } => self.quick_said(id, turn, &text).map(|()| Some(Message::Ok)),
            Request::Unheard { id, text, cut, rest } => self.unheard(id, &text, cut, rest).map(|()| Some(Message::Ok)),
            Request::TellUser { id, text, kind, .. } => self.tell_user(id, &text, kind).map(|text| Some(Message::Said { text })),
            Request::Close { id } => self.close_asked(id, archive::at_work::Asked::Close, &reply),
            Request::CloseTree { id, with_work } => self.close_asked(id, archive::at_work::Asked::Tree(with_work), &reply),
            Request::Configure { id, model, autonomy } => self.configure(id, model, autonomy).map(|()| Some(Message::Ok)),
            Request::Effort { id, effort } => self.set_effort(id, effort).map(|()| Some(Message::Ok)),
            Request::Isolate { id, base } => self.isolate(id, base, reply.clone()),
            Request::Relocate { id, cwd, remake } => self.relocate(id, cwd, remake, reply.clone()),
            Request::Resume { id, session, title, read_only } => self.resume(id, session, title, read_only).map(|()| Some(Message::Ok)),
            Request::History => self.follow_history(client, reply.clone()),
            Request::RemoveWorktree { path } => self.remove_worktree(&path, reply.clone()),
            Request::Finished { project } => self.finished(&project, reply.clone()),
            Request::Work { project } => self.work(client, project, reply.clone()),
            Request::FinishedTasks { id } => self.finished_tasks(id, reply.clone()),
            Request::CloseDone { id, check_only } => self.close_done(id, check_only, None, reply.clone()),
            Request::ArchiveFinished { project, id, subtasks } => {
                self.close_done(id, false, Some(close_done::Offer { project, subtasks }), reply.clone())
            }
            Request::AskArchive { id, tasks } => self.ask_archive(id, tasks).map(Some),
            Request::Reclaim { dry_run, ids } => self.reclaim(dry_run, ids, reply.clone()),
            Request::RefreshLimits { provider, account } => self.refresh_limits((provider, account), reply.clone()),
            // The user's door answers it on the client's thread (`server.rs`): here only another door asks.
            Request::PhoneAccess => Err("phone access is the user's own, from Настройки → Телефон".into()),
            Request::StopJob { id, job } => self.stop_job(id, &job).map(|()| Some(Message::Ok)),
            Request::Rewind { id, checkpoint, dry } => self.rewind(id, &checkpoint, dry).map(|()| Some(Message::Ok)),
            Request::Mcp { id, server, action } => self.mcp(id, &server, action).map(|()| Some(Message::Ok)),
            Request::SettleItem { id, item, later, why } => self.settle_item(id, item, later, why).map(|text| Some(Message::Said { text })),
            Request::CheckBack { id, minutes, reason } => self.check_back(id, minutes, reason, now).map(|()| Some(Message::Ok)),
            Request::Rest { id, rest } => self.rest(id, rest).map(|()| Some(Message::Ok)),
            Request::Autopilot { id, on } => self.set_autopilot(client, id, on).map(|()| Some(Message::Ok)),
            Request::UserDesk { act } => self.user_desk(client, act, now).map(Some),
            Request::Rename { id, title } => self.rename(id, &title).map(|()| Some(Message::Ok)),
            Request::Routines => {
                self.move_routines(now);
                Ok(Some(Message::Ok))
            }
            Request::Repeat { id, repeat } => self.set_repeat(id, repeat, now).map(|()| Some(Message::Ok)),
            Request::RunNow { id } => self.run_now(id, now).map(|()| Some(Message::Ok)),
            Request::Github { event } => {
                self.on_github(*event);
                Ok(Some(Message::Ok))
            }
            Request::CancelResume { id } => self.cancel_resume(id).map(|()| Some(Message::Ok)),
            Request::UseProfile { id, profile } => self.use_profile(id, profile).map(|()| Some(self.who_set(id, now))),
            Request::UseAccount { id, account } => self.use_account(id, account).map(|()| Some(self.who_set(id, now))),
            Request::UseAgent { id, provider, profile, model, login } => {
                self.use_agent(id, provider, profile, model, login).map(|()| Some(self.who_set(id, now)))
            }
            Request::FollowSessions => self.follow_sessions(client),
            Request::Archive => self.archive(client, reply.clone()),
            Request::Reopen { id, report } => self.reopen(client, id, report, reply.clone()),
            Request::Delete { id } => self.delete(id, reply.clone()),
            Request::Find { text } => self.find(text, reply.clone()),
            Request::Aside { id, text } => self.aside(id, &text, reply.clone()),
            Request::Next { id } => self.guess_next(id, reply.clone()),
            Request::Summary { id } => self.summarize(id, reply.clone()),
            // A dispatcher puts off only what waits for the user, at their word ([`decisions`]).
            Request::Snooze { id, .. } if client.door == Door::Dispatcher && !self.sessions.get(&id).is_some_and(|s| s.info.waits_for_user()) => {
                Err(crate::words::decisions::nothing_to_defer(id))
            }
            Request::Snooze { id, until } => self.snooze(id, until, now).map(|()| Some(Message::Ok)),
            Request::Decisions => Ok(Some(Message::Decisions { decisions: self.decisions(client) })),
            Request::NotAQuestion { id } => self.not_a_question(id).map(|()| Some(Message::Ok)),
            Request::Ledger => Ok(Some(Message::Ledger { entries: self.ledger(client) })),
            Request::ProjectSummary { dispatcher, since } => self.project_summary(client, dispatcher, since.as_deref()).map(Some),
            Request::ProjectEvidence { dispatcher, id, seq } => self.project_evidence(client, dispatcher, id, seq, reply.clone()),
            Request::TurnInput { turn } => self.turn_input(client, turn).map(|text| Some(Message::Said { text })),
            Request::Goal { id, change } => self.write_goal(client, id, change).map(|()| {
                // A goal reached may free the work planned after it ([`board`]).
                self.board_goal_moved(id);
                Some(Message::Ok)
            }),
            Request::Board { project, ask } => self.board_asked(client, project, ask).map(Some),
            Request::ProjectInstructions { text, why } => self.set_project_instructions(client, text, why, reply.clone()).map(|()| None),
            Request::Drain { now } => self.ask_drain(client, now).map(Some),
            Request::Holding => Ok(Some(Message::Holding { holding: self.holding() })),
            Request::Watch => {
                if !self.watchers.iter().any(|c| c.id == client.id) {
                    self.watchers.push(client.clone());
                }
                Ok(Some(Message::Summary { summary: self.summary() }))
            }
        };
        if let (Ok(_), Some(did)) = (&result, decided) {
            self.autopilot_decided(did);
        }
        match result {
            Ok(Some(message)) => drop(reply.send(message)),
            Ok(None) => {}
            Err(message) => drop(reply.send(Message::Error { message })),
        }
        self.tell_watchers();
    }

    /// How many sessions there are, and at work or waiting.
    pub fn summary(&self) -> Summary {
        let count = |state| self.sessions.values().filter(|s| s.info.state == state).count();
        Summary { sessions: self.sessions.len(), working: count(State::Working), waiting: count(State::Waiting), user_desk: self.leases_alive() }
    }

    /// The voice's and its tasks' models are read with `models` from now on
    /// (tests; the daemon reads Settings).
    #[cfg(test)]
    pub fn set_models(&mut self, models: Models) {
        self.models = models;
    }

    /// How many tasks each profile's server takes (tests give a stand-in).
    #[cfg(test)]
    pub fn set_slots(&mut self, slots: queue::Slots) {
        self.slots = slots;
    }

    /// New session `id` runs on subscription `account` of its CLI (`None`:
    /// the user's own login).
    fn use_login(&mut self, id: u64, account: Option<u32>) {
        if let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.info.account != account) {
            slot.info.account = account;
            self.store.save(&slot.info, false);
        }
    }

    /// Tell the watchers a summary that changed.
    fn tell_watchers(&mut self) {
        self.tell_over();
        self.tell_listing();
        let now = self.summary();
        if now == self.told {
            return;
        }
        self.told = now;
        let line = serde_json::to_string(&Message::Summary { summary: now }).unwrap_or_default();
        self.watchers.retain(|c| c.send(line.clone()));
    }

    /// Close session `id`: returned, its agent gone, its journal written;
    /// `with`: it goes to the archive with that session ([`archive`]).
    fn close(&mut self, id: u64, with: Option<u64>) -> Result<Slot, String> {
        self.phone_scope_changing(id);
        self.unresume(id);
        self.unsnooze(id);
        self.user_desk_closing(id, Instant::now());
        let mut slot = self.sessions.remove(&id).ok_or_else(|| no_session(id))?;
        slot.agent = None;
        slot.journal.flush();
        for (_, _, reply) in slot.waiting.drain(..) {
            let _ = reply.send(Message::Error { message: no_session(id) });
        }
        // Archived as it is: a run cut here is over on the disk too.
        self.repeat_leaves(&mut slot.info, Instant::now());
        self.store.save_closed(&slot.info, with);
        self.closed_ending(&slot);
        self.drop_host(id);
        self.drop_archive_asks(id);
        self.guard.forget(id);
        // Its server may have room for a task that waits now.
        self.drop_held(id);
        self.release_held(Instant::now());
        self.board_session_closed(&slot.info);
        Ok(slot)
    }

    /// Close session `id`; its worktree, if it ran in one, is tidied as its
    /// project says, and the reply waits for the look ([`worktree`]).
    fn close_tidy(&mut self, id: u64, with: Option<u64>, reply: &Sender<Message>) -> Result<Option<Message>, String> {
        let slot = self.close(id, with)?;
        // Its CLI session is the history's again.
        self.tell_history();
        Ok((!self.tidy_closed(slot, reply)).then_some(Message::Ok))
    }



}


pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::agents::IDLE_SLEEP;
    use super::world::{approval, World};
    use super::*;
    use nova_agent::{Autonomy, Provider};
    use crate::journal::tests::scratch;
    use nova_agent::{Config, Decision, Event, Limits};
    use std::sync::mpsc;

    #[test]
    fn a_session_runs_streams_and_asks() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert!(matches!(w.ask(Request::Attach { id, after: 0 }), Message::Attached { last_seq: 0, .. }));
        assert_eq!(w.ask(Request::say(id, "Install Docker\nplease")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said, ["Install Docker\nplease"]);
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "t".into(), delta: "On ".into() });
        w.agent(Event::Text { id: "t".into(), delta: "it".into() });
        w.agent(approval("a1"));
        let info = &w.hub.list()[0];
        assert_eq!((info.title.as_str(), info.state, info.agent_session.as_deref()), ("Install Docker", State::Waiting, Some("s1")));
        let seen = w.seen();
        let seqs: Vec<u64> = seen.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4, 4, 5], "both pieces of the text share one entry");

        assert_eq!(w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Allow }), Message::Ok);
        assert!(matches!(w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Deny }), Message::Error { .. }));
        assert_eq!(w.fakes.lock().unwrap().answers, [("a1".to_string(), Decision::Allow)]);
        assert_eq!(w.hub.list()[0].state, State::Working);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.list()[0].state, State::Idle);
    }

    #[test]
    fn watchers_hear_of_every_change_of_the_sessions_and_nothing_else() {
        let mut w = World::new(scratch());
        let (tx, rx) = mpsc::sync_channel(64);
        let watcher = Client::new(2, tx, None);
        assert_eq!(w.ask_as(&watcher, Request::Watch), Message::Summary { summary: Summary::default() });
        let told = || -> Vec<Summary> {
            rx.try_iter().filter_map(|l| match serde_json::from_str(&l).unwrap() {
                Message::Summary { summary } => Some(summary),
                Message::Notice { .. } => None,
                other => panic!("a watcher gets summaries and notices only: {other:?}"),
            }).collect()
        };
        let at = |sessions, working, waiting| Summary { sessions, working, waiting, user_desk: 0 };
        let id = w.create();
        w.create();
        assert_eq!(told(), [at(1, 0, 0), at(2, 0, 0)]);
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Text { id: "t".into(), delta: "a".into() });
        w.agent(approval("a1"));
        assert_eq!(told(), [at(2, 1, 0), at(2, 0, 1)], "streamed text changes no count");
        assert!(at(2, 0, 1).busy() && !at(2, 0, 0).busy());
        w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Allow });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::Close { id });
        assert_eq!(told(), [at(2, 1, 0), at(2, 0, 0), at(1, 0, 0)]);
        w.hub.drop_client(watcher.id);
        w.create();
        assert_eq!(told(), [], "a client that left is told nothing");
    }

    #[test]
    fn a_late_client_gets_the_joined_journal_and_pending_approvals() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Text { id: "t".into(), delta: "a".into() });
        w.agent(Event::Text { id: "t".into(), delta: "b".into() });
        w.agent(approval("a1"));
        let (tx, rx) = mpsc::sync_channel(64);
        let late = Client::new(2, tx, None);
        let reply = w.ask_as(&late, Request::Attach { id, after: 0 });
        let Message::Attached { last_seq, pending, .. } = reply else { panic!("{reply:?}") };
        assert_eq!((last_seq, pending), (3, vec!["a1".to_string()]));
        let replay: Vec<Item> = rx.try_iter().flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>()).map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Entry { entry, .. } => entry.item,
            other => panic!("{other:?}"),
        }).collect();
        assert_eq!(replay.len(), 3, "the replay is one line of the queue");
        assert_eq!(replay[1], Item::Agent { event: Event::Text { id: "t".into(), delta: "ab".into() } });
    }

    #[test]
    fn an_agent_that_reads_nothing_is_told_of_and_stopped_by_stop() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::TurnStarted);
        w.fakes.lock().unwrap().stuck = true;
        let configs = w.fakes.lock().unwrap().configs.len();
        let reply = w.ask(Request::say(id, "ещё"));
        assert!(matches!(&reply, Message::Error { message } if message.contains("не читает")), "{reply:?}");
        assert_eq!(w.fakes.lock().unwrap().configs.len(), configs, "a stuck CLI is not taken for a dead one and started again");
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "«Стоп» stopped it");
        w.fakes.lock().unwrap().stuck = false;
        assert_eq!(w.ask(Request::say(id, "снова")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().configs.len(), configs + 1, "the next message starts it again");
    }

    #[test]
    fn a_long_journal_is_replayed_in_pieces_and_whole() {
        let mut w = World::new(scratch());
        let id = w.create();
        let text = "ж".repeat(10 * 1024);
        let slot = w.hub.sessions.get_mut(&id).unwrap();
        for _ in 0..100 {
            slot.record(Item::user(text.clone()));
        }
        let (tx, rx) = mpsc::sync_channel(64);
        let late = Client::new(2, tx, None);
        assert!(matches!(w.ask_as(&late, Request::Attach { id, after: 0 }), Message::Attached { last_seq: 100, .. }));
        let pieces: Vec<String> = rx.try_iter().collect();
        assert!(pieces.len() > 3 && pieces.iter().all(|p| p.len() < REPLAY_CHUNK + 32 * 1024), "{} pieces", pieces.len());
        let seqs: Vec<u64> = pieces.iter().flat_map(|p| p.lines().map(|l| match serde_json::from_str(l).unwrap() {
            Message::Entry { entry, .. } => entry.seq,
            other => panic!("{other:?}"),
        }).collect::<Vec<_>>()).collect();
        assert_eq!(seqs, (1..=100).collect::<Vec<_>>(), "every entry once, in order");
    }

    #[test]
    fn sessions_survive_a_restart_of_the_service() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let id = w.create();
        w.ask(Request::say(id, "remember me"));
        w.agent(Event::Started { session: "s9".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::Text { id: "t".into(), delta: "ok".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let closed = w.create();
        w.ask(Request::Close { id: closed });
        w.hub.shutdown();
        drop(w);

        let mut w = World::new(dir);
        let list = w.hub.list();
        assert_eq!(list.len(), 1, "closed sessions stay closed");
        assert_eq!((list[0].title.as_str(), list[0].state, list[0].agent_session.as_deref()), ("remember me", State::Asleep, Some("s9")));
        let Message::Attached { last_seq, .. } = w.ask(Request::Attach { id, after: 0 }) else { panic!() };
        assert_eq!(last_seq, 4);
        assert_eq!(w.seen().len(), 4, "the journal is read back on attach");
        assert_eq!(w.create(), closed + 1, "ids are not reused");
        w.ask(Request::say(id, "and now?"));
        assert_eq!(w.fakes.lock().unwrap().configs[0].resume.as_deref(), Some("s9"));
        assert_eq!(w.seen()[0].seq, 5);
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    #[test]
    fn a_sleeping_journal_nobody_watches_is_unloaded_and_read_back_on_attach() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Text { id: "t".into(), delta: "hello".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::Detach { id });
        assert!(w.hub.sessions[&id].journal.is_loaded(), "an idle agent's journal stays");
        w.later(IDLE_SLEEP);
        assert!(!w.hub.sessions[&id].journal.is_loaded() && w.hub.sessions[&id].journal.entries().is_empty(), "asleep, nobody watching: unloaded");
        w.seen();
        let Message::Attached { last_seq, .. } = w.ask(Request::Attach { id, after: 1 }) else { panic!() };
        assert_eq!(last_seq, 3);
        assert_eq!(w.seen().iter().map(|e| e.seq).collect::<Vec<_>>(), [2, 3]);
        assert!(w.hub.sessions[&id].journal.is_loaded());
        assert_eq!(w.hub.drop_cold(), 0, "a watched journal stays under memory pressure");
        w.hub.drop_client(w.client.id);
        assert!(!w.hub.sessions[&id].journal.is_loaded(), "the last client left");
    }

    #[test]
    fn a_journal_load_from_before_another_unload_is_dropped() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(IDLE_SLEEP);
        assert!(!w.hub.sessions[&id].journal.is_loaded());
        // A client asks for the journal and leaves before it is read; an
        // entry written meanwhile is not in that read.
        let (tx, _rx) = mpsc::sync_channel(64);
        let gone = Client::new(2, tx, None);
        let (reply, _answer) = mpsc::channel();
        w.hub.handle(&gone, Request::Attach { id, after: 0 }, reply, w.now);
        w.hub.sessions.get_mut(&id).unwrap().record(Item::user("written after the read"));
        w.hub.drop_client(gone.id);
        w.resolved();
        assert!(!w.hub.sessions[&id].journal.is_loaded(), "the late read is not taken for the whole journal");
        w.seen();
        let Message::Attached { last_seq, .. } = w.ask(Request::Attach { id, after: 0 }) else { panic!() };
        let seen = w.seen();
        assert_eq!((last_seq, seen.len()), (3, 3));
        assert_eq!(seen[2].item, Item::user("written after the read"));
    }

    #[test]
    fn a_long_journal_is_replayed_in_pieces_from_memory_or_from_the_disk() {
        use crate::journal::WINDOW_BYTES;
        let mut w = World::new(scratch());
        let id = w.create();
        let total = (WINDOW_BYTES / 1000) as u64 + 600;
        let slot = w.hub.sessions.get_mut(&id).unwrap();
        for n in 0..total {
            slot.record(Item::user(format!("{n} {}", "ж".repeat(500))));
        }
        let kept = slot.journal.entries().len();
        assert!(kept < total as usize, "{kept} of {total} entries in memory");
        let client = |n| {
            let (tx, rx) = mpsc::sync_channel(64);
            (Client::new(n, tx, None), rx)
        };
        let replayed = |rx: &mpsc::Receiver<String>| -> (usize, Vec<u64>) {
            let lines: Vec<String> = rx.try_iter().collect();
            let seqs = lines.iter().flat_map(|l| l.lines()).map(|l| match serde_json::from_str(l).unwrap() {
                Message::Entry { entry, .. } => entry.seq,
                other => panic!("{other:?}"),
            });
            (lines.len(), seqs.collect())
        };

        // A window reconnecting: what it missed is in memory.
        let (near, near_rx) = client(2);
        assert!(matches!(w.ask_as(&near, Request::Attach { id, after: total - 10 }), Message::Attached { last_seq, .. } if last_seq == total));
        assert_eq!(replayed(&near_rx).1, ((total - 9)..=total).collect::<Vec<_>>());

        // A chat opened anew: read back from the disk, all of it, in pieces.
        let (far, far_rx) = client(3);
        let (reply, answer) = mpsc::channel();
        w.hub.handle(&far, Request::Attach { id, after: 0 }, reply, w.now);
        assert!(answer.try_recv().is_err(), "it waits for the disk");
        w.resolved();
        assert!(matches!(answer.try_recv(), Ok(Message::Attached { .. })));
        let (pieces, seqs) = replayed(&far_rx);
        assert_eq!(seqs, (1..=total).collect::<Vec<_>>());
        assert!(pieces > 5, "{pieces} pieces: no one giant line");
        assert!(w.hub.sessions[&id].journal.entries().len() <= kept, "and memory keeps the window again");
    }

    #[test]
    fn a_brief_sees_a_plan_older_than_the_window() {
        use crate::journal::WINDOW_BYTES;
        use nova_agent::{PlanItem, PlanStatus};
        let mut w = World::new(scratch());
        let id = w.create();
        let plan = vec![PlanItem { text: "тесты".into(), status: PlanStatus::InProgress }];
        let slot = w.hub.sessions.get_mut(&id).unwrap();
        slot.record(Item::Agent { event: Event::Plan { items: plan.clone() } });
        for n in 0..WINDOW_BYTES / 512 {
            slot.record(Item::user(format!("m{n}")));
        }
        assert!(!slot.journal.entries().iter().any(|e| matches!(e.item, Item::Agent { event: Event::Plan { .. } })));
        assert_eq!(slot.brief().plan, plan);
    }

    #[test]
    fn a_message_to_a_dead_cli_starts_it_again_and_is_sent_once() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.fakes.lock().unwrap().fail = 1;
        assert_eq!(w.ask(Request::say(id, "again")), Message::Ok);
        let fakes = w.fakes.lock().unwrap();
        assert_eq!((fakes.configs.len(), fakes.configs[1].resume.as_deref()), (2, Some("s1")));
        assert_eq!(fakes.said, ["hi", "again"]);
        drop(fakes);
        w.fakes.lock().unwrap().fail = 2;
        assert_eq!(w.ask(Request::say(id, "x")), Message::Ok, "accepted while the replacement prepares");
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 3, "only one replacement attempt");
        assert_eq!(w.hub.sessions[&id].info.state, State::Asleep, "the deferred send failure ends the turn");
    }

    #[test]
    fn configure_applies_from_the_next_start() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::TurnStarted);
        let configure = Request::Configure { id, model: Some("opus".into()), autonomy: Some(Autonomy::Auto) };
        assert_eq!(w.ask(configure), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Working, "a working agent goes on");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.list()[0].state, State::Asleep, "and stops when its turn ends");
        w.ask(Request::say(id, "next"));
        let last = |w: &World| -> Config { w.fakes.lock().unwrap().configs.last().unwrap().clone() };
        let c = last(&w);
        assert_eq!((c.model.as_deref(), c.autonomy, c.resume.as_deref()), (Some("opus"), Autonomy::Auto, Some("s1")));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Configure { id, model: Some(String::new()), autonomy: None }), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "an idle agent stops at once");
        w.ask(Request::say(id, "again"));
        assert_eq!((last(&w).model, w.fakes.lock().unwrap().configs.len()), (None, 3));
        assert!(matches!(w.ask(Request::Configure { id: 99, model: None, autonomy: None }), Message::Error { .. }));
    }

    #[test]
    fn repeated_limits_are_journaled_once() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        let limits = |p: f32| Event::Limits(Limits { used_percent: p, resets_at: None, window: "10080m".into() });
        w.agent(limits(3.0));
        w.agent(limits(3.2));
        w.agent(limits(4.0));
        assert_eq!(w.seen().len(), 3, "the message and two different limits");
    }

    #[test]
    fn errors_name_the_problem() {
        let mut w = World::new(scratch());
        assert_eq!(w.ask(Request::say(42, "x")), Message::Error { message: "no session 42".into() });
        let reply = w.ask(Request::Create { provider: Provider::CODEX, cwd: "/no/such/dir".into(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: None });
        assert_eq!(reply, Message::Error { message: "/no/such/dir is not a folder".into() });
    }
}
