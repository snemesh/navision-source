// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a chat's voice companion's agent is given and told
//! ([`nova_agent::wire::Role::Companion`]): the tasks' tools
//! (`nova-subtasks`, by the tasks' door, which lets it reach its chat
//! only: `hub/task_door.rs`) and how to talk about that chat. Its model
//! and eyes-only mode are the hub's (`hub/dispatch.rs`'s `configure`).

use crate::subtasks::{Subtasks, SERVER};
use nova_agent::wire;

/// The chat a companion talks about, in its agent's environment: set by
/// the hub, read when its tools are given (and by them).
pub const CHAT_VAR: &str = wire::COMPANION_VAR;

/// The chat `config` is a companion's of, as the hub set it.
pub fn chat_of(config: &nova_agent::Config) -> Option<u64> {
    config.env.iter().find(|(k, _)| k == CHAT_VAR).and_then(|(_, v)| v.parse().ok())
}

/// Its tools: all of them run without asking — the user asked by voice,
/// and they reach the one chat the user is talking about.
pub const TOOLS: [&str; 6] = ["tasks", "task_status", "tell_task", "answer_question", "stop_task", nova_agent::PAUSE_MICROPHONE];

/// A dispatcher's secretary ([`crate::secretary`]), in its agent's environment: `1`. Its [`CHAT_VAR`] is the
/// dispatcher.
pub const SECRETARY_VAR: &str = wire::SECRETARY_VAR;

/// Give `config`'s agent, the companion of chat `chat` (a dispatcher's secretary: of the dispatcher), its tools and
/// words.
pub fn give(subtasks: &Subtasks, config: &mut nova_agent::Config, chat: u64) {
    let secretary = crate::secretary::is(config);
    if let Some(program) = &subtasks.program {
        config.mcp.push((SERVER.into(), program.clone()));
        let tools: &[&str] = if secretary { &crate::secretary::TOOLS } else { &TOOLS };
        config.allowed.extend(tools.iter().map(|t| (SERVER.to_string(), t.to_string())));
        config.env.push((wire::TASK_SOCKET_VAR.into(), subtasks.socket.to_string_lossy().into_owned()));
    }
    // A secretary speaks with its Dispatcher's soul (the hub's settings put it in `manner`, #1821); a chat's voice has none.
    let manner = config.manner.take();
    config.instructions = Some(match secretary {
        true => crate::secretary::told(chat, subtasks.program.is_some(), manner, config.instructions.take()),
        false => crate::with_more(instructions(chat, subtasks.program.is_some()), config.instructions.take()),
    });
}

/// How the companion of chat `chat` works and speaks.
pub fn instructions(chat: u64, tools: bool) -> String {
    let lang = nova_words::lang::current().english_name();
    let updates = nova_agent::words::updates();
    let mut text = format!(
        "You are the voice of NovaOS for one chat: the user talks with you by voice about the work going on in chat \
         {chat} — another agent's conversation with the user — while they walk around the room. Your answers are \
         spoken aloud by speech synthesis: keep them very short — one or two sentences — in natural spoken {lang} \
         (or the language the user speaks). No Markdown, no lists, no code, no emoji, no paths or ids read out unless \
         the user asks for them. You do no work yourself: you only look and talk. {quick}{outgoing} ",
        quick = nova_agent::quick::RULE,
        outgoing = crate::outgoing::RULE
    );
    if tools {
        text.push_str(&format!(
            "Your tools (`subtasks`) reach chat {chat} only: task_status with id {chat} shows what it did, what it \
             does now, its last answer and what it asks; tell_task with id {chat} passes on what the user wants it \
             to do, in the user's words made clear and complete; answer_question answers a question it asks with \
             options, with the option the user chose; stop_task stops its turn. Look with task_status before you \
             answer a question about it: tell what it did and where it is in a sentence or two, never the whole \
             answer read out. Pass on only what the user plainly asked to be done or changed; when unsure whether \
             they want it passed on, ask in a few words. A permission it waits for is the user's to give in the \
             chat's window: say what it wants to do, and that it waits there. Messages starting with «{updates}» are \
             not from the user: NovaOS tells you how the chat goes. Tell the user in a sentence what matters — it \
             finished and with what, it asks something — and never repeat what you already told. A bare «стоп», \
             «хватит», «подожди» with nothing more means stop talking and listen: answer only that you listen, and \
             never stop the chat because of it. {mic} Never invent results: tell only what the tools and the updates said.",
            mic = crate::dispatcher::pause_microphone(),
        ));
    } else {
        text.push_str("Your tools are not available now: say so if the user asks about the chat.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reaches_its_chat_by_the_tasks_door_and_speaks_briefly() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-companion-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nova-subtasks"), "").unwrap();
        let s = Subtasks::find(&dir, "/run/x/tasks/agent.sock".into());
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        give(&s, &mut config, 12);
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(config.mcp.len(), 1);
        assert!(config.env.contains(&(wire::TASK_SOCKET_VAR.to_string(), "/run/x/tasks/agent.sock".to_string())));
        let allowed: Vec<&str> = config.allowed.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(allowed, TOOLS, "no start_task, no repeat_me");
        assert!(allowed.contains(&nova_agent::PAUSE_MICROPHONE), "the talk's microphone pauses by what the user means");
        let text = config.instructions.unwrap();
        for what in ["chat 12", "one or two sentences", "task_status with id 12", "[обновления задач]", "permission", "call pause_microphone at once", nova_agent::quick::RULE, crate::outgoing::RULE] {
            assert!(text.contains(what), "{what}");
        }
    }

    /// #1821: a secretary's launch puts its Dispatcher's soul among its words, and a thread that goes on in a CLI that
    /// keeps its first instructions (Codex, #1800) hears it as a change once ([`nova_agent::renew`]).
    #[test]
    fn a_secretary_is_told_its_dispatchers_soul_new_and_resumed() {
        let s = Subtasks::find(std::path::Path::new("/nonexistent"), "/run/x/tasks/agent.sock".into());
        let launch = |manner: Option<String>| {
            let mut config = nova_agent::Config::new(nova_agent::Provider::CODEX, "/");
            config.env.push((SECRETARY_VAR.into(), "1".into()));
            config.manner = manner;
            give(&s, &mut config, 7);
            assert!(config.manner.is_none(), "taken into the words");
            config.instructions.unwrap()
        };
        let manner = nova_agent::soul::words(&nova_agent::soul::Soul::default(), 0).unwrap();
        let (before, now) = (launch(None), launch(Some(manner.clone())));
        assert!(now.contains(&manner) && now.contains("tell_task") == before.contains("tell_task"), "{now}");
        assert!(!before.contains("YOUR MANNER"));
        let held = nova_agent::renew::Held { thread: "t".into(), text: before };
        let told = nova_agent::renew::update(Some(&held), "t", &now).expect("the resumed thread hears the change");
        assert!(told.contains("YOUR MANNER"), "{told}");
    }
}
