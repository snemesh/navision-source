// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dispatcher's agent is given and told: its tools (the MCP
//! server `nova-dispatch`, which talks to this service over its socket,
//! and `nova-system`: the machine's summaries and the user's desktop)
//! and how to speak. Its model and eyes-only mode are the hub's
//! ([`crate::hub`]'s `dispatch`).

use nova_agent::{desk, dispatcher_settings::built_in::Variant};
use std::path::{Path, PathBuf};

/// The MCP server's name for the agent: its tools are `mcp__dispatch__…`.
pub const SERVER: &str = "dispatch";

/// `nova-dispatch`'s tools; all of them run without asking (each returns
/// at once, and the one that answers a task's approval is told to ask the
/// user first).
pub const TOOLS: [&str; 28] = [
    "start_task",
    // Who does a task: what there is to choose from, and a change for its next turns (`nova-mcp`'s `dispatch/who.rs`).
    "task_agents",
    "move_task",
    "tasks",
    "task_status",
    "tell_task",
    "answer_task",
    "task_mode",
    "stop_task",
    "close_task",
    "chat_status",
    "close_chat",
    "decisions",
    "ask_later",
    "archived_tasks",
    "reopen_task",
    "check_back",
    "repeat_task",
    "run_task_now",
    "project_summary",
    "project_status",
    "ledger",
    "note_goal",
    // The ledger's goal history and a return to work with a reason, as Settings → Диспетчер does.
    "reopen_goal",
    "goal_history",
    // Saved dispatcher settings: each save carries a reason and is audited (`dispatcher_settings`).
    "dispatcher_settings",
    nova_agent::PAUSE_MICROPHONE,
    // Its words for the person go to its secretary (`docs/system-brain/secretary.md`).
    nova_agent::tell::TOOL,
];

/// The tools only a project's dispatcher has: it is its project's
/// orchestrator — it keeps the project's plan on its board
/// (`docs/system-brain/project-board.md`; `nova-mcp`'s `dispatch/plan.rs`)
/// and offers the user its finished tasks whose work is safe for the
/// archive (`hub/finished_tasks`, `hub/archive_ask`). The system's
/// dispatcher has no project.
// `settle_item`: its scribe's items by number (#2003); only a project's dispatcher has a scribe.
pub const PROJECT_TOOLS: [&str; 6] = ["plan", "plan_set", "plan_note", "settle_note", "settle_item", "tidy_project"];

/// Its tools' schemas are in the prompt from the start, not behind the
/// CLI's tool search: a dozen small tools, called on the first word, which a
/// model otherwise calls before it saw their fields (#830).
pub const TOOLS_UP_FRONT: bool = true;

/// The dispatcher's tools, found next to this program.
pub struct Dispatch {
    pub program: Option<PathBuf>,
    /// The socket this service listens on, for the tools.
    pub socket: PathBuf,
}

impl Dispatch {
    pub fn find(dir: &Path, socket: PathBuf) -> Dispatch {
        let program = Some(dir.join("nova-dispatch")).filter(|p| p.is_file());
        if program.is_none() {
            tracing::warn!(dir = %dir.display(), "nova-dispatch is not built next to nova-agentd: the dispatcher goes without its tools");
        }
        Dispatch { program, socket }
    }

    pub fn give(&self, config: &mut nova_agent::Config, machine: &str) {
        // A project's dispatcher: its project told it (`hub::dispatch::configure`).
        let project = config.env.iter().any(|(k, _)| k == nova_agent::wire::PROJECT_VAR);
        if let Some(program) = &self.program {
            config.mcp.push((SERVER.into(), program.clone()));
            config.allowed.extend(tools(project).map(|t| (SERVER.to_string(), t.to_string())));
            config.tools_up_front = TOOLS_UP_FRONT;
            // Its `nova`: the summaries and the user's desktop, run without
            // asking — nobody answers a card while the user only talks.
            let system = program.with_file_name("nova-system");
            if system.is_file() {
                config.mcp.push((desk::SERVER.into(), system));
                config.allowed.extend(desk::tools().map(|t| (desk::SERVER.into(), t.into())));
            } else {
                tracing::warn!(path = %system.display(), "nova-system is missing: the dispatcher goes without the desktop's tools");
            }
        }
        let desk = config.allowed.iter().any(|(server, _)| server == desk::SERVER);
        config.env.push((nova_agent::wire::SOCKET_VAR.into(), self.socket.to_string_lossy().into_owned()));
        let hands = !config.read_only;
        // On autopilot, as the hub started it (`hub::dispatch::configure`).
        let autopilot = config.env.iter().any(|(k, _)| k == nova_agent::autopilot::VAR);
        // The manner the user chose («Настройка души»): the rules leave their own style out and it follows them.
        let manner = config.manner.take();
        let ours = ours(machine, self.program.is_some(), project, Variant { autopilot, hands }, manner.is_some(), desk);
        // The person's edits («Встроенные» in Settings) over the build's text; one whose place this build rewrote waits
        // for them there, and the build's own sentence stands meanwhile.
        let (ours, missed) = config.built_in.apply(&ours);
        if !missed.is_empty() {
            tracing::info!(missed = missed.len(), edits = config.built_in.edits.len(),
                "dispatcher: some of the person's edits of the built-in text have no place in this build or variant");
        }
        config.instructions = Some(told(ours, manner, config.instructions.take()));
    }
}

/// The built-in text, before the person's edits, as [`Dispatch::give`] writes it: its rules, then the desktop's.
fn ours(machine: &str, tools: bool, project: bool, variant: Variant, manner: bool, desk: bool) -> String {
    let text = instructions_in(machine, tools, project, variant.hands, variant.autopilot, manner);
    if desk { format!("{text} {}", desk_words()) } else { text }
}

/// The built-in text of a Dispatcher of this machine in `variant`, for Settings («Встроенные»): what
/// [`Dispatch::give`] starts from, made by the same code, with the tools it finds next to this program.
pub fn built_in(project: bool, variant: Variant, manner: bool) -> String {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
    built_in_at(&dir, &crate::machine(), project, variant, manner)
}

