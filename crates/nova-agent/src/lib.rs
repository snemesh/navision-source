// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! System Brain's link to the agents: runs the user's own agent CLI (Claude
//! Code, Codex, …), on the subscription the user signed in to with that
//! CLI, and turns every wire protocol into one stream of [`Event`]s.
//!
//! Each CLI is an adapter ([`providers::CliAdapter`]) behind an open id
//! ([`Provider`]): how it starts, signs in, which models it offers. The
//! window only sees events: it draws text, tool cards and permission
//! requests the same way whichever agent works underneath. Each protocol is
//! a state machine ([`Protocol`]): lines from the CLI in, events and lines
//! to write back out, so it is tested on recorded sessions without running
//! anything. [`Session`] runs the CLI and feeds it from a thread of its own.
//!
//! Sessions normally live in the `nova-agentd` service, so they outlive the
//! window and NovaOS restarts; [`wire`] is its protocol and [`client`] the
//! way to talk to it. A session may run on the user's own model server
//! instead of the subscription ([`Endpoint`], kept as [`profiles`]). See
//! `docs/SYSTEM-BRAIN.md`.

mod brief;
pub mod accounts;
pub mod archive_ask;
pub mod asks;
pub mod decisions;
pub mod at_work;
pub mod cards;
pub mod autopilot;
pub mod aside;
pub mod board;
pub mod client;
pub mod compact;
pub mod desk;
pub mod detect;
pub mod dispatcher_settings;
pub mod dropped;
mod diff;
pub mod drain;
mod endpoint;
mod event;
pub mod finished;
pub mod gone;
pub mod follow;
pub mod notice;
pub mod observe;
pub mod scribe;
pub mod github;
pub mod guard;
pub mod handoff;
pub mod history;
pub mod inner;
pub mod known;
pub mod ledger;
mod lenient;
mod limited;
pub mod listed;
pub mod local;
pub mod model_prefs;
pub mod profiles;
pub mod phone_access;
mod picture;
pub mod probe;
pub mod effort;
pub mod consent;
pub mod addressed;
pub mod aloud;
pub mod outward;
pub mod elicit;
pub mod erase;
pub mod excerpt;
pub mod projects;
pub mod project_summary;
pub mod providers;
pub mod publish;
pub mod question;
pub mod quick;
pub mod reclaim;
pub mod remote;
pub mod renew;
/// One POSIX shell word; shared by launchers that already depend on the agent protocol.
pub use remote::quote as shell_quote;
pub mod repeat;
pub mod reaction;
pub mod rewind;
pub mod role_agents;
pub mod roles;
pub mod routines;
pub mod telegram;
pub mod tell;
pub mod run;
pub mod said;
pub mod skills;
pub mod soul;
pub mod step;
pub mod summary;
mod session;
pub mod shot;
pub mod taste;
pub mod tool_catalog;
pub mod tool_failure;
pub mod tree;
pub mod usage;
pub mod user_desk;
pub mod window;
pub mod trigger;
mod unknown;
pub mod watch;
pub mod whom;
pub mod wire;
pub mod work;
pub mod words;
pub mod worktree;

