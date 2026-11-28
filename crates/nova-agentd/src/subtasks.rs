// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a task that may start subtasks is given and told
//! (`docs/system-brain/subtasks.md`): the MCP server `nova-subtasks`,
//! which talks to this service by the tasks' door, and when to use it.
//! Who may is the hub's ([`crate::hub`]'s `subtask`, which marks the
//! session with [`wire::TASK_VAR`]); what its door lets it ask is
//! `hub/task_door.rs`'s.

use nova_agent::{wire, Autonomy};
use std::path::{Path, PathBuf};

/// The MCP server's name for the agent: its tools are `mcp__subtasks__…`.
pub const SERVER: &str = "subtasks";

/// `nova-subtasks`' tools that only look: they run without asking.
pub const LOOK: [&str; 2] = ["tasks", "task_status"];

/// Those that act on its own subtasks: without asking only when the user
/// let the task edit on its own (its subtasks are never freer than it).
/// A chat's own schedule (`repeat_me`, issue #809) is in neither list: it
/// waits for the user's yes whatever the autonomy below full access, so a
/// page or file the agent read cannot make the chat run by itself.
pub const ACT: [&str; 4] = ["start_task", "tell_task", "answer_question", "stop_task"];

/// Its project's board (`nova-mcp`'s `tools/board`, shown to a session of a
/// project only): reading it and a neighbour, writing a note of its own
/// and taking it back. Without asking whatever the autonomy — a note
/// reaches the project's tasks and its dispatcher, never the world, and a
/// task that only reads and plans (a review) writes its findings there.
pub const BOARD: [&str; 4] = ["project", "neighbor", "note", "withdraw_note"];

/// The tasks' tools, found next to this program.
pub struct Subtasks {
    pub program: Option<PathBuf>,
    /// The tasks' door ([`crate::doors::Doors::tasks`]).
    pub socket: PathBuf,
}

impl Subtasks {
    pub fn find(dir: &Path, socket: PathBuf) -> Subtasks {
        let program = Some(dir.join("nova-subtasks")).filter(|p| p.is_file());
        if program.is_none() {
            tracing::warn!(dir = %dir.display(), "nova-subtasks is not built next to nova-agentd: tasks go without subtasks");
        }
        Subtasks { program, socket }
    }

    /// Whether `config` is a task's that may start subtasks.
    pub fn delegates(config: &nova_agent::Config) -> bool {
        config.env.iter().any(|(k, _)| k == wire::TASK_VAR)
    }

    /// Give `config`'s agent its tools and words, if it may start subtasks.
    pub fn give(&self, config: &mut nova_agent::Config) {
        let Some(program) = self.program.as_ref().filter(|_| Self::delegates(config)) else { return };
        config.mcp.push((SERVER.into(), program.clone()));
        let free = config.autonomy.freedom() >= Autonomy::AcceptEdits.freedom();
        let allowed = LOOK.iter().chain(BOARD.iter()).chain(ACT.iter().filter(|_| free));
        config.allowed.extend(allowed.map(|t| (SERVER.to_string(), t.to_string())));
        config.env.push((wire::TASK_SOCKET_VAR.into(), self.socket.to_string_lossy().into_owned()));
        config.instructions = Some(crate::with_more(instructions(), config.instructions.take()));
    }
}

/// When and how a task hands part of its work to another agent.
pub fn instructions() -> String {
    let updates = nova_agent::words::updates();
    format!(
        "You can hand a part of your work to another agent as a subtask (the `subtasks` tools): start_task starts it \
         at once, on any CLI (provider) or on one of the user's own model servers (profile), and returns. Use it when \
         another agent does that part better or cheaper, or in parallel: a review of your change by another model \
         (plan: true, it only reads), a long check while you go on; a local model (profile) only when the user asked for \
         it. Do small \
         things yourself. Write the task complete and self-contained: its agent does not see this conversation. A \
         subtask that writes works in a git worktree of its own, branched from the HEAD of this folder; one in plan \
         mode reads this folder as it is. After starting, go on with your own work or end your turn: never wait, \
         sleep or poll for a subtask. When a subtask's turn is over, it fails or asks a question, a message starting \
         with «{updates}» comes to you by itself: it is NovaOS, not the user. Read the result with task_status, \
         answer a subtask's question with answer_question, give it more with tell_task. A subtask that waits for an \
         answer it asked in words is answered with tell_task too; what only the user can decide, ask them with \
         AskUserQuestion, never as a question at the end of your answer. Permissions are never yours \
         to give: a subtask that waits for one waits for the user, who sees it in their window. Stop a subtask with \
         stop_task when its work is no longer needed. Archiving is not yours: you cannot archive this chat, a \
         subtask or any other, and finishing the work or stopping subtasks is not the archive. Asked to archive, say \
         plainly, in your own words, that you cannot do it yourself and who can: the project's dispatcher, when you \
         are a project's task, or the user with the chat's «В архив»; never say it is closed or archived. The user knows subtasks by their \
         titles, not their numbers: when you tell the user about one, name it by its title as a link to its chat, \
         `[«title»](nova-chat:N)` with N its number — a click on it opens that chat."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(autonomy: Autonomy, delegates: bool) -> nova_agent::Config {
        let dir = std::env::temp_dir().join(format!("nova-agentd-subtasks-{}-{autonomy:?}-{delegates}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nova-subtasks"), "").unwrap();
        let s = Subtasks::find(&dir, "/run/x/tasks/agent.sock".into());
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        config.autonomy = autonomy;
        if delegates {
            config.env.push((wire::TASK_VAR.into(), "7".into()));
        }
        s.give(&mut config);
        let _ = std::fs::remove_dir_all(dir);
        config
    }

    #[test]
    fn a_task_that_delegates_gets_its_tools_by_its_door() {
        let config = tools(Autonomy::Ask, true);
        assert_eq!(config.mcp.len(), 1);
        assert_eq!(config.mcp[0].0, SERVER);
        assert!(config.env.contains(&(wire::TASK_SOCKET_VAR.to_string(), "/run/x/tasks/agent.sock".to_string())));
        let allowed: Vec<&str> = config.allowed.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(allowed, [LOOK.as_slice(), BOARD.as_slice()].concat(), "asking: it looks and uses its board without asking, starts and tells only when allowed");
        let text = config.instructions.unwrap();
        for what in ["start_task", "self-contained", "never wait", "[обновления задач]", "Permissions are never yours", "nova-chat:N",
                     "asked in words is answered with tell_task", "Archiving is not yours", "never say it is closed or archived"] {
            assert!(text.contains(what), "{what}");
        }
    }

    #[test]
    fn freer_it_acts_without_asking_and_others_get_nothing() {
        let free = tools(Autonomy::AcceptEdits, true).allowed;
        assert_eq!(free.len(), LOOK.len() + BOARD.len() + ACT.len());
        assert!(free.iter().all(|(_, t)| t != "repeat_me"), "its own schedule waits for the user's yes");
        let none = tools(Autonomy::Auto, false);
        assert!(none.mcp.is_empty() && none.allowed.is_empty() && none.instructions.is_none(), "a session that may not delegate");
    }
}