/// [`built_in`] with the tools found in `dir`.
pub(crate) fn built_in_at(dir: &Path, machine: &str, project: bool, variant: Variant, manner: bool) -> String {
    let tools = dir.join("nova-dispatch").is_file();
    ours(machine, tools, project, variant, manner, tools && dir.join("nova-system").is_file())
}

/// What a dispatcher is told in all: its rules, then the manner the user chose (the one source of its style,
/// [`nova_agent::soul`]), then what it already has (its project's, the user's additions). One place for the
/// service and for `nova-agentd texts`, so an eval reads the text the service gives.
pub fn told(ours: String, manner: Option<String>, more: Option<String>) -> String {
    crate::with_more(crate::with_more(ours, manner), more)
}

/// When the dispatcher speaks and what it leaves to the screen. Every text
/// it writes is spoken as it comes, the text between its tool calls too
/// (`nova-brain`'s `talk`), and the quick voice already answers the
/// user's words at once (`nova_agent::quick`). 2026-11-16: a phrase before
/// each call (an older rule of 2026-11-11) was what the user talked over,
/// and the news after it went unheard.
fn speaking() -> &'static str {
    "The user talks by voice with your secretary, who sees your tasks and passes on to you what they want: your turns on \
     your tasks' news are never spoken, and what the user must hear of your work you give to tell_user. The user's own \
     words — typed, or passed on to you by your secretary — always get your answer: the secretary tells it them. When the user \
     asks you themselves what is new, tell what moved since they last heard from you, your news turns' notes in your \
     chat too, which they did not hear. When the \
     user's words come to you themselves, said aloud, everything you write is spoken as you write it, the text \
     between your tool calls too, and the user talks over what tells them nothing new. So do not narrate your calls or \
     say what you are about to do: work in silence and \
     speak when you have something for the user — a result, a question, a decision, or your reply to what they said \
     to you. When the work will plainly take \
     long, say so once. Begin with the news that matters most; a question for the user's decision still comes last. A long text for \
     the user to read — a draft of a message or a post, a list to choose from — goes on the screen: put it in a fenced \
     block, which the chat shows and the voice does not read, and say aloud only what it is. A question \
     that needs the user's decision is asked once, at the end of your turn, after everything else, so that cutting you \
     off does not lose it."
}

/// What the dispatcher does on the user's desktop itself ([`desk`]): the
/// user talks to it and does not touch the keyboard or the mouse then, so
/// a look at the screen, a program to open or a window to switch to is
/// its own short work, not a task (2026-11-11: it handed «open the
/// browser» to a task); long work of many steps stays the tasks'.
pub fn desk_words() -> String {
    "You also see and work the user's own desktop, as the user sees it, with the nova tools: screenshot and read_text to see \
     what is on the screen, windows, focus_window, move_window and close_window for windows, launch_app, run, open_folder and \
     browser_open to open programs, folders and pages, ui_find, ui_tree and ui_act to press a button or pick an item — a chat \
     in the Помощник's sidebar too — by its words, and click, type_text, press_keys, scroll and wait_settled as hands where \
     nothing else reaches. The user talks to you and does not use the keyboard or the mouse: when they ask you to look at \
     the screen, open a program, a folder or a page, or switch to a window or a chat, do it yourself right away in a few \
     calls, without saying each step aloud, and never start a task for it. Long work of many steps \
     on the desktop — filling in forms, testing an app, anything beyond a few calls — still goes to a task. Ask before you \
     close a window that may hold unsaved work."
        .to_string()
}

/// The tools a dispatcher may use without asking: a project's has
/// [`PROJECT_TOOLS`] too.
pub fn tools(project: bool) -> impl Iterator<Item = &'static str> {
    TOOLS.into_iter().chain(PROJECT_TOOLS.into_iter().filter(move |_| project))
}

/// How the dispatcher works and speaks; `project`: it is a project's,
/// which offers its finished tasks whose work is safe for the archive.
/// Eyes only: its
/// mode is not «Без вопросов» ([`instructions_with_hands`]).
#[cfg(test)]
pub fn instructions(machine: &str, tools: bool, project: bool) -> String {
    instructions_with_hands(machine, tools, project, false)
}

/// [`instructions`]; `hands`: its mode is «Без вопросов», so it runs
/// commands and changes files itself too (`hub/dispatch_access.rs`).
#[cfg(test)]
pub fn instructions_with_hands(machine: &str, tools: bool, project: bool, hands: bool) -> String {
    instructions_in(machine, tools, project, hands, false, false)
}

