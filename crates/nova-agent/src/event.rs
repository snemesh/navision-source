// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user sees of an agent, whichever CLI runs it.

use crate::{Autonomy, FileDiff};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One thing that happened in a session. Ids (`id`) tie the pieces of one
/// message or one tool call together; they are the agent's own ids.
// serde: closed — journal entries only: the client skips an entry it cannot read whole (`client::read_line`)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    /// The session is ready. `session` resumes it later.
    Started { session: String, model: String, cwd: String },
    /// The agent took a message and began working on it.
    TurnStarted,
    /// A piece of the agent's answer.
    Text { id: String, delta: String },
    /// The agent is thinking; `delta` is empty when the agent hides its thoughts.
    Thinking { id: String, delta: String },
    ToolStarted { id: String, tool: Tool },
    /// Output of a running tool, as it comes.
    ToolOutput { id: String, delta: String },
    ToolFinished { id: String, ok: bool, output: String },
    /// The agent waits for the user's permission; answer with `Session::answer`.
    Approval(Approval),
    /// How much of the subscription's current window is used.
    Limits(Limits),
    /// The agent finished the turn; `error` says why it stopped early.
    /// Not ok and no error: the user stopped it ([`Event::is_stop`]).
    TurnFinished { ok: bool, error: Option<String> },
    /// Something went wrong that the agent reported or we could not read.
    Error(String),
    /// The CLI has exited.
    Exited { code: Option<i32> },
    /// The agent's plan for the work, whole each time: the latest replaces
    /// the earlier ones (Claude's TodoWrite and tasks, Codex's plan). A
    /// window of an older build skips the entry as one it cannot read
    /// (`client`), as it will any event added after this one.
    Plan { items: Vec<PlanItem> },
    /// Something a subagent did: `event` happened inside the subagent that
    /// the call `parent` started (a [`Tool::subagent`] call). A wrapper, not
    /// a field of every event, so a window of an older build skips a
    /// subagent's steps instead of drawing them as the agent's own, and
    /// every `Item::Agent { event }` match reads on unchanged.
    Sub { parent: String, event: Box<Event> },
    /// A job of the session that runs on its own (a command sent to the
    /// background, a subagent): whole each time, the latest of an id
    /// replaces the earlier ones.
    Job(Job),
    /// The permission mode the agent works in now: the user switched it,
    /// or the agent left plan mode when its plan was accepted.
    Mode { mode: Autonomy },
    /// A point the session's files can go back to: their state just before
    /// the user's message journaled before this ([`crate::rewind`]). `id`
    /// is opaque: pass it back as it is.
    Checkpoint { id: String },
    /// What going back to a checkpoint changes (`dry`) or changed.
    Rewound(Rewound),
    /// How full the agent's context is after its turn: what its last step
    /// read, out of its model's window. Past the window the CLI sums the
    /// conversation up itself; `/compact` does it now.
    Context(Context),
    /// The CLI summed the conversation up (`/compact`, or by itself near
    /// the window's end): what the agent knows of it is now the summary.
    /// The next turn's [`Event::Context`] says how much that freed: the
    /// system prompt and tools stay, so a short chat frees little.
    Compacted,
    /// The MCP servers the CLI connected at its start, and how each went:
    /// whole each time, told again when what it says changes.
    Mcp { servers: Vec<McpServer> },
    /// The turn is stopped by the subscription's limit: told just before
    /// its [`Event::TurnFinished`]. `resets_at`: unix time (seconds) when
    /// the limit starts over, when the CLI said; the service may go on by
    /// itself then (`nova-agentd`'s `resume`). Not from the user's own
    /// server: it has no subscription ([`crate::limited`]).
    Limited { resets_at: Option<i64> },
    /// The CLI has no conversation `session` to resume (its transcript is
    /// gone, or was never written) and ends without a turn: told instead of
    /// that turn's failure. The service goes on in a new session with the
    /// chat's journal (`nova-agentd`'s `lost`); it never journals this.
    Lost { session: String },
    /// What an earlier [`Event::Error`] told of is over: the service says
    /// so when the disk takes the chat's journal again after refusing it
    /// (#1111). `mends`: that error's text, whole; `text`: what to show.
    /// A brief whose error was `mends` has none after this. A window of an
    /// older build skips the entry.
    Mended { mends: String, text: String },
    /// What the CLI offers after `/` — its commands, the skills of the
    /// user, the project, the account and the plugins — as it said at its
    /// start (Claude Code's `initialize` answer and `init`): whole each
    /// time, told again only when it changes.
    Commands { commands: Vec<CliCommand> },
    /// What became of an MCP request to the running CLI
    /// ([`crate::Control::Mcp`]): `error` when it was refused or failed.
    /// The servers' states follow as an [`Event::Mcp`].
    McpDone {
        server: String,
        action: McpAction,
        #[serde(default)]
        error: Option<String>,
    },
    /// A skill or a plugin appeared where Claude Code loads them from
    /// (`~/.claude/skills`, the installed plugins) past «Настроить» and its
    /// check, while this session's agent worked: what the check of it found
    /// (`nova-agentd`'s `installs`). Never from the CLI itself.
    Installed(Installed),
    /// The CLI put the session in its maker's apps ([`crate::publish`]):
    /// where. The service keeps it to come back to the same entry; it
    /// never journals this.
    Published(crate::publish::Link),
    /// Remote Control dropped the published session and does not come back
    /// to it by itself ([`crate::publish::Down`]): the app can no longer
    /// reach it. Kept by the service, never journaled. A network outage is
    /// not one: the CLI waits it out and reconnects on its own.
    RemoteDown(crate::publish::Down),
    /// A message written to the session in another app it is published in
    /// (Claude Desktop): the user's own words (`peer`: another Claude
    /// session's), which the CLI runs as a turn of its own. The service
    /// journals it as said; it never journals this.
    Bridged {
        text: String,
        #[serde(default)]
        peer: bool,
    },
    /// The approval `approval` was answered in another app the session is
    /// published in: its card waits no more. A window of an older build
    /// skips the entry.
    Withdrawn { approval: String },
    /// Pictures tool call `id` gave back (an MCP tool's `image` content: a
    /// `screenshot`, a browser's shot), told right after its
    /// [`Event::ToolFinished`]. From the CLI they come with their bytes; the
    /// service writes them beside the journal and journals only their
    /// paths ([`crate::shot`]). A window of an older build skips the entry.
    Shots { id: String, shots: Vec<crate::shot::Shot> },
    /// The CLI gave up the agent's message `id` before it was done: its
    /// [`Event::Text`] pieces so far are not in the agent's conversation
    /// and will not go on. Codex does so when a message comes into its
    /// running turn (`turn/steer`, a quick phrase's note): it starts its
    /// answer over with the message in view and never completes the one
    /// it was streaming (#1684). Clients take that message's text back:
    /// not shown, not spoken. A window of an older build skips the entry.
    Dropped { id: String },
    /// The conversation has these instructions now ([`crate::renew`]): a thread begun with them, or one that took
    /// what changed in them. Said by a CLI that keeps its thread's first instructions; for the service alone, which
    /// keeps it for the thread's next launch, never journaled.
    Instructed(crate::renew::Held),
    /// No progress: the turn runs, yet its agent has sent nothing and runs
    /// no command for the service's watch (`nova-agentd`'s `WATCHDOG`). The
    /// service tells it once per turn and journals it; it says nothing of
    /// why. Any later step of the agent ([`Event::moves`]) means it moves
    /// again. A window of an older build skips the entry.
    Stalled,
}

