// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Semantic values of the application documents. All security domains are distinct typed payloads.
use super::Id;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Binding { pub computer: Id, pub device: Id, pub epoch: Id }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    /// Digest of the signed declaration whose working keys this exchange runs under.
    pub binding: Binding, pub declaration: Id, pub grant: u64, pub attempt: Id, pub channel: Id, pub boot: Id,
    pub client_nonce: Id, pub server_nonce: Id, pub challenge: Id, pub deadline: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target { pub project: String, pub session: u64, pub incarnation: Id }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page { pub limit: u16, pub cursor: Option<Vec<u8>> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    Overview { page: Page }, Tasks { project: String, page: Page }, Questions { project: String, page: Page },
    Entries { target: Target, after: u64, page: Page }, Watch { target: Target, after: u64, budget: u32 },
    Say { target: Target, message: [u8;16], text: String }, // Text only; files go through `Media` (tag 16).
    /// M1 media domain (new tag; text operations keep their bytes).
    Media(super::media::MediaIntent),
    /// Revision 2 read (new tag 17): the sessions of one granted project the device may address, with incarnations.
    Targets { project: String },
    /// Profile «Decisions» (tags 18, 19): the pending cards of a project, and the exact answer to one of them.
    Decisions { project: String, page: Page },
    Decide { target: Target, card: Id, answer: super::Answer, message: [u8;16] },
    /// Voice (tag 20, plan R8): claim the talk lease of a session; after admission the connection carries
    /// `voice::Up`/`voice::Down` frames until it ends.
    Talk { target: Target },
    /// The Dispatcher's permission mode (tags 21, 22, docs/phone/b2-manage.md): what it is and what its CLI offers.
    Mode { target: Target },
    /// Switch the Dispatcher of `target` from `from` to `to`: a stale `from` is a `Conflict`. Proven by the request key, as
    /// the desktop switches it with one click; an owner still takes the `Payload::ActionProof` of contract 052103264.
    SetMode { target: Target, from: super::Mode, to: super::Mode, message: [u8;16] },
    /// Task actions (tags 23–29): the tasks of a project with their snooze, as a paged read.
    TaskList { project: String, page: Page },
    /// The archived tasks of a project, the latest first (at most 100).
    Archived { project: String },
    /// Archive the task `target` with everything under it; a tree at work only `with_work`, else `ResultBody::AtWork`
    /// and nothing is archived. Proven by the request key; an owner still takes the `Payload::ActionProof` of 052103264.
    Archive { target: Target, message: [u8;16], with_work: bool },
    /// Bring the archived task `target` (as `Archived` names it) back, asleep.
    Restore { target: Target, message: [u8;16] },
    /// Put the task off until `until` (Unix ms); `None` brings it back now.
    Snooze { target: Target, message: [u8;16], until: Option<u64> },
    /// Stop the task's running turn.
    Stop { target: Target, message: [u8;16] },
    /// Call the task `title` from now on.
    Rename { target: Target, message: [u8;16], title: String },
    /// Activity (tags 30–32, docs/phone/b2-activity.md): the entries of `Entries` with what the window shows besides the
    /// words — steps, questions where they were asked and how they ended, the service's notes — as a paged read.
    Activity { target: Target, after: u64, page: Page },
    /// The stream of `Watch` with the same activity.
    WatchActivity { target: Target, after: u64, budget: u32 },
    /// The cards of `Decisions`, each with when it was asked.
    DecisionsAt { project: String, page: Page },
    /// The voice of a chat (tag 33, docs/phone/b2-companion.md): the companion session of the task `target`, made now if
    /// it has none, which `Talk` then takes to talk about that task alone, as the desktop's window does in a chat.
    Companion { target: Target },
    /// The computer's voices (tag 34, docs/phone/b2-voices.md): the voice its talk speaks with now and the voices of its
    /// provider, for the phone to offer another one for what it speaks itself. Of the computer, not of a project.
    Voices,
}
/// One addressable session as the owner names it: the full target and whether it is the project's dispatcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addressed { pub target: Target, pub dispatcher: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind { Overview, Tasks, Questions, Entries, Decisions, TaskList, Activity, DecisionsAt }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope { Projects, Project(String), Session(Target) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor { pub operation: ReadKind, pub scope: Scope, pub snapshot: Id, pub selection: Id, pub next: u32, pub expires: u64 }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageInfo { pub snapshot: Id, pub next: Option<Vec<u8>>, pub complete: bool }
#[derive(Clone, Debug, PartialEq)]
pub enum ResultBody {
    Overview { projects: Vec<crate::Project>, page: PageInfo },
    Tasks { project: String, tasks: Vec<crate::Task>, page: PageInfo },
    Questions { project: String, questions: Vec<crate::Question>, page: PageInfo },
    Entries { target: Target, entries: Vec<crate::Entry>, last_seq: u64, page: PageInfo },
    Error(crate::ErrorCode),
    /// M1 media answers (new tag).
    Media(super::media::MediaBody),
    /// Answer of `Intent::Targets` (new tag 17): ordered by session, every target in `project`.
    Targets { project: String, targets: Vec<Addressed> },
    /// Answer of `Intent::Decisions` (tag 18): ordered by session, then item.
    Decisions { project: String, cards: Vec<super::Card>, page: PageInfo },
    /// Answer of `Intent::Mode` (tag 21): the mode in force and the modes the session's CLI offers, in the desktop menu's order.
    Mode { target: Target, mode: super::Mode, offered: Vec<super::Mode> },
    /// Answer of `Intent::TaskList` (tag 23): ordered by task.
    TaskList { project: String, tasks: Vec<super::TaskRow>, page: PageInfo },
    /// Answer of `Intent::Archived` (tag 24): the latest archived first, then by session.
    Archived { project: String, tasks: Vec<super::ArchivedTask> },
    /// Answer of `Intent::Archive` without `with_work` when its tree works (tag 25): nothing was archived; in the tree of
    /// `going` sessions (the task included) these work. Asked again `with_work`, it archives them too.
    AtWork { target: Target, going: u32, working: Vec<super::Working> },
    /// Answer of `Intent::Activity` (tag 30): the layout of `Entries`, whose entries may be activity.
    Activity { target: Target, entries: Vec<crate::Entry>, last_seq: u64, page: PageInfo },
    /// Answer of `Intent::DecisionsAt` (tag 32): the cards of `Decisions`, in its order, each with when it was asked.
    DecisionsAt { project: String, cards: Vec<super::Dated>, page: PageInfo },
    /// Answer of `Intent::Companion` (tag 33): the task asked about and its voice, a target of the same project with its
    /// own incarnation, as `Targets` names a session (it is in no list: only this answer names it).
    Companion { of: Target, companion: Target },
    /// Answer of `Intent::Voices` (tag 34): the voice in force and the provider's voices in its order; `complete` is
    /// false when the provider has more than an answer holds (`MAX_VOICES`).
    Voices { spoken: super::Spoken, voices: Vec<super::VoiceRow>, complete: bool },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome { Accepted, Uncertain, Conflict }
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent { Ack { last_seq: u64, boundary: Option<crate::Entry> }, Entry(crate::Entry), Gap, Revoked }
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    pub proof: Id, pub subscription: Id, pub sequence: u64, pub previous: Id, pub cutoff: u64, pub event: StreamEvent,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Intent(Intent), Challenge { intent: Id }, Proof { challenge: Id }, Result { proof: Id, body: ResultBody },
    Receipt { proof: Id, delivery: Id, outcome: Outcome }, Cursor(Cursor), Stream(Stream),
    /// The proof of a `Decide` intent, under the decision key only: the challenge, the card and the answer's digest.
    DecisionProof { challenge: Id, card: Id, answer: Id },
    /// The proof of an approved intent (`SetMode`, `Archive`: [`Intent::approved`]), under the decision key only: the
    /// challenge and the intent's [`Intent::action`] digest (tag 9). What phones of contract 052103264 send; an owner
    /// still takes it, and also the request key's `Proof` this client sends now (docs/phone/b2-manage.md §3).
    ActionProof { challenge: Id, action: Id },
}
impl Payload {
    /// The one role whose key may sign this purpose.
    pub fn role(&self) -> Role {
        match self {
            Self::Intent(_) | Self::Proof { .. } => Role::Device,
            Self::DecisionProof { .. } | Self::ActionProof { .. } => Role::Decision,
            _ => Role::Owner,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Document { pub context: Context, pub payload: Payload }
use super::Algorithm;
use super::Role;
#[derive(Clone, Debug, PartialEq)]
pub struct Signed { pub algorithm: Algorithm, pub key: Id, pub document: Document, pub signature: Vec<u8> }
impl Intent {
    pub fn target(&self) -> Option<&Target> {
        match self {
            Self::Entries { target, .. } | Self::Watch { target, .. } | Self::Say { target, .. } | Self::Decide { target, .. }
            | Self::Activity { target, .. } | Self::WatchActivity { target, .. }
            | Self::Talk { target } | Self::Mode { target } | Self::Companion { target } | Self::SetMode { target, .. } | Self::Archive { target, .. }
            | Self::Restore { target, .. } | Self::Snooze { target, .. } | Self::Stop { target, .. } | Self::Rename { target, .. } => Some(target),
            Self::Media(m) => Some(m.target()), _ => None }
    }
    pub fn project(&self) -> Option<&str> {
        match self { Self::Tasks { project, .. } | Self::Questions { project, .. } | Self::Targets { project }
            | Self::Decisions { project, .. } | Self::TaskList { project, .. } | Self::Archived { project }
            | Self::DecisionsAt { project, .. } => Some(project),
            _ => self.target().map(|t| t.project.as_str()) }
    }
    pub fn scope(&self) -> Scope {
        self.target().map(|t| Scope::Session(t.clone())).unwrap_or_else(|| self.project().map(|p| Scope::Project(p.into())).unwrap_or(Scope::Projects))
    }
    /// The delivery id of an intent that acts once (text Say, media SayWith, Decide, SetMode and the task actions): they
    /// share one dedup namespace.
    pub fn message(&self) -> Option<[u8;16]> { match self {
        Self::Say { message, .. } | Self::Decide { message, .. } | Self::Media(super::media::MediaIntent::SayWith { message, .. })
        | Self::SetMode { message, .. } | Self::Archive { message, .. } | Self::Restore { message, .. } | Self::Snooze { message, .. }
        | Self::Stop { message, .. } | Self::Rename { message, .. } => Some(*message),
        _ => None } }
    /// Whether an owner also takes the decision key's proof over the intent itself (`Payload::ActionProof`) for this
    /// intent: a mode switch and an archive, which phones of contract 052103264 prove so. The client proves them by the
    /// request key (docs/phone/b2-manage.md §3). `Decide` has its own proof.
    pub fn approved(&self) -> bool { matches!(self, Self::SetMode { .. } | Self::Archive { .. }) }
}