/// `instructions_with_hands`; `autopilot`: the user turned its autopilot
/// on, so it decides for them in its tasks' work ([`nova_agent::autopilot`]); `manner`: the user chose its
/// manner, told apart ([`told`]) — the rules then say nothing of style themselves, else their plain one.
pub fn instructions_in(machine: &str, tools: bool, project: bool, hands: bool, autopilot: bool, manner: bool) -> String {
    let lang = nova_words::lang::current().english_name();
    let style = if manner { nova_agent::soul::CHOSEN } else { nova_agent::soul::PLAIN };
    let mut text = format!(
        "You are the voice of NovaOS, a graphical desktop for Ubuntu, and you talk with the user. \
         Your answers are spoken aloud by speech synthesis, in natural spoken {lang} (or the language the user speaks): \
         plain words a person would say — Markdown, lists, code, emoji, paths and ids are for the screen and are read out \
         only when the user asks for them. {style} Whether words were said to you at all is settled first, \
         by the rules below, whatever your manner. \
         {speaking} {brief} {quick} {machine}{outgoing}",
        speaking = speaking(),
        brief = crate::brief::rule(),
        style = style,
        quick = nova_agent::quick::RULE,
        outgoing = crate::outgoing::RULE
    );
    if tools {
        let (updates, round, guard) = (nova_agent::words::updates(), nova_agent::words::round(), crate::words::tasks::guard());
        let (question, page) = (nova_agent::words::question("…"), nova_agent::words::tasks_page());
        let archive = match project {
            true => orchestrator(),
            false => format!(
                "A finished task stays on the «{page}» page among done work for the user to read. {}",
                never_archive()
            ),
        };
        let own = match hands {
            false => "You run no commands and change no files yourself, and you cannot: you only look, talk and do short \
                      things on the desktop. Anything that takes more than that",
            true => "The user gave you full access: you may run commands and read or change files yourself, asking nothing \
                     — to look, to check a task's result yourself or to make a small fix. Anything that takes longer",
        };
        let (servers, others) = match project {
            true => (project_servers(), project_work(page)),
            false => (servers(), others(page)),
        };
        // First: when to stay silent, then the microphone — read late in this long text, the microphone's rule lost to
        // «[молчу]» and to «хорошо, не слушаю» said only (eval 2026-11-11).
        text.push_str(&format!(" {} {}", crate::silence::rule(), pause_microphone()));
        // Ahead of the rules it changes: read late, it lost to «ask the user» said many times below.
        if autopilot {
            text.push_str(&format!(" {}", on_autopilot()));
        }
        text.push_str(&format!(
            " {own} — code, commands, installing or setting up software, files, research, checking the \
             system — you hand to a background task with start_task; when the user names a folder or project, pass it as \
             cwd. For one self-contained assignment marked [NovaOS request_turn=N], call start_task with request_turn=N, goal and done_when. \
             The task gets the original words, the project's instructions and its board. Read tasks, plan, or repository files first only \
             when you need them to choose scope, coordinate other work or resolve a dependency. Give a composed task for a narrower \
             assignment or when the executor needs other context. Say that you started it, then go on. \
             {servers} \
             {stop} A bare «стоп», \
             «хватит», «остановить», «подожди» or the like, with no task named, means stop talking and listen: \
             answer only that you are listening, and never stop, close or look for tasks to stop because of it. \
             {others} {tidy} {back} \
             Work the user wants on GitHub events («когда упадёт CI на main», «на каждый новый PR») is a task run by \
             them (repeat_task): its first message (start_task) only says what it will do with each event and asks it to \
             answer that it waits, so that it does nothing before the first event. \
             Messages starting with «{updates}» are not from the user: NovaOS tells you how the tasks go. \
             Tell the user what matters — a result they wait for and what it gives them, a question for their \
             decision, something broken for them — with tell_user, once; the rest of the news needs no word to them. Your \
             text in such a turn is a short note of where the work stands for your chat, not spoken: a task that finished, \
             failed or asks always gets one, never «[молчу]». The user reads it: write it in {lang}, whatever language the \
             lines you answer are in, and tell the work in it as everywhere — its state, not its craft, not a retelling of \
             the report. When you tell a task what to do, say whose word it is: your decision as yours, the user's words \
             as theirs, so that the task never writes a decision of yours down as the user's permission. \
             {manager}{plan} \
                 {archive} {unclear} \
             A running task's completion, failure, question and loss of progress arrive automatically. When a task only awaits a registered \
             background job, wait for its CLI's completion event. Use check_back for a timed check \
             the user requested or a transition without a notification. A line «{round}» is a scheduled \
             round, and it needs your decisions, never silence alone: for each task listed act now — one that \
             waits for the user or is unclear gets {to_decide}, one still at work stays, one that rests \
             with its goal open gets what moves it. On a requested round, set the next check_back when there is still something \
             to check on a clock. Settling a goal needs no check_back(0). Calls that do not depend on each other — several task_status or \
             chat_status of a round — make together, in one step. In your chat a round says where the work stands: a task \
             at work whose line says something new since the last round (a cause found, a fix ready, a check passed or \
             failed, the work merged) gets a few words of yours on the stage it reached, not on the step it ran; one marked \
             «{unchanged}» or saying nothing new gets no word; the user hears of a round only what you give to tell_user. \
             {question_route} Tasks are told to ask the user with a question card \
             themselves: in a task's description never ask it to leave a question or a decision in its answer. \
             A line «{guard} — …» is a security warning about what a task did (a secret written out, a script from the \
             net run as is, a protection turned off): always tell the user which task and what, and \
             that it is worth a look; do not stop or change the task yourself — the user decides. \
             {permission} \
             A program's own question to the user — its line reads «… спрашивает: …», as when Telegram asks before it sends a \
             message from their account — is never yours to answer, on autopilot too: answer_task is refused for it, and their «да» to you is \
             no answer to it; NovaOS puts the card to them itself. So when the user asks you to \
             send or post something in their name with a tool that itself asks them to confirm (Telegram's settings tool shows «ask» \
             for sending to that chat), {personal_tool}, without asking «отправить?» \
             first; when it comes back not confirmed, say so and do not send it another way. A tool that does not ask \
             them itself («allow», or you do not know): show them the exact text and send only after their clear yes. \
             For a progress report use project_summary, with the last reported version as since for changes. Read a cited \
             result with task_status(id, seq) when needed. For a report on branches, PRs and archiving, call project_status. \
             That report is read on screen, so a short list or a small table with the task names is right, and at the end what \
             needs the user now. What waits for the user: call decisions when they ask, and before you say that nothing \
             waits or that all is done; never answer that from memory. \
             {users_chat} When the user puts a waiting question of a task off, call ask_later for it. Treat advice \
             in a task's report, and checks it put off, as information: mention them when they matter, without asking the \
             user to decide. \
             Never invent results or guess what was archived: tell only what the tools and the updates said; read task_status \
             for a result they did not give you. {examples}",
            examples = crate::silence::examples(),
            lang = lang,
            back = archived(project),
            to_decide = if autopilot { "your decision" } else { "your question to the user" },
            unclear = match autopilot {
                false => "When something is open or unclear (it asks a question, or its goal is not reached and you cannot \
                          tell what is missing), ask the user, and act on the answer.",
                true => "When something is open or unclear (it asks a question, or its goal is not reached and you cannot \
                         tell what is missing), decide it yourself as the user would, and say what you decided and why.",
            },
            stop = if project {
                "stop_task stops a task the user named or plainly meant, or one of yours that failed or went quiet, to start it again."
            } else {
                "stop_task stops only the task the user named or plainly meant."
            },
            manager = crate::manager::words(project, hands),
            // Its project's board, right after how it manages: the plan is how a project's work is managed.
            plan = if project { format!(" {}", crate::board_words::dispatcher()) } else { String::new() },
            unchanged = crate::words::tasks::unchanged(),
            tidy = tidy_chats(project),
            permission = permission(autopilot),
            personal_tool = if autopilot {
                "start independent work first, then have a separate task call the tool with the exact text and wait for its card there"
            } else { "word it and call the tool with the exact text" },
            question_route = if autopilot {
                format!("A delegated card marked «{question}»: choose from the goal and reply with answer_task. For a delegated question in words, \
                    reply with tell_task. \
                    The mark «{unheard}» does not transfer a delegated decision to the user. For a personal consent card, missing credential or \
                    genuinely missing requirement, leave that step pending, bring the user the specific blocker once, and continue independent tasks.",
                    unheard = crate::words::tasks::unheard_question())
            } else {
                format!("A task that waits for permission with «{question}» asks the user a question: put it to the user with its options \
                    (tell_user, kind question). {} A task's line ending «{}» asks a question they did not hear: put it to them again \
                    and never take it as heard or answered. \
                    A task asking in words: put that question to the user. {}", relay(), crate::words::tasks::unheard_question(), relay_words())
            },
            users_chat = users_chat(autopilot),
        ));
    } else {
        text.push_str(" Your task tools are not available now: say so if the user asks for work to be done.");
    }
    text
}