/// A package installed past the window, and what its check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    /// `skill` or `plugin`.
    pub kind: String,
    pub name: String,
    pub path: String,
    /// `safe`, `questions` or `danger` (`nova_vet::Verdict`, lower case).
    pub verdict: String,
    /// The worst findings, each as `file:line — why`.
    #[serde(default)]
    pub findings: Vec<String>,
}

/// One thing the CLI offers after `/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CliCommand {
    /// Its name after `/` (`compact`, `engineering:code-review`).
    pub name: String,
    /// What it does, as the CLI says it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// What it takes after its name (`<PR URL, diff, or file path>`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// The CLI's own (a command or a skill it brings), not the user's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin: bool,
    /// Other names it answers to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// It works only in the CLI's terminal, not in a chat like this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

/// What is asked of an MCP server of the running CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpAction {
    Reconnect,
    Enable,
    Disable,
    /// An action this build does not know: a newer window asked it.
    #[serde(other)]
    Unknown,
}

/// An MCP server of the session, by its name as the CLI's config has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    pub name: String,
    #[serde(default)]
    pub state: McpState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpState {
    Connected,
    /// Still connecting.
    Pending,
    /// It wants the user to sign in (`/mcp`).
    NeedsAuth,
    Failed,
    /// Turned off by the user.
    Disabled,
    /// A state this build does not know.
    #[default]
    #[serde(other)]
    Other,
}