pub use brief::{cut, Brief, Waiting, ANSWER_TEXT, BRIEF_SHOTS, BRIEF_TEXT};
pub use diff::{ChangeKind, DiffLine, FileDiff, DIFF_LIMIT};
pub use endpoint::{ApiKind, Endpoint, Env, Secret};
pub use providers::{acp::AcpProtocol, claude::ClaudeProtocol, codex::CodexProtocol, CliAdapter, Provider};
pub use event::{Approval, CliCommand, Context, Decision, Event, Installed, McpAction, Job, JobKind, JobState, Limits, McpServer, McpState, PlanItem, PlanStatus, Progress, Rewound, Subagent, Tool, PAUSE_MICROPHONE, PLAN_TOOL, QUESTION_TOOL, SUBAGENT_TOOL};
pub use picture::{sniff, sniff_file, Picture, PICTURE_TYPES};
pub use session::{Session, Waker};

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How freely the agent acts before asking: its permission mode. Each
/// adapter maps it to its CLI's own ([`providers::CliAdapter::modes`]).
/// The first two are the old two levels and read as they always did: a
/// window or service of an older build knows only them (a newer mode
/// fails to read there; a mode this build does not know reads as `Ask`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Autonomy {
    /// Ask before every change and every command that is not read-only
    /// (Claude's `default`, Codex's `untrusted`).
    #[default]
    Ask,
    /// Act alone, asking nothing (Claude's `bypassPermissions`, Codex with
    /// no approvals and no sandbox of its own). The cage bounds it, and root
    /// still goes through the broker's dialog. «Без вопросов».
    Auto,
    /// Edits of files go ahead, commands still ask (Claude's `acceptEdits`,
    /// Codex's `on-request` in its workspace sandbox).
    AcceptEdits,
    /// The agent only looks and plans, then hands its plan over for
    /// approval ([`event::PLAN_TOOL`]); Codex gets a read-only sandbox (in the cage,
    /// where it cannot start, every command but a known read asks).
    Plan,
    /// A model reviews each action instead of the user (Claude's `auto`
    /// classifier, Codex's `auto_review`). «Авто».
    Reviewed,
}

/// Read by hand: a mode this build does not know asks (serde's `other`
/// may only be the last variant, and `Ask` must stay first, the default).
impl<'de> Deserialize<'de> for Autonomy {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = std::borrow::Cow::<str>::deserialize(d)?;
        Ok(match &*name {
            "auto" => Autonomy::Auto,
            "accept_edits" => Autonomy::AcceptEdits,
            "plan" => Autonomy::Plan,
            "reviewed" => Autonomy::Reviewed,
            _ => Autonomy::Ask,
        })
    }
}

impl Autonomy {
    /// Every mode, in the menu's order.
    pub const ALL: [Autonomy; 5] = [Autonomy::Ask, Autonomy::AcceptEdits, Autonomy::Plan, Autonomy::Reviewed, Autonomy::Auto];

    /// Claude Code's order, the one the chat's mode chip lists them in (and the phone, which offers what the
    /// window offers): the model reviewing, asking, edits accepted, plan, asking nothing.
    pub const MENU: [Autonomy; 5] = [Autonomy::Reviewed, Autonomy::Ask, Autonomy::AcceptEdits, Autonomy::Plan, Autonomy::Auto];

    /// How freely it lets the agent act, for comparing modes: planning
    /// changes nothing, asking changes only what the user allows, edits
    /// alone go ahead, a model allows the rest, nothing is asked.
    pub fn freedom(self) -> u8 {
        match self {
            Autonomy::Plan => 0,
            Autonomy::Ask => 1,
            Autonomy::AcceptEdits => 2,
            Autonomy::Reviewed => 3,
            Autonomy::Auto => 4,
        }
    }
}

/// What the user asks of a running agent beyond a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Work in this permission mode from now on.
    Mode(Autonomy),
    /// Stop the job of this id ([`Event::Job`]).
    StopJob(String),
    /// Put the files back as they were at checkpoint `checkpoint`
    /// ([`Event::Checkpoint`]); `dry`: only say which would change.
    Rewind { checkpoint: String, dry: bool },
    /// Do `action` with MCP server `server` (as the CLI names it) now;
    /// the outcome comes as an [`Event::McpDone`].
    Mcp { server: String, action: McpAction },
}