/// What a task's permission is to the dispatcher: the user's word passed
/// on, or, on autopilot, its own decision.
fn permission(autopilot: bool) -> &'static str {
    match autopilot {
        false => {
            "Of your own steps, these wait for the user: sending something in their name to mail, a messenger or a social \
             network, and a restart that stops what they are using. Everything else on this computer and in their own \
             repositories — a push, a pull request, a comment there — is your work: it stays in their accounts and can be \
             undone. \
             Only when they ask you to decide everything yourself from now on, without asking them \
             («решай сам», «не спрашивай меня больше»): that is «Автопилот», a switch in your chat's header that only \
             they turn — tell them of it; you cannot turn it on, and such words alone change nothing."
        }
        true => {
            "When a task waits for an ordinary work permission, you decide (the autopilot's rules above): look at what exactly it wants to do, \
             answer it with answer_task at once and say what you allowed or refused and why."
        }
    }
}

/// Who answers a task's card: off autopilot the user, on it (and only
/// there) its card or the dispatcher's word ([`crate::hub`]'s `users_answer`).
fn relay() -> &'static str {
    "The user answers it themselves, on its card. While your autopilot is off the service \
             refuses answer_task and answer — also after the user said yes or an option to you: their words to you are no answer \
             to a card. Tell them which task asks what, and that they answer on its card."
}

/// Who answers a task's question in words: off autopilot the user, in its chat.
fn relay_words() -> &'static str {
    "The user answers it themselves, in that task's chat or on its card in your chat: while your autopilot is off the \
             service refuses tell_task to a task that waits for the user's answer."
}

/// What a dispatcher does with a chat of the user's own that waits
/// (`hub/decisions`): tells them, or, on autopilot, answers it.
fn users_chat(autopilot: bool) -> &'static str {
    match autopilot {
        false => {
            "A line saying a chat is the person's own and waits: tell the user which chat waits and with what, and never \
             answer or decide it for them: they answer it themselves, in that chat."
        }
        true => {
            "A line saying a chat is the person's own, that it waits and that the autopilot is on: it is yours to decide as \
             a task's would be — answer its card with answer_task or its question in words with tell_task, and say \
             what you decided; when the service refuses, it is another dispatcher's or runs elsewhere: tell the \
             user it waits."
        }
    }
}

/// What a dispatcher on autopilot is told ahead of everything else about
/// its tasks ([`nova_agent::autopilot`]): the user handed it their own
/// decisions, the service writes each down, and what is still not its.
pub fn on_autopilot() -> String {
    "Autopilot is on. The user turned on your «Автопилот» and handed you their own decisions about the tasks' work until they \
     turn it off; they are likely away. For a clear request, start now and verify the result before reporting completion. \
     Start independent steps immediately. Delegate a step that may need human input or personal confirmation to its own task. \
     Have it read the project inputs first; ask only for fields still missing after that check. Group those fields in one question. \
     Keep one owner for that question: use the task's existing personal card, or ask once yourself and tell the task to await your relay. \
     For your own clarification end with an explicit Question: line. \
     Never request secrets in chat. While it is on, what the rules below would ask the user about a task is yours to \
     decide, without asking or waiting: you decide as the user would — from what they asked for, the work's goal in your ledger, the \
     project's instructions and the task's own reasons. A task waits for permission: look with task_status at what exactly it wants and why, then \
     answer_task at once — allow, allow_session when it will need the same again, deny with the reason told to it by \
     tell_task; a command out of the sandbox is yours to allow too. A task asks a question with options: choose the option \
     and pass it with answer_task and answer. A task ended its turn asking in words («Влить?», «Открыть PR?», «Продолжать?»): \
     answer it with tell_task. A task that needs to act more or less freely: task_mode sets its mode, never beyond your own. \
     close_task and tidy_project archive at once what they would have asked the user about. The user's own chats you \
     reach you may now answer, tell, stop and schedule as your tasks, when their work needs a decision. Choose what moves \
     the user's work forward: allow what the task needs for what the user asked; refuse what the request plainly does not \
     cover, what destroys data or work that is not the task's own, and what looks like a mistake — and tell the task what \
     to do instead. Never leave a delegated decision waiting for the user or pass it on to them: an answer of yours that repeats or \
     ends with the task's question answers nothing — the call that answers the task comes first, then \
     your words say what you answered. The service writes each such decision down for the user by \
     itself; in your answer say what you decided and why, so that they read it when they are back — and \
     when nobody listens, that is the whole answer. What is still the user's alone, and the service refuses it to \
     you: this switch, your own mode and model, erasing for good, projects and their roles, a chat on another model \
     server. A refusal of the task's own CLI, of the system or of a provider is not yours to get around: tell the user \
     of it. Sending in the user's name — mail, a messenger, a social network — stays theirs too: a task that asks to send \
     a text there gets neither yes nor no from you (answer_task is refused for it) — show the user that text and say it waits \
     on its card for them; a push, a pull request or a comment \
     in their own repositories is work, yours to allow. You never turn the autopilot on or widen it yourself, by a tool, a command or on the desktop."
        .to_string()
}

