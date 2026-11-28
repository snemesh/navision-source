// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The protocol of the `nova-agentd` service: JSON lines over a Unix socket
//! (`$XDG_RUNTIME_DIR/nova/agent.sock`).
//!
//! A client sends [`Request`]s; each gets exactly one reply, in order: a
//! [`Message`] other than [`Message::Entry`]. Entries of the sessions the
//! client is attached to arrive in between, whenever they happen. A client
//! that sends [`Request::Watch`] gets a [`Message::Summary`] on every change
//! of the sessions and a [`Message::Notice`] when one finishes, fails or
//! asks: such a connection is for watching only ([`crate::watch`]). One
//! that sends [`Request::FollowSessions`] gets the whole list, then a
//! [`Message::Listed`] whenever a session appears, goes or changes
//! ([`crate::listed`]).
//!
//! Every session keeps a journal of [`Entry`]s: what the user said, what
//! the agent did, how approvals were answered. Streamed pieces (text,
//! thoughts, tool output) extend the entry they belong to: an entry with the
//! same `seq` as the previous one carries a piece to append. On attach the
//! client first gets the journal with those pieces already joined.
//!
//! The service and its windows may come from different builds: new fields
//! have defaults, a reply of an unknown kind reads as [`Message::Unknown`]
//! and still answers its request, and an entry that cannot be read is
//! skipped, never taken for a reply ([`crate::client`]).

pub use crate::notice::{Notice, NoticeKind};
pub use task::{ChatOn, TaskAgent, TaskLogin};
mod task;
use crate::{
    follow::{Follow, QueueAction, Queued},
    projects::Project,
    Autonomy, Brief, Decision, Event, Progress, Provider,
};
use serde::{Deserialize, Serialize};