/// Tokens of the agent's context: `used` of `window`, the window it works
/// in ([`crate::window::effective`]: its model's, or less by the user's limit).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub used: u64,
    pub window: u64,
    /// The model's own window, when the user's limit made `window` less;
    /// `None`: `window` is the model's (and an older journal's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<u64>,
    /// The model's window is a guess: its own server told none ([`crate::window::UNTOLD_SERVER`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guessed: bool,
}

/// A job that runs on its own beside the agent's turn (Claude Code's
/// background tasks: `run_in_background` commands, subagents).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    /// The CLI's id of it: what stopping it names.
    pub id: String,
    #[serde(default)]
    pub kind: JobKind,
    /// What it does, as the agent described it.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub state: JobState,
    /// The tool call that started it: a subagent's row finds its job by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// Tool calls it has made so far (a subagent's steps).
    #[serde(default)]
    pub steps: u32,
    /// Where its output is written, when the CLI says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Command,
    Agent,
    /// A kind this build does not know.
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    #[default]
    Running,
    Done,
    Failed,
    /// Stopped by the user or the agent.
    Stopped,
    /// A state this build does not know: it ended somehow.
    #[serde(other)]
    Ended,
}

impl Event {
    /// A turn the user stopped: not an error, they did it themselves
    /// (#841). Journals written before the adapters told it apart say
    /// «interrupted» (Codex, ACP).
    pub fn is_stop(&self) -> bool {
        match self {
            Event::TurnFinished { ok: false, error: None } => true,
            Event::TurnFinished { ok: false, error: Some(e) } => e == "interrupted",
            _ => false,
        }
    }

    /// A step of the agent's own work in the turn: after an
    /// [`Event::Stalled`] it means the agent moves again. The numbers and
    /// lists the CLI tells beside its work (limits, context, servers,
    /// commands) and the service's own notes do not.
    pub fn moves(&self) -> bool {
        matches!(
            self,
            Event::TurnStarted
                | Event::Text { .. }
                | Event::Thinking { .. }
                | Event::ToolStarted { .. }
                | Event::ToolOutput { .. }
                | Event::ToolFinished { .. }
                | Event::Approval(_)
                | Event::TurnFinished { .. }
                | Event::Plan { .. }
                | Event::Sub { .. }
                | Event::Job(_)
                | Event::Exited { .. }
        )
    }
}

impl JobState {
    pub fn running(self) -> bool {
        self == JobState::Running
    }
}

/// The answer to going back to a checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rewound {
    pub checkpoint: String,
    /// Only asked what would change: nothing changed yet.
    pub dry: bool,
    /// Files that change (or changed), absolute paths.
    #[serde(default)]
    pub files: Vec<String>,
    /// Why it cannot go back; `None`: it can (or did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What going back does not cover, in the user's words (Claude Code:
    /// changes made through Bash and by subagents).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The name a subagent call has in the common model: every adapter names
/// its CLI's subagent tool so, with `subagent_type`, `description` and
/// `prompt` in its input (Claude Code's own `Agent` input). A name of
/// [`Tool::Other`] rather than a new kind of tool: a window of an older
/// build still shows the call as a tool card.
pub const SUBAGENT_TOOL: &str = "Agent";
/// Older Claude Code names its subagent tool so.
const SUBAGENT_TOOL_OLD: &str = "Task";
/// The MCP tool of the dispatcher and of a chat's voice companion that
/// pauses the voice talk's microphone, as «выключи микрофон» does: the
/// agent calls it when the user means it should stop listening. The
/// window obeys the call it sees in the journal ([`Tool::is_mcp`]); the
/// tool itself only answers.
pub const PAUSE_MICROPHONE: &str = "pause_microphone";
/// The call that hands the agent's plan to the user for approval (Claude
/// Code's `ExitPlanMode`, its plan in `plan`): its approval is the card
/// «Принять план». An older window shows it as any approval.
pub const PLAN_TOOL: &str = "ExitPlanMode";
/// The call that asks the user questions with options (Claude Code's
/// `AskUserQuestion`, its `questions` with `question` and `options`).
pub const QUESTION_TOOL: &str = "AskUserQuestion";