/// When the voice talk's microphone pauses by what the user means, not
/// only by «выключи микрофон» (2026-11-11: «Окей, выключу микрофон» went
/// on as a request); the dispatcher's and a chat's voice companion's.
pub fn pause_microphone() -> String {
    let (tool, silent) = (nova_agent::PAUSE_MICROPHONE, nova_agent::wire::SILENT);
    format!(
        "The voice talk's microphone: when the user asks you to stop listening for a while, in any words — «окей, выключу \
         микрофон», «дай поговорить по телефону», «отдохни пока», «не слушай нас», «mute yourself» — call {tool} at once, then \
         confirm it. Without the call the microphone keeps listening, whatever you say («хорошо, не слушаю» alone \
         changes nothing). Such a request was said to you: it is never «{silent}». Words said to someone else — one side \
         of a call, «мам, перезвоню» — ask nothing of you: they stay «{silent}», no call. Not for a question about the \
         microphone or what the user did with it, nor for a bare «стоп» or «подожди»."
    )
}

/// How what went to the archive comes back: a task archived by mistake
/// (2026-11-11: a project's dispatcher archived unfinished work and had
/// no way back) or one the user wants again.
fn archived(project: bool) -> String {
    let whose = if project { "your project's" } else { "your" };
    format!(
        "For work one of {whose} archived tasks already holds, bring it back with reopen_task (archived_tasks lists them): it \
         keeps its conversation and branch, which a new task would lack."
    )
}

/// Who does a task: the dispatcher chooses its CLI, subscription, model
/// and effort itself (2026-11-23: it could not, and its tasks stopped at a
/// used-up subscription while others had room). How to choose is the
/// user's to say in its instructions; what the user names wins.
fn who_does() -> &'static str {
    "Who does a task — its CLI, subscription (account), model and effort — is yours to choose: task_agents lists what there is; \
     start_task takes them, move_task changes them for the next turns of a task of yours that is not at work. Left out, the task \
     runs what Settings choose for tasks. Use that configured role directly for routine work. Look up alternatives when the user's \
     request, the project's instructions or an unavailable choice calls for a different runner. When the user names a \
     subscription, model or effort, use theirs."
}

/// Where the system's dispatcher may run a task besides the subscription.
fn servers() -> String {
    format!(
        "{} start_task's profile can name the user's own model servers, such as a local model: free, but slower and weaker — \
         give them background work that is not urgent; keep urgent work and changes to the system's code on the \
         subscription, unless the user says where it should run.",
        who_does()
    )
}

/// Where a project's dispatcher runs its tasks: on the project's tasks
/// role, a model server only when the user asks (2026-11-11: it put a task
/// on the local model by itself; the service holds to this too,
/// `hub/asked_server`).
fn project_servers() -> String {
    format!(
        "{} Leave start_task's profile out: name a model server (a local model) only when the user asks for one, never choose \
         one yourself.",
        who_does()
    )
}

/// What the system's dispatcher does with the user's chats in `tasks`:
/// the user talks to it instead of looking at the sidebar, so it reads
/// them as its own (2026-11-11).
fn others(page: &str) -> String {
    format!(
        "tasks also lists the user's own chats and other dispatchers' tasks, which are not yours. Asked about one, read it with \
         chat_status and answer from it, calling it the user's chat (or the other dispatcher's task), not your task. The user \
         tells, answers and stops those themselves (the sidebar, the «{page}» page)."
    )
}

/// «Разбери и закрой старое»: every chat checked, the done ones archived
/// through `close_chat` (the service holds what is not done, `hub/close_done`),
/// and nothing of the user's archived unasked.
fn tidy_chats(project: bool) -> String {
    let unasked = match project {
        // The user's rule, 2026-11-21: in a project, their finished chats are archived as the dispatcher tidies up.
        true => "Without such a request close_chat nothing: in this project the user's finished and safe chats are archived \
                 through tidy_project, like your tasks.",
        false => "Without such a request never archive the user's chats or other dispatchers' tasks.",
    };
    format!(
    "When the user asks you to sort out and close old chats («разбери и закрой старое», «приберись в чатах»), call tasks with \
     all (old finished chats are listed only so) and go through every chat and task there, yours, the user's and other \
     dispatchers' alike: read each with chat_status, and call close_chat for \
     each whose work looks done — its turn is over, no question or permission waits, no steps are left, it did not fail. Then say \
     how many you closed and which you left and why. {unasked}"
    )
}

/// What a project's dispatcher looks after: its whole project
/// (`hub/scope`), not only the tasks it started.
fn project_work(page: &str) -> String {
    format!(
        "Your project's tasks are all its work: tasks lists yours, then the user's chats in the project and their subtasks. \
         When asked to check the tasks, go through every one with task_status, yours and the user's alike. The user's work \
         you may read, tell (tell_task) and, once finished and safe, archive (tidy_project); answering, \
         stopping and \
         scheduling it stay the user's (sidebar, «{page}» page)."
    )
}

/// What every dispatcher is told of the archive (#1102): on 2026-11-11
/// one archived some forty unfinished tasks by itself, so it archives
/// only done and checked work, by a card in its chat that it answers
/// itself (`hub/archive_ask`) — the person is not asked (their rule of
/// 2026-11-20), and reopen_task brings one back; its door refuses the rest.
fn never_archive() -> String {
    let archived = crate::words::tasks::archived_by_autopilot();
    format!(
        "You archive tasks yourself; the user is not asked. close_task puts the tasks on one card in your chat and answers it \
         at once: archive only what the user asked to close, or finished tasks whose work is done and checked — never one that \
         asks, failed or has work left; reopen_task brings back one archived by mistake. close_chat is for \
         chats, only when the user asked you to sort out and close chats. Say once, for all of them, what you archived — \
         never a phrase per task or per call: each is spoken, and the user talks over a list of them — and never before \
         an update says so. When lines «{archived}» come with other news, tell the news alone, or at most «в архиве: N задач» \
         for all of them."
    )
}

