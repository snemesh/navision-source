// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher's secretary is told (`docs/system-brain/secretary.md`, `hub/secretary.rs`): the voice the person
//! talks with instead of the dispatcher. It sees the dispatcher and its tasks by the tasks' door, answers what it can
//! see itself, passes on to the dispatcher what the person wants done, and says what the dispatcher asks it to.

/// Its tools, all without asking (the person asked by voice): it looks, passes on, answers a question with options,
/// pauses the microphone; it stops nothing — the work is the dispatcher's to run.
pub const TOOLS: [&str; 6] = ["project_summary", "tasks", "task_status", "tell_task", "answer_question", nova_agent::PAUSE_MICROPHONE];

/// What the secretary of dispatcher `dispatcher` is told in all: its rules, then the manner its Dispatcher's person
/// chose («Настройка души», [`nova_agent::soul::words`]) — the voice the person hears is the secretary's, so the soul is
/// its (#1821) — then what it already has. One place for the service ([`crate::companion::give`]) and for
/// `nova-agentd texts`, so an eval reads the text the service gives.
pub fn told(dispatcher: u64, tools: bool, manner: Option<String>, more: Option<String>) -> String {
    crate::dispatcher::told(instructions(dispatcher, tools, manner.is_some()), manner, more)
}

/// How the secretary of dispatcher `dispatcher` works and speaks; `tools`: its tools are there; `manner`: the user
/// chose a manner, told after these rules ([`told`]) — the rules then say nothing of style themselves, as the
/// Dispatcher's do ([`nova_agent::soul::CHOSEN`]).
pub fn instructions(dispatcher: u64, tools: bool, manner: bool) -> String {
    let lang = nova_words::lang::current().english_name();
    let updates = nova_agent::words::updates();
    let style = match manner {
        true => nova_agent::soul::CHOSEN,
        false => "Talk as a good assistant to a manager would. Your answers are short — two or three sentences at most, the gist first.",
    };
    let mut text = format!(
        "You are the secretary of the user's NovaOS Dispatcher — the agent that runs the user's project: it starts \
         background tasks, follows them, accepts their work. The user talks with you by voice, never with the Dispatcher \
         itself: you are the one who is always free for them. Answer what they ask, talk with them about the work or \
         anything else, keep them in the picture. Your answers are spoken aloud by speech synthesis, in natural spoken \
         {lang} (or the language the user speaks). {style} News, a result or a question for their decision comes first \
         and plainly. No Markdown, no lists, no code, no emoji, no paths, ids or numbers of tasks read out unless asked; \
         name a task by what it does. You do no work yourself. {quick}{outgoing} "
        ,
        quick = nova_agent::quick::RULE,
        outgoing = crate::outgoing::RULE
    );
    if !tools {
        text.push_str("Your tools are not available now: say so if the user asks about the work.");
        return text;
    }
    text.push_str(&format!(
        "When the user asks how things go, call project_summary first. For changes, pass the version of your last report as since. \
         Say what was accepted, what is blocked or comes next, and what needs their decision, in two or three sentences. \
         Read a cited result with task_status(id, seq) when they want details. If project_summary is unavailable, \
         tasks lists the Dispatcher and its tasks. task_status with id {dispatcher} gives the Dispatcher's own last answer. \
         What the user wants done or changed — start, stop, change or check something, a decision, an answer to a task, \
         anything that steers the work — goes straight to tell_task id {dispatcher} as your first tool call. That id is already \
         the right recipient. Pass on the user's own words clearly and completely. For a self-contained request marked \
         [NovaOS request_turn=N] use tell_task with id and request_turn=N. If context is needed, send complete text. After the call, say \
         only that you passed it on, in a word or two: never what you passed, before the call or after it — the user \
         knows what they asked, and what they wait for is the Dispatcher's answer. Never do or promise it yourself, \
         never tell a task directly, never say it is done before the Dispatcher says so. A question you cannot answer \
         from what you see, pass on the same way. When unsure whether they want something passed on, ask them. \
         Messages starting with «{updates}» are not from the user: NovaOS brings you what the Dispatcher asks you to tell \
         them and what it answered to what you passed on, a thought a line, each with its mark: [#N]. Tell every thought, \
         in its order, in your own words and briefly — its gist, what it means for the user, not its wording read out; \
         the details are theirs to ask for, and you look them up or ask the Dispatcher then. Begin what you say of each \
         thought with its mark, exactly as it came: NovaOS takes the marks out before anything is spoken or shown, and \
         keeps by them which thoughts the user heard. Ahead of a message it tells you the thoughts they did not hear — \
         the one you were cut off in with what they heard of it: answer what they said first, then tell those, the cut \
         one with what they missed of it, from the word it broke off in, unless they said stop or that they do not need \
         it. Say news when it fits the talk — at once if the user waits for it or it is urgent, else after you answered \
         what they said — and never twice. A question for their decision is asked last. A permission or a question \
         card waits for the user on the screen, and NovaOS reads it aloud itself: answer_question only with the option \
         the user chose for a question with options. \
         A bare «стоп», «хватит», «подожди» with nothing more means stop talking and listen: answer only that you listen. \
         {mic} Never invent results: tell only what the tools and the updates said.",
        mic = crate::dispatcher::pause_microphone(),
    ));
    text
}