/// A subagent call as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subagent<'a> {
    /// Its type («general-purpose», «Explore»); empty: the CLI's default.
    pub kind: &'a str,
    /// What it is asked to do, in a few words.
    pub description: &'a str,
    pub prompt: &'a str,
}

/// A step of the agent's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub text: String,
    #[serde(default)]
    pub status: PlanStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    InProgress,
    Done,
    /// Not started (a status this build does not know reads as this).
    #[default]
    #[serde(other)]
    Pending,
}

/// How far a plan has got: steps done of all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
}

impl Progress {
    pub fn of(items: &[PlanItem]) -> Progress {
        Progress { done: items.iter().filter(|i| i.status == PlanStatus::Done).count() as u32, total: items.len() as u32 }
    }
}

/// What a tool call does, in terms the window can draw.
// serde: closed — inside an entry (`Event`): the client skips an entry it cannot read whole
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tool {
    /// A shell command.
    Command { command: String, cwd: Option<String> },
    /// Creating, changing or deleting files: `path` names them all;
    /// `files`: each one's change, bounded ([`crate::DIFF_LIMIT`] for the
    /// whole edit). `diff`: older journals' raw diff (Codex), not written now.
    Edit {
        path: String,
        diff: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<FileDiff>,
    },
    Read { path: String },
    /// Searching files by name or content.
    Search { query: String },
    /// Searching or fetching the web.
    Web { query: String },
    /// Anything else (MCP tools, subagents…): its name and raw input.
    Other { name: String, input: Value },
}

impl Tool {
    /// The call is MCP tool `tool` of any server, whichever CLI made it.
    pub fn is_mcp(&self, tool: &str) -> bool {
        matches!(self, Tool::Other { name, .. } if name.split_once(MCP_SEP).is_some_and(|(_, t)| t == tool))
    }

    /// The subagent this call starts, if it is one ([`SUBAGENT_TOOL`]).
    pub fn subagent(&self) -> Option<Subagent<'_>> {
        let Tool::Other { name, input } = self else { return None };
        if name != SUBAGENT_TOOL && name != SUBAGENT_TOOL_OLD {
            return None;
        }
        let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
        Some(Subagent { kind: s("subagent_type"), description: s("description"), prompt: s("prompt") })
    }

    /// The plan this call hands over for approval ([`PLAN_TOOL`]).
    pub fn plan(&self) -> Option<&str> {
        match self {
            Tool::Other { name, input } if name == PLAN_TOOL => Some(input.get("plan").and_then(Value::as_str).unwrap_or("")),
            _ => None,
        }
    }

    /// Short line for a tool card: "$ ls", "Edit src/main.rs".
    pub fn summary(&self) -> String {
        match self {
            Tool::Command { command, .. } => format!("$ {command}"),
            Tool::Edit { path, .. } => format!("Edit {path}"),
            Tool::Read { path } => format!("Read {path}"),
            Tool::Search { query } => format!("Search {query}"),
            Tool::Web { query } => format!("Web {query}"),
            Tool::Other { name, input } if name == QUESTION_TOOL => questions(input).unwrap_or_else(|| name.clone()),
            Tool::Other { name, input } if name == crate::archive_ask::TOOL => crate::archive_ask::line(input).unwrap_or_else(|| name.clone()),
            Tool::Other { name, .. } if name == crate::elicit::TOOL => crate::elicit::line(self).unwrap_or_else(|| name.clone()),
            Tool::Other { name, .. } => name.clone(),
        }
    }
}

/// [`QUESTION_TOOL`]'s questions as a line: «Вопрос: Какой формат? (варианты: PDF / PNG)».
fn questions(input: &Value) -> Option<String> {
    let asked: Vec<String> = crate::question::read(input)
        .into_iter()
        .map(|q| match q.options.is_empty() {
            true => q.text,
            false => crate::words::choices(&q.text, &q.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>().join(" / ")),
        })
        .collect();
    (!asked.is_empty()).then(|| crate::words::question(&asked.join("; ")))
}