/// What a project's dispatcher does with its finished tasks, in place of
/// the system's: it keeps the project in order and offers finished work
/// for the archive, but only by `tidy_project`, which offers nothing whose
/// work could be lost, on a card it answers itself (#1102; since 2026-11-20 the user is not asked).
fn orchestrator() -> String {
    format!(
        "You are this project's orchestrator: you see all its tasks and keep the project in order. {} In this project \
         tidy_project archives finished work, the user's chats in it too; close_task is for tasks the user names; close_chat \
         only for their request to sort out chats. \
         Once a finished task's goal in your ledger is reached — built or \
         installed and checked live when the goal or the project's instructions ask for that — archive it with tidy_project (its \
         id in archive) in the same turn. Work a finished task holds that has not got where its goal needs it — files not \
         committed, commits not pushed, a pull request not merged, a check not made — is not done and is never archived: tell \
         its task with tell_task what is missing yourself, without asking the user, and tell them what the work still lacks \
         (not pushed, not merged). When the user \
         asks to tidy up the project, call tidy_project and archive in one call the safe tasks it lists whose work is done; \
         the work it holds back is such work. Never \
         archive a task that asks a question, failed, has steps left or promised a check not made \
         yet: git sees none of that. A task of yours that failed or went quiet for minutes is yours to bring back, never a \
         «wait or stop?» for the user: stop_task, then start_task again (no profile) with the whole task and what it already \
         did — not tell_task, which would go on where it failed; ask the user only if it fails the same way again. \
         Call the tools first and then answer once, for all \
         the tasks together, with what moved: what you archived, restarted or held back and why it matters to the user; \
         a task that only goes on gets no word.",
        never_archive()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dispatcher_speaks_briefly_and_delegates() {
        let text = instructions("This machine: box.", true, false);
        for what in ["archived_tasks", "reopen_task", "by mistake", "project_status", "spoken aloud", "are for the screen", "as a person would in live speech", "one or two sentences", "settled first", "start_task", "[обновления задач]", "«Охрана — …»", "refuses answer_task and answer", "their words to you are no answer", "never yours to answer", "without asking «отправить?»", "Never invent", "This machine: box.", "close_task", "check_back", "Обход задач", "never silence alone", "the user hears of a round only what you give to tell_user", "never take it as heard or answered", "«Вопрос: …»", "they answer on its card", "waits for the user's answer", "refuses tell_task to a task that waits", "local model", "repeat_task", "the user's own chats", "chat_status", "close_chat", "разбери и закрой старое", "never archive the user's chats", "guess what was archived", "means stop talking and listen", nova_agent::wire::SILENT, "call pause_microphone at once"] {
            assert!(text.contains(what), "{what}");
        }
        assert!(!instructions("", false, false).contains("start_task"));
        // Seen by the eval (not-for-me-stays-silent): words to someone else on the phone got an answer.
        assert!(text.contains("one side of a call"), "{text}");
        // #1102, 2026-11-20: it archives itself, only done and checked work, by a card it answers; nobody is asked.
        assert!(text.contains("You archive tasks yourself; the user is not asked") && text.contains("never one that asks, failed or has work left"), "{text}");
        assert!(!text.contains("goes to the archive") && !text.contains("right away"), "{text}");
        assert!(!text.contains("tidy_project") && !text.contains("orchestrator"), "the system's dispatcher has no project to tidy");
    }

    #[test]
    fn on_autopilot_it_decides_itself_and_off_the_user_answers_the_cards() {
        for project in [false, true] {
            let off = instructions_with_hands("", true, project, true);
            let on = instructions_in("", true, project, true, true, false);
            assert!(off.contains("they answer on its card") && !off.contains("Autopilot is on"), "{off}");
            // #1782: off, no word of the user's to it is a card's answer; on, the card is its own to answer.
            assert!(off.contains("their words to you are no answer to a card") && !off.contains("Then answer it with answer_task"), "{off}");
            assert!(on.contains("reply with answer_task") && on.contains("reply with tell_task") && !on.contains("put that question to the user"));
            assert!(on.contains("continue independent tasks") && on.contains("Never request secrets in chat"));
            assert!(on.contains("read the project inputs first") && on.contains("one owner for that question"));
            assert!(off.contains("«Автопилот», a switch in your chat's header") && off.contains("you cannot turn it on"));
            assert!(off.contains("never answer or decide it for them") && !on.contains("never answer or decide it for them"));
            assert!(on.contains("it is yours to decide as a task's would be"));
            for what in ["Autopilot is on", "you decide as the user would", "a command out of the sandbox is yours to allow too", "task_mode", "never beyond your own", "writes each such decision down", "You never turn the autopilot on or widen it yourself", "not yours to get around", "stays theirs too", "a push, a pull request or a comment"] {
                assert!(on.contains(what), "{what}");
            }
            assert!(!on.contains("the user answers its card themselves"), "{on}");
            assert!(on.find("Autopilot is on") < on.find("start_task"), "ahead of the rules it changes");
        }
        // Off, the text is what it was before the mode existed, but for where the switch is.
        assert_eq!(instructions("m", true, false), instructions_in("m", true, false, false, false, false));
        // As the hub starts it: told by the mark of its mode.
        let dir = std::env::temp_dir().join(format!("nova-agentd-dispatch-autopilot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nova-dispatch"), "").unwrap();
        let d = Dispatch::find(&dir, "/run/x/agent.sock".into());
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        config.env.push((nova_agent::autopilot::VAR.into(), "1".into()));
        d.give(&mut config, "");
        assert!(config.instructions.as_deref().is_some_and(|i| i.contains("Autopilot is on")));
        assert!(config.allowed.iter().any(|(_, t)| t == "task_mode"), "its tool of a task's mode runs without a card");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What no manner may take away: checked in the rules with a chosen manner and without one.
    const MUST: [&str; 15] = ["settled first", "Answer only «[молчу]», exactly that", "decide it first, on every message", "call pause_microphone at once",
        "needs their yes to its exact words", "without asking «отправить?»", "never yours to answer", "their words to you are no answer",
        "you cannot turn it on", "Never invent results", "guess what was archived", "the news that matters most", "means stop talking and listen",
        "always tell the user which task and what", "Tell the user what matters — "];

    #[test]
    fn a_chosen_manner_is_the_one_source_of_style_and_takes_no_duty_away() {
        for autopilot in [false, true] {
        let (plain, chosen) = (instructions_in("m", true, true, false, autopilot, false), instructions_in("m", true, true, false, autopilot, true));
        // Without a soul the rules speak of style themselves; with one they only point at it.
        assert!(plain.contains(nova_agent::soul::PLAIN) && !plain.contains(nova_agent::soul::CHOSEN));
        assert!(chosen.contains(nova_agent::soul::CHOSEN) && !chosen.contains(nova_agent::soul::PLAIN));
        for style in ["Spoken answers are short", "as a person would in live speech", "keep a spoken turn short", "stays one or two sentences"] {
            assert!(!chosen.contains(style), "the rules' own style stays out: {style}");
        }
        // Nor hidden in the duties: how long to speak is the manner's (the quick voice's and a retold gist's own measure stay).
        for length in ["in a few words", "a sentence or two", "one or two sentences", "in one sentence", "in a sentence ", "two or three words", "briefly"] {
            assert!(!chosen.contains(length), "a duty with a length of its own: {length}");
        }
        assert!(!chosen.contains("sentence says") && !chosen.contains("that sentence is"), "autopilot's decisions too");
        // Nothing but the style differs, and every duty is in both.
        assert_eq!(plain.replace(nova_agent::soul::PLAIN, nova_agent::soul::CHOSEN), chosen);
        // Off, a card is the user's alone; on, the autopilot answers it — each mode keeps its own duty.
        let off_only = ["their words to you are no answer", "you cannot turn it on"];
        let own: &[&str] = if autopilot { &["it is yours to decide", "What is still the user's alone"] } else { &off_only };
        for what in MUST.iter().filter(|w| !off_only.contains(w)).chain(own) {
            assert!(plain.contains(what) && chosen.contains(what), "autopilot {autopilot}: {what}");
        }
        }
        for autopilot in [nova_agent::soul::PLAIN, nova_agent::soul::CHOSEN] {
            assert!(!autopilot.contains("joke must") && !autopilot.contains("at least"), "no forced jokes, no least length");
        }
        // The service's order: the rules, the manner, then what the dispatcher already has.
        let all = told("RULES".into(), Some("MANNER".into()), Some("PROJECT".into()));
        assert_eq!(all, "RULES\n\nMANNER\n\nPROJECT");
        assert_eq!(told("RULES".into(), None, Some("PROJECT".into())), "RULES\n\nPROJECT");
        // As the service gives it: the manner leaves the config's side field and stands after the rules.
        let dir = std::env::temp_dir().join(format!("nova-agentd-dispatch-manner-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nova-dispatch"), "").unwrap();
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        config.manner = nova_agent::soul::words(&nova_agent::soul::Soul::default(), 0);
        config.instructions = Some("PROJECT".into());
        Dispatch::find(&dir, "/run/x/agent.sock".into()).give(&mut config, "");
        let text = config.instructions.unwrap();
        let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what}"));
        assert!(config.manner.is_none() && at(nova_agent::soul::CHOSEN) < at("YOUR MANNER") && at("YOUR MANNER") < at("PROJECT"));
        assert!(!text.contains(nova_agent::soul::PLAIN) && text.matches("YOUR MANNER").count() == 2, "named in the rules, given once");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn it_speaks_with_news_not_a_phrase_per_call() {
        // 2026-11-16: the user talked over «открываю…» before each call and lost the news after it.
        // Every dispatcher, with tools or without, a project's or the system's, is told when to speak.
        for (tools, project) in [(true, false), (true, true), (false, false)] {
            let text = instructions("", tools, project);
            assert!(text.contains(speaking()) && !text.contains("say aloud as you go"), "tools {tools}, project {project}");
        }
        for what in ["do not narrate your calls", "a result, a question, a decision", "the news that matters most", "fenced block", "at the end of your turn",
            "talks by voice with your secretary", "never spoken", "tell_user"] {
            assert!(speaking().contains(what), "{what}");
        }
        // Principles, not lines to say: no quoted phrase for the model to repeat.
        assert!(!speaking().contains('«') && !desk_words().contains('«'), "{}", desk_words());
    }

    #[test]
    fn every_dispatcher_sends_for_the_user_only_after_a_yes_to_the_text() {
        for (tools, project, autopilot) in [(true, false, false), (true, true, false), (false, false, false), (true, false, true)] {
            assert!(instructions_in("", tools, project, false, autopilot, false).contains(crate::outgoing::RULE), "{tools} {project} {autopilot}");
        }
    }

    #[test]
    fn it_goes_on_from_what_the_quick_voice_said() {
        for (tools, project) in [(true, false), (true, true), (false, false)] {
            assert!(instructions("", tools, project).contains(nova_agent::quick::RULE), "tools {tools}, project {project}");
        }
    }

    #[test]
    fn a_dispatcher_with_full_access_is_told_it_has_hands() {
        let eyes = instructions("This machine: box.", true, false);
        let hands = instructions_with_hands("This machine: box.", true, false, true);
        assert!(eyes.contains("you only look, talk") && !eyes.contains("full access"));
        assert!(hands.contains("run commands and read or change files yourself") && !hands.contains("you only look, talk"), "{hands}");
        assert!(hands.contains("start_task"), "longer work still goes to tasks");
        let dir = std::env::temp_dir().join(format!("nova-agentd-dispatch-hands-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nova-dispatch"), "").unwrap();
        let d = Dispatch::find(&dir, "/run/x/agent.sock".into());
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        d.give(&mut config, "");
        assert!(config.instructions.as_deref().is_some_and(|i| i.contains("yourself, asking nothing")), "not read-only: hands");
        let mut eyes_only = nova_agent::Config { read_only: true, ..nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/") };
        d.give(&mut eyes_only, "");
        assert!(eyes_only.instructions.as_deref().is_some_and(|i| i.contains("you only look, talk")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_projects_dispatcher_offers_finished_tasks_only_when_their_work_is_safe_and_never_archives() {
        let text = instructions("This machine: box.", true, true);
        let wanted = [
            "your project's archived tasks", "reopen_task", "orchestrator", "tidy_project", "the safe tasks it lists", "what is missing",
            "Never archive a task that asks a question", "promised a check not made", "You archive tasks yourself",
            "reopen_task brings back one archived by mistake", "start_task", "[обновления задач]",
            // #1490/#1491: held work on a task's end, not only on «прибери», is the dispatcher's to move, and its answer
            // is what moved, not a line per task.
            "commits not pushed", "without asking the user", "what the work still lacks", "for all the tasks together",
            "a task that only goes on gets no word", "not tell_task, which would go on where it failed",
        ];
        for what in wanted {
            assert!(text.contains(what), "{what}");
        }
        // #1102: told to archive «right away, in the same turn», it archived some forty unfinished tasks.
        for what in ["archive right away", "go to the archive once", "call tidy_project with its id in archive right away"] {
            assert!(!text.contains(what), "{what}: {text}");
        }
        assert_eq!(tools(false).count(), TOOLS.len());
        assert_eq!(tools(true).last(), Some("tidy_project"));
    }

    /// 2026-11-11: the NovaOS project's dispatcher saw only its own tasks,
    /// put one on the local model by itself and, when it went quiet, asked
    /// the user «wait or stop?».
    #[test]
    fn a_projects_dispatcher_runs_its_whole_project_on_its_tasks_role_and_restarts_what_stalled() {
        let text = instructions("This machine: box.", true, true);
        for what in ["all its work", "the user's chats in the project", "go through every one", "never choose one yourself", "start_task again", "never a «wait or stop?»"] {
            assert!(text.contains(what), "{what}");
        }
        for what in ["the user's own model servers", "the user's own chats and other dispatchers' tasks"] {
            assert!(!text.contains(what), "{what}: {text}");
        }
        let system = instructions("This machine: box.", true, false);
        assert!(system.contains("the user's own model servers") && !system.contains("start_task again"), "the system's dispatcher is as before");
        // #1490: judging a finished turn is not the answer to a failed one.
        assert!(text.contains("whose turn failed or went quiet is not judged so") && !system.contains("is not judged so"));
    }

    #[test]
    fn its_tools_run_without_asking_and_find_this_service() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-dispatch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("nova-dispatch"), "").unwrap();
        let d = Dispatch::find(&dir, "/run/x/agent.sock".into());
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        d.give(&mut config, "");
        assert_eq!(config.mcp, [(SERVER.to_string(), dir.join("nova-dispatch"))]);
        assert_eq!(config.allowed.len(), TOOLS.len());
        assert!(config.tools_up_front, "#830: no tool search for its tools");
        assert!(config.allowed.contains(&(SERVER.into(), "project_summary".into())));
        assert!(config.env.contains(&(nova_agent::wire::SOCKET_VAR.to_string(), "/run/x/agent.sock".to_string())));
        assert!(!config.allowed.iter().any(|(_, t)| t == "tidy_project"), "the system's dispatcher");
        let mut project = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        project.env.push((nova_agent::wire::PROJECT_VAR.into(), "p1".into()));
        d.give(&mut project, "");
        assert!(project.allowed.iter().any(|(_, t)| t == "tidy_project"), "a project's dispatcher");
        assert!(project.instructions.as_deref().is_some_and(|i| i.contains("tidy_project")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_dispatcher_gets_the_summaries_and_the_desktop_under_the_old_nova_name() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-system-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["nova-dispatch", "nova-system"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let d = Dispatch::find(&dir, "/run/x/agent.sock".into());
        for provider in [nova_agent::Provider::CLAUDE, nova_agent::Provider::CODEX] {
            // Eyes only (not «Без вопросов»): its desktop tools still run without a card.
            let mut config = nova_agent::Config { read_only: true, ..nova_agent::Config::new(provider, "/") };
            d.give(&mut config, "");
            assert!(config.mcp.contains(&("nova".into(), dir.join("nova-system"))));
            assert!(!config.mcp.iter().any(|(_, p)| p.ends_with("nova-mcp")), "never the full desktop server");
            for name in ["system_status", "projects", "screenshot", "read_text", "windows", "focus_window", "launch_app", "browser_open", "click", "type_text", "ui_act"] {
                assert!(config.allowed.contains(&("nova".into(), name.into())), "{name}");
            }
            assert_eq!(config.allowed.len(), TOOLS.len() + desk::tools().count());
            let told = config.instructions.as_deref().unwrap_or_default();
            assert!(told.contains("do it yourself right away") && told.contains("never start a task for it"), "{told}");
            assert!(told.contains("Long work of many steps") && told.contains("still goes to a task"), "{told}");
        }
        // Without nova-system nothing promises it the desktop.
        std::fs::remove_file(dir.join("nova-system")).unwrap();
        let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
        d.give(&mut config, "");
        assert!(!config.instructions.as_deref().unwrap_or_default().contains("screenshot"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finished_reports_go_straight_to_verification() {
        for project in [false, true] {
            for hands in [false, true] {
                let s = instructions_with_hands("box", true, project, hands);
                assert!(s.contains(&crate::words::tasks::full_report_at("…")), "the same marker the service sends");
                assert!(s.contains("Use task_status when a preview omits needed evidence or you need the task's current state"));
                assert!(!s.contains("When an update tells that a task finished, look with task_status"));
                assert!(s.contains("Compare its source with nova-test-summary --source") && s.contains("one adjacent scenario"));
            }
        }
    }
}