#[derive(Debug, Clone)]
pub struct Config {
    pub provider: Provider,
    /// Folder the agent works in.
    pub cwd: PathBuf,
    /// `None` keeps the CLI's own default.
    pub model: Option<String>,
    /// How hard the model thinks: an id of [`effort`] the CLI takes
    /// (`--effort` of Claude Code, `effort` of each Codex turn); `None`
    /// keeps the CLI's own.
    pub effort: Option<String>,
    pub autonomy: Autonomy,
    /// `session` of an earlier [`Event::Started`], to continue that conversation.
    pub resume: Option<String>,
    /// CLI to run; `None` looks it up ([`detect::find`]).
    pub program: Option<PathBuf>,
    /// MCP servers given to the agent besides its own: (name, program).
    pub mcp: Vec<(String, PathBuf)>,
    /// Tools the agent may use without asking (read-only ones), by the MCP
    /// server and tool name: (`nova`, `windows`).
    pub allowed: Vec<(String, String)>,
    /// Added to the agent's own instructions.
    pub instructions: Option<String>,
    /// The Dispatcher's manner the user chose («Настройка души», [`soul::words`]), apart from
    /// `instructions`: whoever writes the Dispatcher's rules puts it among them and leaves the
    /// rules' own style out, so that style has one source. `None`: none, the rules' plain manner.
    pub manner: Option<String>,
    /// The Dispatcher's: the person's edits of its built-in text («Встроенные», [`dispatcher_settings::built_in`]),
    /// laid over it by whoever writes that text; empty: the build's own text.
    pub built_in: dispatcher_settings::built_in::Wording,
    /// With [`Config::resume`] in a CLI that keeps its thread's first instructions: what the service keeps of what
    /// that thread was last told ([`renew`]). The adapter tells the thread what changed since, once, and says
    /// [`Event::Instructed`] when the thread has them; `None`: no record (a thread begun before it: told whole).
    pub held: Option<renew::Held>,
    /// Extra environment of the CLI.
    pub env: Vec<(String, String)>,
    /// Environment of one MCP server alone, never of the CLI: (server,
    /// key, value). What only that server reads ([`tool_catalog::VAR`])
    /// stays out of everything else the agent starts.
    pub mcp_env: Vec<(String, String, String)>,
    /// Set by [`Session::prepare`]: the CLI's own files were set for this
    /// config, and [`Session::start`] does not do it again. Whoever changes
    /// the config after that prepares it again.
    pub prepared: bool,
    /// A command line put before the CLI's own: its sandbox (`bwrap … --`,
    /// `nova_cage`). Empty: the CLI runs as it is.
    pub wrap: Vec<std::ffi::OsString>,
    /// The agent only looks and answers: it changes nothing and runs no
    /// commands (a picture to describe). Codex gets a read-only sandbox
    /// and never asks; Claude has no tools that write or run.
    pub read_only: bool,
    /// The user's own model server instead of the subscription (an LLM
    /// profile). Its key goes to the CLI's environment only.
    pub endpoint: Option<Endpoint>,
    /// The model and effort of the subagents the agent starts inside its
    /// own CLI (a project's subtasks), where the CLI takes them; `None`:
    /// the CLI's own (the agent's model).
    pub subagent_model: Option<String>,
    pub subagent_effort: Option<String>,
    /// A question on the side («/btw»): the conversation of `resume` is
    /// copied, not continued, nothing of it is saved, and the agent has no
    /// tools — only CLIs that [`fork`](providers::CliAdapter::forks) take it.
    pub aside: bool,
    /// A subscription of its own ([`accounts`]): the CLI keeps its
    /// settings and login in that subscription's folder; `None`: the
    /// user's own login.
    pub account: Option<u32>,
    /// The schemas of the MCP servers supplied by NovaOS must be in the
    /// first prompt, as the dispatcher's tools need their exact fields (#830).
    /// The CLI may still discover the user's own connectors on demand.
    pub tools_up_front: bool,
    /// Show the session in its CLI maker's own apps too ([`publish`]):
    /// Claude Code's Remote Control. `None`: NovaOS alone shows it.
    pub publish: Option<publish::Publish>,
    /// Skills the agent sees besides those its CLI finds by itself
    /// ([`skills::Skills`]); each adapter gives them as its CLI loads them.
    pub skills: skills::Skills,
    /// The window the agent works in, for its CLI's own compaction
    /// ([`window::Told`]); `None`: the CLI's own.
    pub context: Option<window::Told>,
}

impl Config {
    pub fn new(provider: Provider, cwd: impl Into<PathBuf>) -> Self {
        Self {
            provider,
            cwd: cwd.into(),
            model: None,
            effort: None,
            autonomy: Autonomy::default(),
            resume: None,
            program: None,
            mcp: Vec::new(),
            allowed: Vec::new(),
            instructions: None,
            manner: None,
            built_in: Default::default(),
            held: None,
            env: Vec::new(),
            mcp_env: Vec::new(),
            prepared: false,
            wrap: Vec::new(),
            read_only: false,
            endpoint: None,
            subagent_model: None,
            subagent_effort: None,
            aside: false,
            tools_up_front: false,
            account: None,
            publish: None,
            skills: skills::Skills::default(),
            context: None,
        }
    }