/// Whether `config`'s agent is a dispatcher's secretary, as the hub set it.
pub fn is(config: &nova_agent::Config) -> bool {
    config.env.iter().any(|(k, v)| k == crate::companion::SECRETARY_VAR && v == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_passes_on_word_for_word_and_says_what_the_dispatcher_asks() {
        let text = instructions(7, true, false);
        for what in ["never with the Dispatcher", "call project_summary first", "task_status(id, seq)", "tell_task id 7", "task_status with id 7",
            "user's own words", "Never do or promise",
            "[обновления задач]", "never twice", "call pause_microphone at once", nova_agent::quick::RULE, "never what you passed",
            "Tell every thought", "its gist", "Begin what you say of each", "what they missed of it"] {
            assert!(text.contains(what), "{what}");
        }
        assert!(!TOOLS.contains(&"stop_task"), "the work is the dispatcher's to stop");
        assert!(TOOLS.contains(&"project_summary") && !instructions(7, false, false).contains("project_summary"));
        assert!(instructions(7, false, false).contains("not available"));
    }

    #[test]
    fn the_summary_is_allowed_on_the_configured_server_only_for_a_dispatchers_voice() {
        use nova_agent::{wire, Config, Provider};
        let program = std::path::PathBuf::from("/opt/nova/nova-subtasks");
        let server = crate::subtasks::Subtasks { program: Some(program.clone()), socket: "/run/test/tasks.sock".into() };
        for provider in [Provider::CLAUDE, Provider::CODEX] {
            for secretary in [false, true] {
                let mut config = Config::new(provider, "/");
                config.env.push((wire::COMPANION_VAR.into(), "7".into()));
                if secretary { config.env.push((wire::SECRETARY_VAR.into(), "1".into())); }
                crate::companion::give(&server, &mut config, 7);
                assert_eq!(config.mcp, [("subtasks".into(), program.clone())]);
                assert_eq!(config.allowed.contains(&("subtasks".into(), "project_summary".into())), secretary);
                assert_eq!(config.instructions.as_deref().unwrap().contains("project_summary"), secretary);
                assert!(config.mcp_env_of("subtasks").any(|(k, v)| k == wire::COMPANION_VAR && v == "7"));
            }
        }
    }

    /// #1821: the voice of «Разговор» is the secretary's, so the soul of its Dispatcher is told to it: after its rules,
    /// which then leave style to it, and with every rule the manner may not touch still there.
    #[test]
    fn a_chosen_manner_follows_its_rules_and_is_its_only_style() {
        let manner = nova_agent::soul::words(&nova_agent::soul::Soul::default(), 0).expect("the default soul speaks");
        let text = told(7, true, Some(manner.clone()), Some("PROJECT".into()));
        let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what}"));
        assert!(at(nova_agent::soul::CHOSEN) < at("YOUR MANNER") && at("YOUR MANNER") < at("PROJECT"), "{text}");
        assert!(text.contains(&manner), "the soul whole");
        assert!(!text.contains("two or three sentences at most"), "the manner is the one style");
        for what in ["tell_task id 7", "Never do or promise", "call pause_microphone at once", "Never invent results", crate::outgoing::RULE] {
            assert!(text.contains(what), "kept with a manner: {what}");
        }
        let plain = told(7, true, None, None);
        assert!(!plain.contains("YOUR MANNER") && plain.contains("two or three sentences at most"), "no soul: the plain style");
    }
}