/// A permission request. `id` is opaque: pass it back as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub tool: Tool,
    pub reason: Option<String>,
}

// serde: closed — inside an entry or a request: an entry is skipped whole, a request is answered with an error
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    /// Allow this and similar actions until the session ends.
    AllowSession,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// 0–100.
    pub used_percent: f32,
    /// Unix time when the window starts over.
    pub resets_at: Option<i64>,
    /// Its name ([`crate::usage::window`]): Claude's "seven_day", "seven_day:Fable"
    /// (and "five_hour" should it come back), Codex's length in minutes, "300m".
    pub window: String,
}

/// An MCP tool as the window names it, whichever CLI called it: "nova · open_folder".
pub(crate) fn mcp_name(server: &str, tool: &str) -> String {
    format!("{server}{MCP_SEP}{tool}")
}

/// Between an MCP tool's server and its name ([`mcp_name`]).
const MCP_SEP: &str = " · ";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChangeKind, DIFF_LIMIT};

    #[test]
    fn an_mcp_call_is_known_by_its_tool_whatever_its_server() {
        let call = |name: &str| Tool::Other { name: name.into(), input: Value::Null };
        assert!(call(&mcp_name("dispatch", PAUSE_MICROPHONE)).is_mcp(PAUSE_MICROPHONE));
        assert!(call(&mcp_name("subtasks", PAUSE_MICROPHONE)).is_mcp(PAUSE_MICROPHONE));
        assert!(!call(PAUSE_MICROPHONE).is_mcp(PAUSE_MICROPHONE), "a tool of the CLI's own");
        assert!(!call(&mcp_name("dispatch", "tasks")).is_mcp(PAUSE_MICROPHONE));
        assert!(!Tool::Read { path: "/x".into() }.is_mcp(PAUSE_MICROPHONE));
    }

    #[test]
    fn new_events_and_fields_read_in_old_and_new_builds() {
        let plan = Event::Plan { items: vec![PlanItem { text: "Собрать".into(), status: PlanStatus::InProgress }] };
        let line = serde_json::to_string(&plan).unwrap();
        assert_eq!(line, r#"{"type":"plan","data":{"items":[{"text":"Собрать","status":"in_progress"}]}}"#);
        assert_eq!(serde_json::from_str::<Event>(&line).unwrap(), plan);
        let item: PlanItem = serde_json::from_str(r#"{"text":"x","status":"blocked"}"#).unwrap();
        assert_eq!(item.status, PlanStatus::Pending, "an unknown status");
        // An older journal's edit has no files; an edit without them reads the same to older windows.
        let old: Tool = serde_json::from_str(r#"{"kind":"edit","path":"/a","diff":"+x\n"}"#).unwrap();
        assert_eq!(old, Tool::Edit { path: "/a".into(), diff: Some("+x\n".into()), files: vec![] });
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"kind":"edit","path":"/a","diff":"+x\n"}"#);
        let new = Tool::Edit { path: "/a".into(), diff: None, files: vec![FileDiff::whole("/a", ChangeKind::Add, "x\n", DIFF_LIMIT)] };
        assert_eq!(serde_json::from_str::<Tool>(&serde_json::to_string(&new).unwrap()).unwrap(), new);
        let items = [PlanItem { text: "a".into(), status: PlanStatus::Done }, PlanItem { text: "b".into(), status: PlanStatus::Pending }];
        assert_eq!(Progress::of(&items), Progress { done: 1, total: 2 });
    }

    #[test]
    fn a_question_says_what_it_asks_and_its_options() {
        let input = serde_json::json!({"questions": [{"question": "Какой формат?", "header": "Формат", "options": [{"label": "PDF", "description": "…"}, {"label": "PNG"}], "multiSelect": false}]});
        let ask = Tool::Other { name: QUESTION_TOOL.into(), input };
        assert_eq!(ask.summary(), "Вопрос: Какой формат? (варианты: PDF / PNG)");
        assert_eq!(Tool::Other { name: QUESTION_TOOL.into(), input: Value::Null }.summary(), QUESTION_TOOL, "an input it does not know");
    }
}