    /// The model to ask for: the session's own, else its profile's.
    pub fn model(&self) -> Option<&str> {
        match &self.endpoint { Some(e) => e.model.as_deref(), None => self.model.as_deref() }
    }

    /// The environment MCP server `server` is given besides what it
    /// inherits: [`Config::env`], then its own [`Config::mcp_env`].
    pub fn mcp_env_of<'a>(&'a self, server: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        let own = self.mcp_env.iter().filter(move |(s, _, _)| s == server).map(|(_, k, v)| (k.as_str(), v.as_str()));
        self.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).chain(own)
    }

    /// The endpoint, when it is one `provider`'s CLI speaks to.
    pub fn endpoint_for(&self, provider: Provider) -> Option<&Endpoint> {
        let api = provider.adapter().and_then(|a| a.api());
        self.endpoint.as_ref().filter(|e| Some(e.kind) == api)
    }
}

/// One CLI's wire protocol: lines in, events and replies out. Lines carry
/// no newline.
pub trait Protocol: Send {
    /// Lines to write as soon as the CLI starts.
    fn hello(&mut self) -> Vec<String>;
    /// A line the CLI wrote.
    fn read(&mut self, line: &str) -> Step;
    /// A user message.
    fn say(&mut self, text: &str) -> Vec<String>;
    /// A user message with pictures; an agent that cannot see them gets
    /// the text alone.
    fn say_with(&mut self, text: &str, pictures: &[Picture]) -> Vec<String> {
        let _ = pictures;
        self.say(text)
    }
    /// The user's answer to [`Event::Approval`] `id`; nothing if it is not pending.
    fn answer(&mut self, id: &str, decision: Decision) -> Vec<String>;
    /// The user's answers to a question with options ([`question`]) that
    /// came as [`Event::Approval`] `id`, one per question. A CLI that cannot
    /// take them back as its answer is refused, so it goes on without them.
    fn reply(&mut self, id: &str, answers: &[String]) -> Vec<String> {
        let _ = answers;
        self.answer(id, Decision::Deny)
    }
    /// A user message into the running turn ([`follow`]): the lines that
    /// steer it; `None`: this CLI cannot now (no turn runs, or it never
    /// can), and the message waits for the turn's end.
    fn steer(&mut self, text: &str, pictures: &[Picture]) -> Option<Vec<String>> {
        let _ = (text, pictures);
        None
    }
    /// A note of the service's into the running turn (what the quick voice
    /// already said aloud, [`crate::quick`]): the lines that put it there;
    /// `None`: this CLI cannot now. Unlike [`Protocol::steer`] it never
    /// becomes a turn of its own: refused or late, it is dropped, so the
    /// agent never answers it apart.
    fn note(&mut self, text: &str) -> Option<Vec<String>> {
        let _ = text;
        None
    }
    /// Stop the running turn: the lines that stop it, and the turns that
    /// end at once — messages still waiting for a session that is not
    /// open end as turns the user stopped and are never sent
    /// (`providers/opening.rs`).
    fn interrupt(&mut self) -> Step;
    /// Lines that do `control` in the running CLI; `None`: this CLI cannot
    /// do it while it runs (a new mode then waits for its next start).
    fn control(&mut self, control: &Control) -> Option<Vec<String>> {
        let _ = control;
        None
    }
    /// Whether the CLI keeps checkpoints of the files itself (they arrive
    /// as [`Event::Checkpoint`]); otherwise the session takes its own
    /// ([`rewind`]).
    fn checkpoints(&self) -> bool {
        false
    }
    /// Whether a line the CLI wrote to stderr is no error of its own (a
    /// warning it prints at every start): left out of the error shown when
    /// the CLI fails.
    fn noise(&self, line: &str) -> bool {
        let _ = line;
        false
    }
}

/// What one line from the CLI led to.
#[derive(Debug, Default)]
pub struct Step {
    pub events: Vec<Event>,
    /// Lines to write back to the CLI right away.
    pub replies: Vec<String>,
}