// serde: closed — the service reads it: one it does not know is answered with an error the window shows
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Open sessions → [`Message::Sessions`].
    List,
    /// A new session; the agent starts with the first message → [`Message::Created`].
    /// `profile`: the name of the user's own model server ([`crate::profiles`])
    /// instead of the subscription; `provider` must be its API's CLI. The
    /// service reads the profile and its key when it starts the CLI.
    Create {
        provider: Provider,
        cwd: String,
        model: Option<String>,
        autonomy: Autonomy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// What the session is for; an older client makes chats.
        #[serde(default, skip_serializing_if = "Role::is_chat")]
        role: Role,
        /// The dispatcher that started this session as its task: the
        /// service tells it how the task goes ([`SessionInfo::parent`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<u64>,
    },
    /// A chat whose executor was explicitly picked in the window. Resolve all parts before creating it.
    CreateOn(ChatOn),
    /// A dispatcher's new task → [`Message::Created`]. The service resolves
    /// omitted choices and checks the effective login before making the task.
    CreateTask {
        parent: u64,
        cwd: String,
        autonomy: Autonomy,
        #[serde(flatten)]
        agent: TaskAgent,
    },
    /// The user's dispatcher, the voice of NovaOS ([`Role::Dispatcher`]),
    /// made on first use and kept like any session → [`Message::Created`]
    /// with its id. `provider` is its CLI when it is made (Claude if
    /// `None`; to change it, close the dispatcher and ask again); `model`
    /// and `autonomy` (that of the tasks it starts) apply like
    /// [`Request::Configure`] to one already there. `project`: the
    /// dispatcher of that project instead ([`Request::Projects`]), one per
    /// project, made in its main folder with the agent of its dispatcher
    /// role; `None`: the system's, for everything outside projects.
    Dispatcher {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<Provider>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        autonomy: Option<Autonomy>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// The voice companion of chat `of` ([`Role::Companion`]), made on
    /// first use and kept → [`Message::Created`] with its id. It talks with
    /// the user by voice about that chat alone: looks at it and passes on
    /// what the user wants. An older service answers with an error.
    Companion { of: u64 },
    /// Session `parent` starts a subtask and tells it `task` at once →
    /// [`Message::Created`] (`docs/system-brain/subtasks.md`). It runs on
    /// `provider` (else the parent's) and `profile` (else the parent's;
    /// a parent on a profile keeps its subtasks there), with the parent's
    /// autonomy, or «План» with `plan`; in `cwd`, else the parent's
    /// folder. A `key` the parent used before for an open subtask gives
    /// that one again, telling it nothing. With `closes` it is an older
    /// window's «Проверить и закрыть», taken as [`Request::CloseCheck`] of
    /// `parent`. Only the user's windows may ask it.
    Subtask {
        parent: u64,
        task: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<Provider>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        plan: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closes: bool,
    },
    /// The user's projects with the agents of their roles
    /// ([`crate::projects`]) → [`Message::Projects`]. An older service
    /// answers with an error.
    Projects,
    /// Dispatcher-only configuration; role choices are unchanged.
    DispatcherSettings { command: Box<crate::dispatcher_settings::Command> },
    /// Keep `project`: a new one when its id is empty (the service gives
    /// it one), else in place of the one of that id, whole (send back what
    /// [`Message::Projects`] gave, changed) → [`Message::Project`] as kept.
    SaveProject { project: Box<Project> },
    /// Forget project `id` → [`Message::Ok`]. Its sessions stay; they run
    /// with the system's roles from their next start.
    DeleteProject { id: String },
    /// Session `id` belongs to project `project` from now on: its agents
    /// get the project's instructions from their next start (a chat the
    /// user starts inside a project's group, before its first message) →
    /// [`Message::Ok`]. An older service answers with an error; the chat
    /// then runs outside the project, grouped with it by its folder.
    JoinProject { id: u64, project: String },
    /// Session `id` at a glance: its plan, latest answer, the approvals
    /// that wait → [`Message::Brief`].
    Brief { id: u64 },
    /// The calling dispatcher's or secretary's single, current user message, matched by its journal reference.
    /// Its own agent door supplies the identity. Returns the original text in [`Message::Said`].
    TurnInput { turn: u64 },
    /// Journal entries after `after` (0: all), then every new one → [`Message::Attached`].
    Attach { id: u64, after: u64 },
    Detach { id: u64 },
    /// A user message; wakes the agent up if it is asleep. `attachments`:
    /// absolute paths of files given with it; the service copies them into
    /// the session's own folder before the agent sees them (pictures inside
    /// the message, other files listed by path).
    /// `follow`: what becomes of it while the agent works ([`Follow`]);
    /// an older service takes every message as [`Follow::Direct`].
    Say {
        id: u64,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<String>,
        #[serde(default, skip_serializing_if = "Follow::is_direct")]
        follow: Follow,
        /// A side question's answer the user brings back to the chat with
        /// this message («Вернуть в чат», [`crate::aside`]): the agent hears
        /// it ahead of the message, the journal keeps it beside it. An
        /// older service ignores it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aside: Option<crate::aside::Carried>,
        /// An emoji on a fragment of the chat ([`crate::reaction`]): the
        /// agent hears it as a turn of the user's, the journal keeps it on
        /// [`Item::User`]. An older service ignores it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reaction: Option<crate::reaction::Reaction>,
        /// Words the voice talk's microphone heard, not typed: the person may
        /// have said them to someone else, and the service asks whom first
        /// ([`crate::whom`]). An older service takes them as typed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        heard: bool,
    },
    /// Do `action` to session `id`'s queued message `n`
    /// ([`SessionInfo::queued`]) → [`Message::Ok`]. An older service
    /// answers with an error.
    Queued { id: u64, n: u64, action: QueueAction },
    /// Session `id`'s held queue goes on ([`SessionInfo::queue_held`]):
    /// its first message now if the agent rests → [`Message::Ok`].
    ResumeQueue { id: u64 },
    Answer { id: u64, approval: String, decision: Decision },
    /// The user answered approval `approval` aloud, in a voice talk, with
    /// the words `heard` — after the window read them the whole question
    /// ([`crate::consent`]). Only an MCP server's own yes-or-no question
    /// ([`crate::elicit`]) is answered so, and only by the user's door:
    /// no agent's. The journal keeps the words ([`Item::Voiced`]) →
    /// [`Message::Ok`]. An older service answers with an error, and the
    /// card waits for a click.
    AnswerSaid { id: u64, approval: String, decision: Decision, heard: String },
    /// What session `id` asks the user in words ([`SessionInfo::asks`]),
    /// for the voice to read it whole (#605): [`Message::Asked`], only to
    /// the user's door. An answer said aloud names it by its `token`.
    Asked { id: u64 },
    /// Answer a question with options the agent asked as its approval
    /// `approval` ([`crate::question`]): one answer per question, in order,
    /// an option's label or the user's own words. An older service does not
    /// know it and answers with an error.
    Reply { id: u64, approval: String, answers: Vec<String> },
    /// Stop the running turn.
    Interrupt { id: u64 },
    /// This client talks with session `id` (a dispatcher or a chat's voice)
    /// by voice: `on`, the service gives it quick phrases while its agent
    /// thinks ([`Message::Quick`], `crate::quick`), unless `paused` (the
    /// microphone is) or «Быстрый голос» is off; not `on`, or the client
    /// gone: none → [`Message::Ok`]. An older service answers with an error.
    Talk {
        id: u64,
        on: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        paused: bool,
    },
    /// The quick phrase of `turn` ([`Message::Quick`]) was spoken: its agent
    /// is told it in the running turn, and the journal keeps it
    /// ([`Item::Quick`]) → [`Message::Ok`].
    QuickSaid { id: u64, turn: u64, text: String },
    /// In a voice talk the person did not hear `text` of the agent's last
    /// answer: it came while they talked, or they cut it off (`cut`: some of
    /// it was heard), or said «стоп» over it. The agent is told it ahead of
    /// its next message, so what it believes it said is what was heard
    /// ([`crate::quick::unheard`]) → [`Message::Ok`]. An older service
    /// answers with an error, and the agent goes on as before.
    Unheard {
        id: u64,
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
        /// The person said new words over the answer: whatever the running
        /// turn still writes will not be said aloud either (`text` may be
        /// empty). The service takes that rest as unheard itself when the
        /// turn ends, before the words that waited for it go (#1402). An
        /// older service ignores it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rest: bool,
    },
    /// Dispatcher `id` tells the person `text` from its own work (`dispatch · tell_user`, [`crate::tell`]): its
    /// secretary, the voice the person talks with, hears it and says it when it fits the talk; with no secretary
    /// listening the chat keeps it (the tool's call) → [`Message::Said`]: which of the two, so that what the dispatcher
    /// believes the person heard is what they heard. An older service answers with an error.
    TellUser {
        id: u64,
        text: String,
        #[serde(default)]
        kind: crate::tell::Kind,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        about: Vec<u64>,
    },
    /// End the session: the agent stops and the session leaves the list,
    /// with everything under it. A tree where something works
    /// ([`crate::at_work`]) is not closed: the answer is an error saying
    /// who works; [`Request::CloseTree`] with `with_work` closes it.
    Close { id: u64 },
    /// Archive session `id` with everything under it, as [`Request::Close`];
    /// a tree where something works ([`crate::at_work`]) only `with_work`
    /// (the user said so), else → [`Message::AtWork`] and nothing is
    /// closed. An older service answers with an error.
    CloseTree {
        id: u64,
        #[serde(default)]
        with_work: bool,
    },
    /// New settings for the session (`None`: unchanged; an empty model is
    /// the CLI's default), used from the agent's next start; an idle agent
    /// is stopped at once so the next message starts it with them →
    /// [`Message::Ok`].
    Configure {
        id: u64,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        autonomy: Option<Autonomy>,
    },
    /// The session's own effort (`None` or empty: its role's in Settings,
    /// [`crate::roles`]), used from the agent's next start like
    /// [`Request::Configure`] → [`Message::Ok`]. An older service answers
    /// with an error.
    Effort {
        id: u64,
        #[serde(default)]
        effort: Option<String>,
    },
    /// How many sessions there are and how many are busy →
    /// [`Message::Summary`], and a new one whenever that changes; a
    /// [`Message::Notice`] whenever a session finishes, fails or asks for
    /// an approval, and when that is over (an older service: none).
    Watch,
    /// Make way for the service's restart ([`crate::drain`]) → [`Message::Ok`]
    /// at once, then [`Message::Drained`] once nothing holds it: from that
    /// moment until this connection ends no new turn starts, and messages
    /// to the agents wait, kept over the restart. `now`: only if nothing
    /// holds it now, else refused at once ([`crate::drain::BUSY`]). An older
    /// service refuses it.
    Drain {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
    },
    /// How many hold the service from a restart now, counted as
    /// [`Request::Drain`] counts them → [`Message::Holding`]: one look,
    /// nothing gated, nobody added to the drain's waiters
    /// (`nova-ctl agent busy`). An older service refuses it.
    Holding,
    /// The open sessions and the accounts' limits as a
    /// [`Message::Sessions`] written ahead of the reply ([`Message::Ok`]),
    /// then a [`Message::Listed`] whenever a session is opened or closed
    /// anywhere, or something the list shows of it changes (not its
    /// `updated` alone: that moves with every streamed piece). Snapshot and
    /// changes share one ordered connection, so no change can come before
    /// the list it applies to; a connection that falls behind is cut off,
    /// and the next one starts with the whole list again ([`crate::listed`]).
    /// Like [`Request::Watch`], such a connection is for watching only. An
    /// older service answers with an error: the client asks
    /// [`Request::List`] as before.
    FollowSessions,
    /// Move session `id`, before its first message, into a git worktree of
    /// its own on a branch of its own ([`crate::worktree`]), so that
    /// parallel sessions in one repository do not edit each other's files →
    /// [`Message::Ok`] once it is made (its `cwd` is the worktree's folder
    /// from then on). A folder outside git is an error. An older service
    /// answers with an error.
    Isolate {
        id: u64,
        #[serde(default)]
        base: Base,
    },
    /// Session `id` works in folder `cwd` from its next start (#1010): its
    /// own went, or the user chose another → [`Message::Ok`] once it is
    /// there. With `remake`, `cwd` is its own folder that went, made again
    /// first as a worktree of the repository it came from
    /// ([`crate::gone::origin`]). The CLI's session goes on in the new
    /// folder if its CLI can ([`crate::providers::CliAdapter::carry`]),
    /// else the next message starts a new one; the chat says which. Refused
    /// while its agent works. An older service answers with an error.
    Relocate {
        id: u64,
        cwd: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remake: bool,
    },
    /// Make session `id`, before its first message, continue the CLI's own
    /// session `session` (started in a terminal, Claude Desktop, Codex:
    /// [`Request::History`]), named `title` until it is renamed →
    /// [`Message::Ok`].
    Resume {
        id: u64,
        session: String,
        #[serde(default)]
        title: String,
        /// Its folder is gone ([`crate::history::Past::gone`]): the session
        /// is only shown, never continued ([`SessionInfo::past_only`]).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        read_only: bool,
    },
    /// The agent CLIs' own sessions ([`crate::history`]) that are not open
    /// here → [`Message::History`], and a new one whenever they change.
    /// Like [`Request::Watch`], such a connection is for watching only;
    /// the service reads the sessions only while one is open.
    History,
    /// Remove the worktree at `path` that a closed session left
    /// ([`Message::Kept`]), with its work and its branch → [`Message::Ok`].
    /// Only worktrees the service made are removed.
    RemoveWorktree { path: String },
    /// The sessions of project `project` that are finished (idle or asleep,
    /// nobody looking, their worktree clean or all pushed) →
    /// [`Message::Finished`], with what closing them frees; the window
    /// closes them one by one ([`Request::Close`]). An older service
    /// answers with an error.
    Finished { project: String },
    /// Archive one confirmed finished task of this project, rechecking membership, work and any remaining children.
    ArchiveFinished { project: String, id: u64, subtasks: Vec<u64> },
    /// Where the work of project `project`'s open sessions stands in git
    /// and on GitHub (`None`: of the sessions in no project) →
    /// [`Message::Work`]; dispatchers are not among them. By the
    /// dispatcher's door only its own project's. An older service answers
    /// with an error.
    Work {
        #[serde(default)]
        project: Option<String>,
    },
    /// The finished tasks of project dispatcher `id` (idle or asleep, its
    /// own), each with whether archiving it loses no work →
    /// [`Message::FinishedTasks`]; the dispatcher asks the user to archive the safe ones
    /// ([`Request::AskArchive`]). Asked for the system's dispatcher (no
    /// project), an error. An older service answers with an error.
    FinishedTasks { id: u64 },
    /// Archive session `id` only once its work is done and archiving it
    /// loses nothing → [`Message::DoneCheck`] when it is held (or with
    /// `check_only`, whatever the answer), else as [`Request::Close`]
    /// ([`Message::Ok`] or [`Message::Kept`]). Done is: its turn is over,
    /// nothing waits for the user, its subtasks are quiet, no file is left
    /// uncommitted and no commit unpushed in its folder, and its pull
    /// request is merged or there is none ([`crate::finished::DoneCheck`]).
    /// The dispatcher archives the user's chats by it. An older service
    /// answers with an error.
    CloseDone {
        id: u64,
        #[serde(default)]
        check_only: bool,
    },
    /// The user's «Проверить и закрыть» of chat `id` → [`Message::CloseChecked`]
    /// (`docs/brain-ui/sessions.md`): the service looks itself, with no
    /// agent, whether its work is merged, installed and checked live and
    /// nothing in it waits; then it archives the chat with its tree, as the
    /// user's «×». Otherwise one subtask on the service model («Служебная
    /// модель») is told what is missing, to finish it or say why not. Only
    /// the user's windows may ask it. An older service answers with an error.
    CloseCheck { id: u64 },
    /// Dispatcher `id` asks the user to archive `tasks` (#1102) →
    /// [`Message::ArchiveAsked`]. Nothing is archived now: the ask waits in
    /// the dispatcher's chat as an approval card ([`crate::archive_ask`]),
    /// and only the user's «Allow» there archives them; the dispatcher
    /// hears what became of them in its updates. A dispatcher archives by
    /// no other way. An older service answers with an error.
    AskArchive { id: u64, tasks: Vec<u64> },
    /// Stop job `job` of session `id` ([`crate::Job`]) → [`Message::Ok`];
    /// the job's end comes as its entry. An older service answers with an
    /// error.
    StopJob { id: u64, job: String },
    /// Put session `id`'s files back as they were at `checkpoint`
    /// ([`Event::Checkpoint`]); `dry`: only say which would change →
    /// [`Message::Ok`], and the answer as an [`Event::Rewound`] entry. An
    /// asleep agent is woken for it. An older service answers with an error.
    Rewind {
        id: u64,
        checkpoint: String,
        #[serde(default)]
        dry: bool,
    },
    /// Do `action` with MCP server `server` of session `id`'s running
    /// agent now (Claude Code's `/mcp reconnect|enable|disable`) →
    /// [`Message::Ok`], and the outcome as an [`Event::McpDone`] entry,
    /// then the servers' states as an [`Event::Mcp`]. An asleep agent is
    /// not woken for it: an error says so. An older service answers with an
    /// error.
    Mcp { id: u64, server: String, action: crate::McpAction },
    /// Dispatcher `id` goes over its tasks again in `minutes` (a round:
    /// [`crate::words::round`]), for `reason`; 0: no round until its tasks have news →
    /// [`Message::Ok`]. Its tools ask it; it decides how soon. An older
    /// service answers with an error.
    CheckBack {
        id: u64,
        minutes: u32,
        #[serde(default)]
        reason: String,
    },
    /// Dispatcher `id` settles item `item` of its scribe's journal
    /// (`nova_agent::scribe`, #2003): closed for `why`, or put off until
    /// the user speaks to it (`later`) → [`Message::Said`] with what was
    /// settled. An item of no task has no other step that closes it. An
    /// older service answers with an error.
    SettleItem {
        id: u64,
        item: u64,
        #[serde(default)]
        later: bool,
        #[serde(default)]
        why: String,
    },
    /// Dispatcher `id` rests (`true`): it hears its tasks' news only while
    /// someone listens to it; else (`false`, as made) it follows them with
    /// nobody listening too ([`SessionInfo::rest`]) → [`Message::Ok`]. An
    /// older service answers with an error.
    Rest { id: u64, rest: bool },
    /// Dispatcher `id`'s autopilot ([`crate::autopilot`]): on, it decides
    /// for the user in its tasks' work ([`SessionInfo::autopilot`]); off
    /// (as made), it asks them → [`Message::Ok`]. The user's alone: refused
    /// by every agent's door and to a caller that descends from an agent.
    /// An older service answers with an error.
    Autopilot { id: u64, on: bool },
    /// The user's desktop lent to a task by its dispatcher ([`crate::user_desk`]) → [`Message::UserDesk`].
    UserDesk { act: crate::user_desk::Act },
    /// Session `id` is called `title` from now on, as the user named it in
    /// the window («Переименовать»); a name the model was still making for
    /// it is not taken after → [`Message::Ok`]. An empty title is refused.
    /// An older service answers with an error.
    Rename { id: u64, title: String },
    /// The old routines file changed ([`crate::routines`]): its routines
    /// become repeating chats → [`Message::Ok`]. Kept for older `nova-ctl`.
    Routines,
    /// Session `id` repeats on `repeat`'s schedule from now on (its runs
    /// kept as they were), or stops repeating (`None`) → [`Message::Ok`].
    Repeat { id: u64, repeat: Option<crate::repeat::Repeat> },
    /// A run of repeating session `id` now, whatever its schedule; nothing
    /// when one goes on → [`Message::Ok`].
    RunNow { id: u64 },
    /// GitHub says `event` happened ([`crate::trigger`]): the tasks that
    /// run by it and whose folder is its repository's run, each once per
    /// event → [`Message::Ok`] at once, before any of them starts. Sent by
    /// the step on build-node's runner (`nova-ctl agent event`); never by
    /// an agent's door. An older service answers with an error.
    Github { event: Box<crate::trigger::GithubEvent> },
    /// Session `id` does not go on by itself after the limit
    /// ([`SessionInfo::resume_at`]) → [`Message::Ok`]. An older service
    /// answers with an error.
    CancelResume { id: u64 },
    /// «Кто делает»: session `id` runs on LLM profile `profile` (`None`:
    /// the subscription of its CLI) from its next turn, its model the
    /// profile's → [`Message::Ok`]. Only on the same CLI: its own session
    /// goes on. An older service answers with an error.
    UseProfile {
        id: u64,
        #[serde(default)]
        profile: Option<String>,
    },
    /// Session `id` runs on subscription `account` of its own CLI
    /// ([`crate::accounts`]; `None`: the user's own login) from its next
    /// turn → [`Message::Ok`]. Its CLI's conversation goes on: the
    /// subscriptions of one CLI share it. An older service answers with an
    /// error.
    UseAccount {
        id: u64,
        #[serde(default)]
        account: Option<u32>,
    },
    /// «Кто делает» in an open chat, another CLI: session `id` goes on
    /// with `provider` (on LLM profile `profile`, `None`: its
    /// subscription; `model`: `None` its default) from its next turn. The
    /// next agent is given what of the conversation it did not see
    /// ([`Item::Handoff`]); one of that CLI that had the chat before goes
    /// on with its own session (`docs/system-brain/switch-agent.md`) →
    /// [`Message::Ok`]. The same CLI is [`Request::UseProfile`]. An older
    /// service answers with an error, and nothing changes.
    UseAgent {
        id: u64,
        provider: Provider,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        login: Option<TaskLogin>,
    },
    /// The archive: the closed sessions, the latest first, at most
    /// [`ARCHIVE_SHOWN`] → [`Message::Archive`]. An older service answers
    /// with an error.
    Archive,
    /// Bring closed session `id` back to the open ones, asleep →
    /// [`Message::Ok`]. With `report`, the answer waits until its worktree
    /// is looked at (made again if the archive removed it) and is
    /// [`Message::Reopened`], saying what became of it (an older service:
    /// [`Message::Ok`] at once). By the dispatcher's door, only its tasks
    /// and its project's sessions come back. An older service answers with
    /// an error.
    Reopen {
        id: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        report: bool,
    },
    /// The open sessions whose conversation (the user's messages and the
    /// agent's answers) has `text`, in any case → [`Message::Found`]; none
    /// for text shorter than [`FIND_MIN`] letters. An older service
    /// answers with an error.
    Find { text: String },
    /// A question on the side of session `id` («/btw»): a copy of its
    /// conversation answers it with no tools, and nothing keeps it — the
    /// session, its agent and its journal never hear of it → [`Message::Said`]
    /// once the answer is whole. An older service answers with an error.
    Aside { id: u64, text: String },
    /// «Итог» of session `id`: what was done, the problems and where it
    /// stands, told briefly by a copy of its conversation on the service
    /// model («Роли»), with no tools → [`Message::Said`] (Markdown). An
    /// older service answers with an error.
    Summary { id: u64 },
    /// What the user is likely to say next in session `id`, after its last
    /// turn, guessed by its CLI's quick model → [`Message::Said`]; empty:
    /// no guess. An older service answers with an error.
    Next { id: u64 },
    /// «Отложить»: session `id` leaves the lists until `until` (Unix ms),
    /// then comes back by itself — sooner when it asks for an approval or
    /// a question, fails, or the user says something to it; `None` brings
    /// it back now ([`SessionInfo::snoozed`]) → [`Message::Ok`]. Its agent
    /// works on meanwhile. A time not ahead is refused. An older service
    /// answers with an error.
    Snooze {
        id: u64,
        #[serde(default)]
        until: Option<i64>,
    },
    /// «Это не вопрос»: the question in words the service read off session
    /// `id`'s answer ([`SessionInfo::asks`]) is none, by the user's word —
    /// it waits for nobody, and its agent is told nothing → [`Message::Ok`].
    /// A card is answered, not this; a session with no such question is
    /// refused. Only the user's door may ask it. An older service answers
    /// with an error.
    NotAQuestion { id: u64 },
    /// The decisions that wait for the person now, among the sessions the
    /// asking door reaches ([`crate::decisions`]) → [`Message::Decisions`].
    /// An older service answers with an error.
    Decisions,
    /// The ledger of the asking dispatcher ([`crate::ledger`]): every open
    /// piece of work it looks after with its entry → [`Message::Ledger`].
    /// An older service answers with an error.
    Ledger,
    /// Write on session `id`'s entry in its dispatcher's ledger: what
    /// `change` names changes → [`Message::Ok`]. Only the dispatcher that
    /// looks after the work writes it (and the user). An older service
    /// answers with an error.
    Goal {
        id: u64,
        #[serde(default)]
        change: crate::ledger::Change,
    },
    /// Asks of a project's board ([`crate::board`]): read it, write its plan,
    /// start a work, write or settle a note ([`crate::board::view::Ask`]) →
    /// [`Message::Board`]. `project`: named by the user's door; a dispatcher
    /// and a session of a project ask of their own. An older service
    /// answers with an error.
    Board { #[serde(default, skip_serializing_if = "Option::is_none")] project: Option<String>, #[serde(default)] ask: crate::board::view::Ask },
    /// The dispatcher's project or, for the system dispatcher, its task tree. Read by that dispatcher, its secretary or the user.
    ProjectSummary { dispatcher: u64, #[serde(default, skip_serializing_if = "Option::is_none")] since: Option<String> },
    /// Read one recorded turn, command result or edit in this summary's scope, answered by Message::Said.
    ProjectEvidence { dispatcher: u64, id: u64, seq: u64 },
    /// The asking project's dispatcher sets its project's instructions
    /// ([`Project::instructions`], what every agent of the project is
    /// told) to `text`, whole; `why`: its reason, for its journal → [`Message::Said`]
    /// with what changed. Only a project's dispatcher, and only that
    /// field of its own project. An older service answers with an error.
    ProjectInstructions {
        text: String,
        #[serde(default)]
        why: String,
    },
    /// «Освободить место» ([`crate::reclaim`]): with `dry_run` (the
    /// default), only look — what sessions and tasks left that can go,
    /// with sizes and why, and what stays and why → [`Message::Reclaimed`];
    /// else remove the items of `ids` from that list, each looked at again
    /// first, and answer with what is left. An older service answers with
    /// an error.
    Reclaim {
        #[serde(default = "yes")]
        dry_run: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<String>,
    },
    /// «Удалить навсегда» ([`crate::erase`]): session `id` — closed
    /// first if it is open, as [`Request::Close`] — is erased: its journal,
    /// description and files, and the CLI's own session the Помощник
    /// started for it; its worktree and branch go by the rules of
    /// [`Request::Reclaim`] and stay, with why, when they hold work found
    /// nowhere else → [`Message::Deleted`]. A dispatcher's tasks are
    /// archived, not erased. An older service answers with an error.
    Delete { id: u64 },
    /// Read the limits of `provider`'s login `account` (`None`: its CLI's
    /// user's own) from the provider now, every window of them
    /// ([`crate::usage`]) → [`Message::Usage`] once they came, or an error
    /// saying why not (no sign-in, the sign-in expired, no network). They
    /// are kept as the limits heard from chats are, so the followers hear
    /// them too. An older service answers with an error.
    RefreshLimits {
        provider: Provider,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<u32>,
    },
    /// Bring phone access to what the user's file names now ([`crate::phone_access`]): the owner starts if it does
    /// not run — the person may be asked about its keys in the protected window, and the answer waits for them —
    /// and listens on the addresses it does not serve yet → [`Message::PhoneAccess`]. The user's door only. An
    /// older service answers with an error.
    PhoneAccess,
}

fn yes() -> bool {
    true
}

/// The fewest letters [`Request::Find`] looks for: fewer match nearly
/// every conversation.
pub const FIND_MIN: usize = 3;

/// When closed session `id` was archived (Unix ms), in [`Message::Archive`].
/// A list, not a map by id: a message is read through serde's buffer for
/// its `kind`, where a map's number keys are text and fail (seen by
/// `scripts/check-agentd-promises`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedAt {
    pub id: u64,
    pub at: i64,
}

/// The most closed sessions [`Request::Archive`] gives: the latest work, a
/// page a person reads; older ones stay on disk and in the CLIs' history.
pub const ARCHIVE_SHOWN: usize = 100;

/// How the answer of a «Проверить и закрыть» subtask ([`Request::CloseCheck`])
/// begins when it finished what was missing: the service looks again then: the first
/// non-empty line starts with it. Anything else keeps the parent open.
pub const CLOSE_YES: &str = "✅";

/// Whether `answer`, a «Проверить и закрыть» subtask's, says it finished.
pub fn close_yes(answer: &str) -> bool {
    answer.lines().map(str::trim).find(|l| !l.is_empty()).is_some_and(|l| l.starts_with(CLOSE_YES))
}

/// Where a session's worktree starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Base {
    /// The remote's default branch as last fetched (`origin/HEAD`), else
    /// `HEAD`. The service fetches nothing.
    Remote,
    /// The commit the folder is on now: the user's work, pushed or not
    /// (a base this build does not know reads as this).
    #[default]
    #[serde(other)]
    Head,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // one message per line read off a socket, read once: a box would only move a session's description to the heap
pub enum Message {
    /// The open sessions, and the subscription limits the service knows of,
    /// one per account (an older service: none).
    Sessions {
        sessions: Vec<SessionInfo>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        limits: Vec<AccountLimits>,
    },
    Created { id: u64 },
    /// The closed sessions ([`Request::Archive`]), the latest first, and
    /// when each was archived (an older service: none).
    Archive {
        sessions: Vec<SessionInfo>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        closed_at: Vec<ClosedAt>,
    },
    /// Session `id` is open again ([`Request::Reopen`] with `report`), and
    /// what became of its worktree; `None`: it works in no worktree of ours.
    Reopened {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tree: Option<crate::worktree::TreeBack>,
    },
    /// The sessions whose conversation has the text asked for ([`Request::Find`]).
    Found { text: String, ids: Vec<u64> },
    /// The answer to [`Request::Aside`] or [`Request::Next`].
    Said { text: String },
    /// The journal up to `last_seq` has been sent; `pending` are the
    /// approvals still waiting for an answer.
    Attached { info: Box<SessionInfo>, last_seq: u64, pending: Vec<String> },
    Ok,
    Error { message: String },
    /// An entry of session `id`.
    Entry { id: u64, entry: Entry },
    /// A quick phrase for session `id`'s `turn`, to the client that talks
    /// with it ([`Request::Talk`]): one short live phrase while its agent
    /// thinks, which the agent's answer goes on from. The client says it
    /// only while the turn has said nothing yet, and then tells the service
    /// ([`Request::QuickSaid`]). `about`: the journal's seq of the message
    /// the phrase is on (the person's words, the tasks' news) — the client
    /// does not say a phrase on what the person has spoken after; 0 from a
    /// service that does not tell it.
    Quick {
        id: u64,
        turn: u64,
        text: String,
        #[serde(default)]
        about: u64,
    },
    /// What session `id` asks in words ([`Request::Asked`]): the question
    /// and its name for [`Request::AnswerSaid`] ([`SessionInfo::asks_token`]).
    /// A question that asks consent to send or publish a text is not given:
    /// its consent is a card's ([`crate::outward`]).
    Asked { id: u64, token: String, question: String },
    /// Task `id` took the answer the user said aloud to its question or
    /// card `approval` (#605): its agent went on with it. Sent to the
    /// window that holds the talk with its dispatcher.
    VoicedTaken { id: u64, approval: String },
    /// Words a phone delivered to session `id` will not reach its agent: they
    /// were removed from its queue by hand, or could not be given to it after
    /// they were taken (the `whom` judge's verdict, the model server's wait).
    /// `delivery` is their identity as the phone gave it. Sent only to a
    /// phone's talk lease that holds the session's talk, which ends what
    /// waited for them; never to a window (an older one cannot read it).
    NotSaid { id: u64, delivery: crate::follow::Delivery },
    Summary { summary: Summary },
    /// Nothing holds the service now, and no new turn starts until the
    /// connection that asked [`Request::Drain`] ends: restart it.
    Drained,
    /// The answer to [`Request::Holding`]: sessions that a restart would cut now.
    Holding { holding: usize },
    Brief { brief: Brief },
    Projects { projects: Vec<Project> },
    DispatcherSettings { snapshot: Box<crate::dispatcher_settings::Snapshot> },
    UserDesk { state: Box<crate::user_desk::State> },
    Project { project: Box<Project> },
    /// The CLIs' own sessions, the latest first ([`Request::History`]).
    History { sessions: Vec<crate::history::Past> },
    /// The session is closed, and its worktree at `path` on `branch` is
    /// kept: it holds work (`why`), or whether it does could not be told.
    /// [`Request::RemoveWorktree`] removes it; resuming the session goes on
    /// in it.
    Kept { path: String, branch: String, why: String },
    /// [`Request::Finished`]: the project's finished sessions whose archive
    /// loses nothing, and those resting for good but held back (`kept`:
    /// work no remote has, the user's chat open…), each with why.
    Finished {
        sessions: Vec<crate::finished::Done>,
        #[serde(default)]
        kept: Vec<crate::finished::Checked>,
    },
    /// [`Request::Work`]: the work of each session asked for.
    Work { sessions: Vec<crate::work::Work> },
    /// [`Request::FinishedTasks`]: a project dispatcher's finished tasks.
    FinishedTasks { tasks: Vec<crate::finished::Checked> },
    /// [`Request::CloseDone`]: whether the session's work is done and why.
    DoneCheck { check: crate::finished::DoneCheck },
    /// [`Request::CloseCheck`]: what was found and what was done.
    CloseChecked { check: crate::finished::Closing },
    /// [`Request::AskArchive`]: the card's approval in the dispatcher's
    /// chat, and the tasks it asks the user about.
    ArchiveAsked { approval: String, tasks: Vec<crate::archive_ask::Asked> },
    /// [`Request::CloseTree`] without `with_work`: nothing is closed, for in
    /// session `id`'s tree of `going` sessions (it included) these work.
    AtWork { id: u64, going: usize, working: Vec<crate::at_work::Working> },
    /// [`Request::Decisions`]: what waits for the person, the longest wait first.
    Decisions { decisions: Vec<crate::decisions::Decision> },
    /// [`Request::Ledger`]: the work the asking dispatcher looks after.
    Ledger { entries: Vec<crate::ledger::Entry> },
    /// A snapshot or changes for the reader of Request::ProjectSummary.
    ProjectSummary { summary: Box<crate::project_summary::ProjectSummary> },
    /// A project's board as its asker sees it ([`Request::Board`]); `wrote`:
    /// what a write made or changed («w3», «#7»), empty for a read.
    Board { board: Box<crate::board::view::View>, #[serde(default, skip_serializing_if = "String::is_empty")] wrote: String },
    /// The answer to [`Request::Reclaim`].
    Reclaimed { report: Box<crate::reclaim::Report> },
    /// The answer to [`Request::Delete`].
    Deleted { report: Box<crate::erase::Erased> },
    /// To watchers ([`Request::Watch`]): a session finished, failed or
    /// waits for the user, or that is over ([`crate::notice`]).
    Notice { notice: Notice },
    /// To followers ([`Request::FollowSessions`]): sessions opened or
    /// changed (whole, the latest first), sessions closed (their ids), and
    /// the accounts' limits when they changed.
    Listed {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<SessionInfo>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        removed: Vec<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limits: Option<Vec<AccountLimits>>,
    },
    /// To followers ([`Request::FollowSessions`]): projects' boards in a
    /// line, after the whole list each, then each one that changed (an
    /// older window reads it as [`Message::Unknown`] and lets it be).
    Boards { boards: Vec<crate::board::view::Tally> },
    /// The answer to [`Request::RefreshLimits`]: the account's limits as
    /// read now.
    Usage { limits: Box<AccountLimits> },
    /// The answer to [`Request::PhoneAccess`]: phone access as the service left it.
    PhoneAccess { access: crate::phone_access::Access },
    /// A message of a kind this build does not know: a newer service.
    #[serde(other)]
    Unknown,
}

/// The sessions at a glance: the top bar's agent indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    /// Open sessions, asleep or not.
    #[serde(default)]
    pub sessions: usize,
    /// Agents at work.
    #[serde(default)]
    pub working: usize,
    /// Agents waiting for the user to answer an approval.
    #[serde(default)]
    pub waiting: usize,
    /// Tasks the user's own desktop is lent to now ([`crate::user_desk`]): the top bar says so.
    #[serde(default)]
    pub user_desk: usize,
}

impl Summary {
    /// An agent works or waits for the user.
    pub fn busy(&self) -> bool {
        self.working + self.waiting > 0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    /// Unix time in milliseconds.
    #[serde(default)]
    pub at: i64,
    pub item: Item,
}

// serde: closed — journal entries only: the client skips an entry it cannot read whole (`client::read_line`)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    /// What the user said; `attachments`: the service's copies of the files
    /// given with it. `source`: who said it when not the user — [`UPDATES`]
    /// for the tasks' progress the service tells a dispatcher. An older
    /// window shows such a message as the user's, marked in its text.
    User {
        /// Identity supplied by the authenticated phone door at admission.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        /// Boxed: a phone-only field must not widen every journal entry held in memory.
        delivery: Option<Box<crate::follow::Delivery>>,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        /// The side question's answer brought back with it ([`Request::Say`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aside: Option<crate::aside::Carried>,
        /// The reaction this turn is ([`Request::Say`]): a window draws its
        /// chip, an older one `text` ([`crate::reaction::shown`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reaction: Option<crate::reaction::Reaction>,
        /// Said aloud, the answer to a task's question ([`crate::aloud`]):
        /// set by the service alone; the agent hears the words after its mark.
        /// Boxed, as `delivery`: rare, it must not widen every entry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aloud: Option<Box<crate::aloud::Aloud>>,
        /// Passed on by the session's voice (a dispatcher's secretary, a
        /// chat's voice) in the person's name: still the person's word to
        /// the agent, but a window shows the person's own words — the
        /// [`Item::Voice`] before it — and keeps this with the work.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        relayed: bool,
    },
    Agent { event: Event },
    Answered { approval: String, decision: Decision },
    /// Approval `approval` was answered by the user's voice, right after
    /// its [`Item::Answered`]: the words that answered it
    /// ([`Request::AnswerSaid`]), so what went out on a spoken «да» can be
    /// read back. A window of an older build skips the entry as one it
    /// cannot read.
    Voiced { approval: String, heard: String },
    /// What «Охрана» noticed in the agent's work ([`crate::guard`]): the
    /// service's word, after the step it is about. A window of an older
    /// build skips the entry as one it cannot read.
    Guard { finding: crate::guard::Finding },
    /// The chat went on with another agent CLI ([`Request::UseAgent`]),
    /// right before the message the new agent was the first to hear: who
    /// had it, who has it now and what of the conversation was handed
    /// over. A window of an older build skips the entry as one it cannot
    /// read.
    Handoff { handed: crate::handoff::Handed },
    /// What the quick voice said aloud while the agent thought
    /// ([`Request::QuickSaid`]): a window shows it as a quiet line. A
    /// window of an older build skips the entry as one it cannot read.
    Quick {
        text: String,
        /// The agent was told it in its turn ([`crate::Protocol::note`]);
        /// else it is told ahead of its next message
        /// ([`crate::quick::said_before`]).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        noted: bool,
    },
    /// In a voice talk the person did not hear `text` of the agent's answer
    /// ([`Request::Unheard`]); `cut`: they heard its start. `noted`: the
    /// agent was told in its running turn; else it is told ahead of its next
    /// message ([`crate::quick::unheard`]). What the journal says was heard
    /// is what the agent believes it said. A window of an older build skips
    /// the entry as one it cannot read.
    Unheard {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        noted: bool,
    },
    /// The record of a dispatcher's autopilot ([`crate::autopilot`]): the
    /// user turned it on or off, or the dispatcher decided in their name —
    /// in its own journal and in that of the session it decided for. A
    /// window of an older build skips the entry as one it cannot read.
    Autopilot { note: crate::autopilot::Note },
    /// Words the voice talk's microphone heard that were said to someone
    /// else ([`crate::whom`]): kept from the agent, which is never told
    /// them, and shown in the chat as such. A window of an older build
    /// skips the entry as one it cannot read. `delivery`: the phone's
    /// identity of the words, when a phone's talk heard them.
    Aside {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delivery: Option<Box<crate::follow::Delivery>>,
    },
    /// A voice talk about this session with its voice (a dispatcher's
    /// secretary, a chat's voice companion), in this session's journal so
    /// its chat shows it where it was said: what the person said to the
    /// voice, or (`answer`) one message the voice answered. Never told to
    /// this session's agent: what the voice passes on comes as a
    /// [`Item::User`] marked `relayed`. A window of an older build skips
    /// the entry as one it cannot read.
    Voice {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        answer: bool,
    },
}

impl Request {
    /// A user message without attachments.
    pub fn say(id: u64, text: impl Into<String>) -> Request {
        Request::Say { id, text: text.into(), attachments: Vec::new(), follow: Follow::Direct, aside: None, reaction: None, heard: false }
    }

    /// Bring closed session `id` back, answered [`Message::Ok`] at once.
    pub fn reopen(id: u64) -> Request {
        Request::Reopen { id, report: false }
    }
}

fn none_judged(n: &u32) -> bool {
    *n == 0
}

/// [`Item::User`]'s `source` for the tasks' progress told to a dispatcher.
pub const UPDATES: &str = "updates";
/// [`Item::User`]'s `source` for the service going on by itself once the
/// subscription's limit started over ([`SessionInfo::resume_at`]).
pub const RESUMED: &str = "resumed";
/// [`Item::User`]'s `source` for the service going on by itself in a chat
/// the limit stopped, once the user moved it to another subscription.
pub const MOVED: &str = "moved";
/// [`Item::User`]'s `source` for the merge train handing a pull request it
/// took off back to the chat that made it (`docs/TRAIN.md`).
pub const TRAIN: &str = "train";
/// A dispatcher's whole answer when what it heard was not for it (the user
/// talks to someone else, on the phone): the voice says nothing of it and
/// the shell shows no banner.
pub const SILENT: &str = "[молчу]";

/// Whether an answer is the dispatcher keeping silent ([`SILENT`]).
pub fn is_silent(text: &str) -> bool {
    text.trim() == SILENT
}

impl Message {
    /// Whether the service sends it by itself, not as a reply to a request
    /// ([`Message::Quick`]): a client must never take it for one.
    pub fn is_push(&self) -> bool {
        matches!(self, Message::Quick { .. } | Message::Drained | Message::VoicedTaken { .. } | Message::NotSaid { .. })
    }
}

impl Item {
    /// What the user said, without attachments.
    pub fn user(text: impl Into<String>) -> Item {
        Item::User { relayed: false, aloud: None, delivery: None,
            text: text.into(), attachments: Vec::new(), source: None, aside: None, reaction: None }
    }

    /// A message the service itself says to the agent (`source`: [`UPDATES`]).
    pub fn said_by(source: &str, text: impl Into<String>) -> Item {
        Item::User { relayed: false, aloud: None, delivery: None,
            text: text.into(), attachments: Vec::new(), source: Some(source.into()), aside: None, reaction: None }
    }

    /// The streamed piece this item carries: its kind, the agent's id and
    /// the text. Pieces of the same kind and id join into one entry.
    pub fn piece(&self) -> Option<(&'static str, &str, &str)> {
        match self {
            Item::Agent { event: Event::Text { id, delta } } => Some(("text", id, delta)),
            Item::Agent { event: Event::Thinking { id, delta } } => Some(("thinking", id, delta)),
            Item::Agent { event: Event::ToolOutput { id, delta } } => Some(("output", id, delta)),
            _ => None,
        }
    }

    /// Append the piece `more` (of the same kind and id) to this item.
    pub fn extend(&mut self, more: &str) {
        if let Item::Agent { event: Event::Text { delta, .. } | Event::Thinking { delta, .. } | Event::ToolOutput { delta, .. } } = self {
            delta.push_str(more);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The agent is not running; the next message starts it and it picks up
    /// the conversation.
    Asleep,
    /// Running, waiting for a message.
    Idle,
    Working,
    /// Waiting for the user to answer an approval.
    Waiting,
    /// A state this build does not know: a newer service.
    #[serde(other)]
    Unknown,
}

/// What a session is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The voice of NovaOS: a fast model that talks with the user and
    /// hands real work to task sessions, which run in the background and
    /// whose progress the service tells it.
    Dispatcher,
    /// The voice companion of one chat (its [`SessionInfo::parent`]): the
    /// user talks with it by voice about that chat while it works; it
    /// looks at the chat, answers briefly and passes on what the user
    /// wants. Not in the window's lists: it is part of talking.
    Companion,
    /// A conversation with the user, or a task a dispatcher started (a
    /// role this build does not know reads as this).
    #[default]
    #[serde(other)]
    Chat,
}

impl Role {
    pub fn is_chat(&self) -> bool {
        *self == Role::Chat
    }

    /// A voice companion ([`Role::Companion`]).
    pub fn is_companion(&self) -> bool {
        *self == Role::Companion
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {

    pub id: u64,
    pub provider: Provider,
    pub cwd: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub autonomy: Autonomy,
    /// Its own effort ([`Request::Effort`]); `None`: its role's in Settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The LLM profile the session runs on (its name only); `None`: the
    /// subscription.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The subscription of its own it runs on ([`crate::accounts`], by
    /// id); `None`: its CLI's login of the user (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
    /// The first message, shortened; empty before it.
    #[serde(default)]
    pub title: String,
    pub state: State,
    /// The agent's own session id, to pick the conversation up again.
    #[serde(default)]
    pub agent_session: Option<String>,
    /// Unix time in milliseconds.
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub updated: i64,
    /// How far the agent's latest plan has got ([`Event::Plan`]); `None`:
    /// no plan yet (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Progress>,
    /// What the session is for; `Chat` from an older service.
    #[serde(default, skip_serializing_if = "Role::is_chat")]
    pub role: Role,
    /// The dispatcher whose task this is: a window shows the tasks under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// A dispatcher's secretary ([`Role::Companion`], `docs/system-brain/secretary.md`): the dispatcher it talks
    /// for. Not its `parent`: it is no task of the dispatcher's. `None`: a chat's voice, or any other session (and
    /// from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_of: Option<u64>,
    /// The project it belongs to ([`Request::Projects`]): a project's
    /// dispatcher and its tasks; `None`: outside projects (and from an
    /// older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// A dispatcher that rests ([`Request::Rest`]): its tasks' news wait
    /// until someone listens to it. `false` (as made, and from an older
    /// service): it follows its tasks whether anyone listens or not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rest: bool,
    /// It repeats on a schedule in this chat ([`crate::repeat`],
    /// [`Request::Repeat`]); `None`: a task done once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<crate::repeat::Repeat>,
    /// When the service goes on with it by itself (unix time in ms): its
    /// turn was stopped by the subscription's limit ([`crate::Event::Limited`]),
    /// which starts over then. A message, «Стоп», closing it or
    /// [`Request::CancelResume`] drop it. `None`: nothing planned (and from
    /// an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_at: Option<i64>,
    /// Messages the user queued while the agent worked ([`crate::follow`]),
    /// oldest first: one goes when a turn ends well.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<Queued>,
    /// The queue waits for the user: the turn was stopped or failed, or the
    /// service restarted. A message the user sends goes on with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_held: bool,
    /// Words the voice talk's microphone heard that wait for whom they were
    /// said to ([`crate::whom`]): a window keeps showing them as accepted
    /// until they land. An older service says none.
    #[serde(default, skip_serializing_if = "none_judged")]
    pub judging: u32,
    /// «Отложено»: until when (Unix ms) the session is out of the lists
    /// ([`Request::Snooze`]); `None`: in them (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed: Option<i64>,
    /// When the person's own words to it were last said (Unix ms): a voice
    /// talk tells its agent how long they were away ([`crate::quick::away`]).
    /// Kept here, not looked up in the journal: its window in memory is
    /// empty after the service restarts and holds no words said long ago
    /// (#2177). `None`: never, or kept by an older service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_at: Option<i64>,
    /// The CLI sessions the chat had on other CLIs ([`crate::handoff::Leg`]);
    /// the current one is [`SessionInfo::agent_session`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legs: Vec<crate::handoff::Leg>,
    /// A switch to another CLI not finished yet ([`Request::UseAgent`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handing: Option<crate::handoff::Handing>,
    /// Its conversation compacted by NovaOS ahead of the window's end
    /// ([`crate::compact`]): the digest that stands, and whether it waits
    /// to be applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<crate::compact::Compaction>,
    /// A CLI's session whose folder is gone, opened to be read: no agent
    /// ever starts in it (`claude --resume` from another folder would not
    /// find the session), and a message is refused. `false` (and from an
    /// older service): an ordinary chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub past_only: bool,
    /// Its latest turn ended asking the person in words, not with a
    /// question card ([`crate::asks`]): that question, as the service read
    /// it off the answer. `None`: it asks nothing (and from an older
    /// service). The next turn clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// A dispatcher on autopilot ([`crate::autopilot`], [`Request::Autopilot`]):
    /// it decides for the user in its tasks' work. `false` (as made, and
    /// from an older service): it asks the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autopilot: bool,
    /// Where the chat is published in Claude's own apps ([`crate::publish`]):
    /// its entry there, which the next start comes back to. `None`: not
    /// published (yet, or not a Claude chat, and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<crate::publish::Link>,
    /// Its entry in the ledger of the dispatcher that looks after it
    /// ([`crate::ledger`], [`Request::Goal`]): what the work is for and
    /// what shows it reached, written by the dispatcher. `None`: none yet
    /// (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<crate::ledger::Goal>,
    /// A window talks with it by voice now («Разговор»), its microphone on
    /// or paused: a restart of the service would cut the talk ([`crate::drain`]).
    /// `false` (and from an older service): nobody does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub talk: bool,
    /// The user's own desktop is lent to it until then ([`crate::user_desk`]); `None`: not (and from an older service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_desk: Option<crate::user_desk::Lease>,
}

/// The longest line either side of the socket takes.
///
/// - Why: a line is held whole until it ends; a peer that never ends one
///   (a broken or hostile client) would otherwise take all the memory.
/// - What it cuts: a request longer than this (a pasted text of 64 MB;
///   files go by path, not inside) is answered with an error; a client
///   given a longer line drops the connection, since it cannot tell which
///   reply was lost, and connects again.
/// - Big work: the service's own lines are far shorter: journal items are
///   cut to 256 KB, a replay goes in pieces of 256 KB.
/// - Who sees it: the user, as the error of that one request.
pub const MAX_LINE: usize = 64 * 1024 * 1024;

// The service's socket and the variables its agents find it and their roles by ([`env`]).
mod env;
pub use env::*;
mod limits;
pub use limits::AccountLimits;

#[cfg(test)]
mod private_dir_tests {
    use super::private_dir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_a_closed_folder_of_ones_own_is_taken() {
        let dir = std::env::temp_dir().join(format!("nova-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        private_dir(&dir).unwrap();
        private_dir(&dir).expect("made before by us: taken");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(private_dir(&dir).is_err(), "open to others: someone else could own the socket in it");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Approval, Tool};

    #[test]
    fn lines_round_trip() {
        let msgs = [
            Message::Entry { id: 3, entry: Entry { seq: 7, at: 1, item: Item::Agent { event: Event::Approval(Approval { id: "a".into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None }) } } },
            Message::Entry { id: 3, entry: Entry { seq: 8, at: 2, item: Item::Agent { event: Event::Error("boom".into()) } } },
            Message::Entry { id: 3, entry: Entry { seq: 9, at: 3, item: Item::Answered { approval: "a".into(), decision: Decision::AllowSession } } },
            Message::Error { message: "no such session".into() },
        ];
        for m in msgs {
            let line = serde_json::to_string(&m).unwrap();
            assert!(!line.contains('\n'));
            assert_eq!(serde_json::from_str::<Message>(&line).unwrap(), m);
        }
        let req: Request = serde_json::from_str(r#"{"op":"create","provider":"codex","cwd":"/p","model":null,"autonomy":"auto"}"#).unwrap();
        assert_eq!(req, Request::Create { provider: Provider::CODEX, cwd: "/p".into(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None }, "an older client names no profile");
        let with = Request::Create { provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, profile: Some("Шлюз".into()), role: Role::Chat, parent: None };
        assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&with).unwrap()).unwrap(), with);
        let info: SessionInfo = serde_json::from_str(r#"{"id":1,"provider":"claude","cwd":"/p","state":"idle"}"#).unwrap();
        assert_eq!(info.profile, None, "an older service's session runs on the subscription");
        assert!(!serde_json::to_string(&info).unwrap().contains("profile"), "and reads the same to an older window");
        assert_eq!(info.plan, None, "nor has a plan");
        let planned = SessionInfo { plan: Some(Progress { done: 3, total: 7 }), ..info.clone() };
        let line = serde_json::to_string(&planned).unwrap();
        assert!(line.contains(r#""plan":{"done":3,"total":7}"#), "{line}");
        assert_eq!(serde_json::from_str::<SessionInfo>(&line).unwrap(), planned);
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"watch"}"#).unwrap(), Request::Watch);
        let configure: Request = serde_json::from_str(r#"{"op":"configure","id":4,"autonomy":"auto"}"#).unwrap();
        assert_eq!(configure, Request::Configure { id: 4, model: None, autonomy: Some(Autonomy::Auto) });
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"configure","id":4,"autonomy":"plan"}"#).unwrap(), Request::Configure { id: 4, model: None, autonomy: Some(Autonomy::Plan) });
        let summary: Message = serde_json::from_str(r#"{"kind":"summary","summary":{"sessions":2,"later":true}}"#).unwrap();
        assert_eq!(summary, Message::Summary { summary: Summary { sessions: 2, working: 0, waiting: 0, user_desk: 0 } }, "missing counts are 0, new ones ignored");
        let notice: Message = serde_json::from_str(r#"{"kind":"notice","notice":{"id":3,"kind":"approval"}}"#).unwrap();
        assert!(matches!(notice, Message::Notice { notice } if notice.id == 3 && notice.kind == NoticeKind::Approval));
    }

    #[test]
    fn pieces_of_the_same_message_join() {
        let mut a = Item::Agent { event: Event::Text { id: "m".into(), delta: "Hel".into() } };
        assert_eq!(a.piece(), Some(("text", "m", "Hel")));
        a.extend("lo");
        assert_eq!(a, Item::Agent { event: Event::Text { id: "m".into(), delta: "Hello".into() } });
        assert_eq!(Item::user("hi").piece(), None);
    }

    #[test]
    fn attachments_are_new_fields_old_lines_still_read() {
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"say","id":3,"text":"hi"}"#).unwrap(), Request::say(3, "hi"), "an older client attaches nothing");
        assert_eq!(serde_json::to_string(&Request::say(3, "hi")).unwrap(), r#"{"op":"say","id":3,"text":"hi"}"#, "and reads the same to an older service");
        let with = Request::Say { id: 3, text: String::new(), attachments: vec!["/home/u/a.png".into()], follow: Follow::Steer, aside: None, reaction: None, heard: false };
        assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&with).unwrap()).unwrap(), with);
        let old: Entry = serde_json::from_str(r#"{"seq":1,"at":0,"item":{"type":"user","text":"hi"}}"#).unwrap();
        assert_eq!(old.item, Item::user("hi"), "an older journal");
        let item = Item::User { relayed: false, aloud: None, delivery: None,
            text: "что тут?".into(), attachments: vec!["/s/1/files/a.png".into()], source: None, aside: None, reaction: None };
        let line = serde_json::to_string(&item).unwrap();
        assert!(line.contains("attachments"));
        assert_eq!(serde_json::from_str::<Item>(&line).unwrap(), item);
        assert!(!serde_json::to_string(&Item::user("hi")).unwrap().contains("attachments"));
    }

    #[test]
    fn a_chats_voice_companion_on_the_wire() {
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"companion","of":7}"#).unwrap(), Request::Companion { of: 7 });
        let info: SessionInfo = serde_json::from_str(r#"{"id":9,"provider":"claude","cwd":"/p","state":"idle","role":"companion","parent":7}"#).unwrap();
        assert_eq!((info.role, info.parent), (Role::Companion, Some(7)));
        assert!(info.role.is_companion() && !info.role.is_chat());
        assert_eq!(serde_json::from_str::<SessionInfo>(&serde_json::to_string(&info).unwrap()).unwrap(), info);
    }

    #[test]
    fn dispatchers_and_their_tasks_read_in_old_and_new_builds() {
        // An older client's create, and what a newer one sends for a task.
        let old: Request = serde_json::from_str(r#"{"op":"create","provider":"claude","cwd":"/p","model":null,"autonomy":"ask"}"#).unwrap();
        let Request::Create { role, parent, .. } = &old else { panic!() };
        assert_eq!((*role, *parent), (Role::Chat, None));
        assert!(!serde_json::to_string(&old).unwrap().contains("role"), "a chat's create reads the same to an older service");
        let task = Request::Create { provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(4) };
        let line = serde_json::to_string(&task).unwrap();
        assert!(line.ends_with(r#""parent":4}"#), "{line}");
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), task);
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"dispatcher"}"#).unwrap(), Request::Dispatcher { provider: None, model: None, autonomy: None, project: None });
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"brief","id":2}"#).unwrap(), Request::Brief { id: 2 });
        // A session of an older service is a chat of nobody's; a role from a newer one is a chat too.
        let info: SessionInfo = serde_json::from_str(r#"{"id":1,"provider":"claude","cwd":"/p","state":"idle"}"#).unwrap();
        assert_eq!((info.role, info.parent), (Role::Chat, None));
        let line = serde_json::to_string(&info).unwrap();
        assert!(!line.contains("role") && !line.contains("parent"), "{line}");
        let dispatcher = SessionInfo { role: Role::Dispatcher, ..info.clone() };
        let line = serde_json::to_string(&dispatcher).unwrap();
        assert!(line.contains(r#""role":"dispatcher""#), "{line}");
        assert_eq!(serde_json::from_str::<SessionInfo>(&line).unwrap(), dispatcher);
        let future: SessionInfo = serde_json::from_str(r#"{"id":1,"provider":"claude","cwd":"/p","state":"idle","role":"narrator","parent":3}"#).unwrap();
        assert_eq!((future.role, future.parent), (Role::Chat, Some(3)));
        // Updates told to a dispatcher: a user message with a source; an older window reads it as the user's.
        let item = Item::said_by(UPDATES, "[обновления задач] …");
        let line = serde_json::to_string(&item).unwrap();
        assert_eq!(line, r#"{"type":"user","text":"[обновления задач] …","source":"updates"}"#);
        assert_eq!(serde_json::from_str::<Item>(&line).unwrap(), item);
        assert!(!serde_json::to_string(&Item::user("hi")).unwrap().contains("source"));
        // A brief from a newer service with fields this build does not know.
        let brief: Message = serde_json::from_str(r#"{"kind":"brief","brief":{"id":2,"title":"t","state":"working","mood":"busy"}}"#).unwrap();
        let Message::Brief { brief } = brief else { panic!() };
        assert_eq!((brief.id, brief.state, brief.plan.len()), (2, State::Working, 0));
    }

    #[test]
    fn a_reclaim_only_looks_unless_told_to_remove() {
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"reclaim"}"#).unwrap(), Request::Reclaim { dry_run: true, ids: Vec::new() }, "a bare ask removes nothing");
        let remove = Request::Reclaim { dry_run: false, ids: vec!["target:/r/.nova/worktrees/s1/target".into()] };
        assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&remove).unwrap()).unwrap(), remove);
        let m = Message::Reclaimed { report: Box::default() };
        assert_eq!(serde_json::from_str::<Message>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    }

    #[test]
    fn a_delete_names_its_session_and_is_answered_with_what_went() {
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"delete","id":7}"#).unwrap(), Request::Delete { id: 7 });
        let m = Message::Deleted { report: Box::new(crate::erase::Erased { id: 7, title: "Логи".into(), ..Default::default() }) };
        let line = serde_json::to_string(&m).unwrap();
        assert!(line.starts_with(r#"{"kind":"deleted""#), "{line}");
        assert_eq!(serde_json::from_str::<Message>(&line).unwrap(), m);
    }

    #[test]
    fn worktrees_and_history_are_new_requests_old_builds_answer_or_read_past() {
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"isolate","id":3}"#).unwrap(), Request::Isolate { id: 3, base: Base::Head }, "the base defaults to where the folder is");
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"isolate","id":3,"base":"tomorrow"}"#).unwrap(), Request::Isolate { id: 3, base: Base::Head }, "a base a newer window knows");
        let moved = Request::Relocate { id: 4, cwd: "/home/u".into(), remake: false };
        assert_eq!(serde_json::to_string(&moved).unwrap(), r#"{"op":"relocate","id":4,"cwd":"/home/u"}"#, "remake only when asked");
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"relocate","id":4,"cwd":"/w","remake":true}"#).unwrap(), Request::Relocate { id: 4, cwd: "/w".into(), remake: true });
        for req in [Request::Isolate { id: 1, base: Base::Remote }, Request::Resume { id: 2, session: "abc".into(), title: "Вход".into(), read_only: false }, Request::History, Request::RemoveWorktree { path: "/r/.nova/worktrees/s1".into() }, Request::Finished { project: "p1".into() }, Request::FinishedTasks { id: 4 }, Request::CloseDone { id: 5, check_only: true }] {
            assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&req).unwrap()).unwrap(), req);
        }
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"resume","id":2,"session":"abc"}"#).unwrap(), Request::Resume { id: 2, session: "abc".into(), title: String::new(), read_only: false });
        let past = crate::history::Past { provider: Provider::CLAUDE, id: "abc".into(), cwd: "/p".into(), title: "t".into(), started: 1, updated: 2, branch: None, origin: crate::history::Origin::Terminal, named: false, filed: None, gone: false };
        for m in [Message::History { sessions: vec![past] }, Message::Kept { path: "/r/.nova/worktrees/s1".into(), branch: "nova/s1".into(), why: "2 файла изменены".into() }] {
            let line = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<Message>(&line).unwrap(), m);
        }
        assert_eq!(serde_json::from_str::<Message>(r#"{"kind":"kept","path":"/x","branch":"b","why":"","later":1}"#).unwrap(), Message::Kept { path: "/x".into(), branch: "b".into(), why: String::new() });
    }

    #[test]
    fn the_dispatchers_way_back_from_the_archive_reads_old_and_new() {
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"reopen","id":7}"#).unwrap(), Request::reopen(7), "the window's, as before");
        assert_eq!(serde_json::to_string(&Request::reopen(7)).unwrap(), r#"{"op":"reopen","id":7}"#, "an older service reads it");
        let tree = crate::worktree::TreeBack { path: "/r/.nova/worktrees/s7".into(), branch: "nova/s7".into(), how: crate::worktree::Back::FromBranch };
        for m in [
            Message::Reopened { id: 7, tree: Some(tree) },
            Message::Reopened { id: 7, tree: None },
            Message::Archive { sessions: vec![], closed_at: vec![ClosedAt { id: 7, at: 1_794_399_500_000 }] },
        ] {
            let line = serde_json::to_string(&m).unwrap();
            assert_eq!(serde_json::from_str::<Message>(&line).unwrap(), m, "{line}");
        }
        let older = serde_json::from_str::<Message>(r#"{"kind":"archive","sessions":[]}"#).unwrap();
        assert_eq!(older, Message::Archive { sessions: vec![], closed_at: vec![] }, "an older service's archive: no dates");
    }

    #[test]
    fn projects_are_new_requests_and_fields_old_builds_read_past() {
        // An older window reads a project's session as any, and names no project.
        let line = r#"{"id":1,"provider":"codex","cwd":"/p","state":"idle","role":"dispatcher","project":"p1"}"#;
        let info: SessionInfo = serde_json::from_str(line).unwrap();
        assert_eq!(info.project.as_deref(), Some("p1"));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&serde_json::to_string(&info).unwrap()).unwrap()["project"], "p1");
        let plain: SessionInfo = serde_json::from_str(r#"{"id":1,"provider":"claude","cwd":"/p","state":"idle"}"#).unwrap();
        assert!(plain.project.is_none() && !serde_json::to_string(&plain).unwrap().contains("project"));
        // A dispatcher of the system reads the same to an older service.
        let system = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Ask), project: None };
        assert_eq!(serde_json::to_string(&system).unwrap(), r#"{"op":"dispatcher","autonomy":"ask"}"#);
        let of = Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some("p1".into()) };
        assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&of).unwrap()).unwrap(), of);
        // The project requests and replies.
        let project = Project { id: String::new(), name: "Веб".into(), folders: vec!["/home/u/web".into()], ..Project::default() };
        for req in [Request::Projects, Request::SaveProject { project: Box::new(project.clone()) }, Request::DeleteProject { id: "p1".into() }, Request::JoinProject { id: 3, project: "p1".into() }] {
            assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&req).unwrap()).unwrap(), req);
        }
        assert_eq!(serde_json::to_string(&Request::Projects).unwrap(), r#"{"op":"projects"}"#);
        // Phone access, asked by Настройки → Телефон.
        assert_eq!(serde_json::to_string(&Request::PhoneAccess).unwrap(), r#"{"op":"phone_access"}"#);
        let access = Message::PhoneAccess { access: crate::phone_access::Access::Declined };
        assert_eq!(serde_json::to_string(&access).unwrap(), r#"{"kind":"phone_access","access":{"state":"declined"}}"#);
        assert_eq!(serde_json::from_str::<Message>(&serde_json::to_string(&access).unwrap()).unwrap(), access);
        let reply = Message::Projects { projects: vec![project.clone()] };
        assert_eq!(serde_json::from_str::<Message>(&serde_json::to_string(&reply).unwrap()).unwrap(), reply);
        let kept = Message::Project { project: Box::new(project) };
        assert_eq!(serde_json::from_str::<Message>(&serde_json::to_string(&kept).unwrap()).unwrap(), kept);
    }

    #[test]
    fn modes_jobs_and_rewinds_read_in_old_and_new_builds() {
        // The old two levels read as they did, every new mode round-trips,
        // a mode from a newer build asks.
        for (line, mode) in [("ask", Autonomy::Ask), ("auto", Autonomy::Auto), ("accept_edits", Autonomy::AcceptEdits), ("plan", Autonomy::Plan), ("reviewed", Autonomy::Reviewed), ("yolo", Autonomy::Ask)] {
            assert_eq!(serde_json::from_str::<Autonomy>(&format!("\"{line}\"")).unwrap(), mode, "{line}");
        }
        for mode in Autonomy::ALL {
            assert_eq!(serde_json::from_str::<Autonomy>(&serde_json::to_string(&mode).unwrap()).unwrap(), mode);
        }
        assert_eq!(serde_json::to_string(&Autonomy::Auto).unwrap(), "\"auto\"", "an older build reads bypass as it always did");
        let info: SessionInfo = serde_json::from_str(r#"{"id":1,"provider":"claude","cwd":"/p","state":"idle","autonomy":"accept_edits"}"#).unwrap();
        assert_eq!(info.autonomy, Autonomy::AcceptEdits);
        for req in [Request::StopJob { id: 2, job: "id_demo0012".into() }, Request::Rewind { id: 2, checkpoint: "git:abc".into(), dry: true }] {
            assert_eq!(serde_json::from_str::<Request>(&serde_json::to_string(&req).unwrap()).unwrap(), req);
        }
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"rewind","id":2,"checkpoint":"c"}"#).unwrap(), Request::Rewind { id: 2, checkpoint: "c".into(), dry: false });
        let freer = |a: Autonomy, b: Autonomy| a.freedom() > b.freedom();
        assert!(freer(Autonomy::Auto, Autonomy::Reviewed) && freer(Autonomy::AcceptEdits, Autonomy::Ask) && freer(Autonomy::Ask, Autonomy::Plan));
    }
}
