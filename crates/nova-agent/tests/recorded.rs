// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Real sessions recorded from Claude Code 2.1.310 and Codex 0.164 (paths
//! and accounts scrubbed). The same two requests were sent to both: "create
//! hello.txt containing hi, then say done", then "run ls and count the
//! files"; every permission request was allowed. Two more show edits and
//! plans: Claude Code with its task tools (`claude-plan.jsonl`: a plan of
//! three steps, a file written, then edited) and Codex patching a file
//! twice (`codex-edits.jsonl`). Claude Code 2.1.311 with
//! `--forward-subagent-text --replay-user-messages` and file checkpoints:
//! a background command and a background subagent, both stopped
//! (`claude-subagents.jsonl`); a plan accepted from plan mode, then a
//! subagent run to its end (`claude-plan-mode.jsonl`). Claude Code 2.1.319
//! published with Remote Control (`claude-remote-control.jsonl`, 2026-11-14):
//! started again at its entry, it took the message another client had sent
//! there while it slept and answered it. Claude Code 2.1.319 resumed after
//! a kill left a background command running (2026-11-17, #1806): with no
//! message (`claude-resume-idle.jsonl`, as `remote_keep` starts it) and
//! with one sent at once (`claude-resume-said.jsonl`, #1147).

use nova_agent::{Autonomy, ChangeKind, ClaudeProtocol, CodexProtocol, Config, Event, JobKind, JobState, PlanStatus, Protocol, Provider, Tool};

fn replay(protocol: &mut dyn Protocol, recording: &str) -> Vec<Event> {
    protocol.hello();
    recording.lines().flat_map(|line| protocol.read(line).events).collect()
}

/// The events a window cares about, with streamed text joined per turn.
#[derive(Debug, PartialEq)]
enum Seen {
    Started,
    Turn,
    Text(String),
    Tool(String),
    Approval(String),
    Finished(bool),
    Done(bool),
    /// A plan: its steps done of all.
    Plan(usize, usize),
}

fn digest(events: &[Event]) -> Vec<Seen> {
    let mut out = Vec::new();
    for e in events {
        let seen = match e {
            Event::Started { .. } => Seen::Started,
            Event::TurnStarted => Seen::Turn,
            Event::Text { delta, .. } => {
                if let Some(Seen::Text(t)) = out.last_mut() {
                    t.push_str(delta);
                    continue;
                }
                Seen::Text(delta.clone())
            }
            Event::ToolStarted { tool, .. } => Seen::Tool(tool.summary()),
            Event::Approval(a) => Seen::Approval(a.tool.summary()),
            Event::ToolFinished { ok, .. } => Seen::Finished(*ok),
            Event::TurnFinished { ok, .. } => Seen::Done(*ok),
            Event::Plan { items } => Seen::Plan(items.iter().filter(|i| i.status == PlanStatus::Done).count(), items.len()),
            Event::Thinking { .. } | Event::ToolOutput { .. } | Event::Limits(_) | Event::Error(_) | Event::Exited { .. } => continue,
            Event::Sub { .. } | Event::Job(_) | Event::Mode { .. } | Event::Checkpoint { .. } | Event::Rewound(_) => continue,
            Event::Context(_) | Event::Compacted | Event::Mcp { .. } | Event::Limited { .. } | Event::Lost { .. } | Event::Mended { .. } => continue,
            Event::Commands { .. } | Event::McpDone { .. } | Event::Installed(_) => continue,
            Event::Published(_) | Event::RemoteDown(_) | Event::Bridged { .. } | Event::Withdrawn { .. } | Event::Shots { .. } | Event::Dropped { .. } => continue,
            Event::Instructed(_) | Event::Stalled => continue,
        };
        out.push(seen);
    }
    out
}

#[test]
fn claude_session() {
    let events = replay(&mut ClaudeProtocol::new(), include_str!("fixtures/claude.jsonl"));
    assert!(matches!(&events[0], Event::Started { session, model, cwd } if session == "00000000-0000-4000-8000-000000000475" && model == "claude-haiku-5-5" && cwd == "/home/dev/demo"));
    assert_eq!(
        digest(&events),
        [
            Seen::Started,
            Seen::Turn,
            Seen::Tool("Edit /home/dev/demo/hello.txt".into()),
            Seen::Approval("Edit /home/dev/demo/hello.txt".into()),
            Seen::Finished(true),
            Seen::Text("done".into()),
            Seen::Done(true),
            Seen::Turn,
            Seen::Tool(r#"$ ls && echo "---" && ls | wc -l"#.into()),
            Seen::Finished(true),
            Seen::Text("There is 1 file in the directory: `hello.txt`, which I created earlier.".into()),
            Seen::Done(true),
        ]
    );
    let limits = events.iter().find_map(|e| if let Event::Limits(l) = e { Some(l) } else { None }).expect("limits");
    assert_eq!((limits.window.as_str(), limits.used_percent.round()), ("seven_day", 83.0));
}

#[test]
fn codex_session() {
    let mut protocol = CodexProtocol::new(&Config::new(Provider::CODEX, "/home/dev/demo"));
    let events = replay(&mut protocol, include_str!("fixtures/codex.jsonl"));
    assert_eq!(
        digest(&events),
        [
            Seen::Started,
            Seen::Turn,
            Seen::Text("I’ll create `hello.txt` with `hi`.\n".into()),
            Seen::Tool("$ printf 'hi\\n' > hello.txt".into()),
            Seen::Approval("$ printf 'hi\\n' > hello.txt".into()),
            Seen::Finished(true),
            Seen::Text("done".into()),
            Seen::Done(true),
            Seen::Turn,
            Seen::Text("I’ll run `ls` and count the files.\n".into()),
            Seen::Tool("$ ls".into()),
            Seen::Approval("$ ls".into()),
            Seen::Finished(true),
            Seen::Text("There is 1 file: `hello.txt`.".into()),
            Seen::Done(true),
        ]
    );
    let output = events.iter().find_map(|e| match e {
        Event::ToolFinished { output, .. } if !output.is_empty() => Some(output.as_str()),
        _ => None,
    });
    assert_eq!(output, Some("hello.txt\n"));
    assert!(events.iter().any(|e| matches!(e, Event::Limits(l) if l.window == "10080m")));
}

#[test]
fn both_agents_describe_a_shell_command_the_same_way() {
    let claude = replay(&mut ClaudeProtocol::new(), include_str!("fixtures/claude.jsonl"));
    let codex = replay(&mut CodexProtocol::new(&Config::new(Provider::CODEX, "/home/dev/demo")), include_str!("fixtures/codex.jsonl"));
    let commands = |events: &[Event]| events.iter().filter(|e| matches!(e, Event::ToolStarted { tool: Tool::Command { .. }, .. })).count();
    assert!(commands(&claude) >= 1 && commands(&codex) >= 1);
}

/// Claude Code 2.1.310 with `CLAUDE_CODE_ENABLE_TODO_TOOLS=1`: three
/// TaskCreate calls, TaskUpdate as it goes, a Write and an Edit.
#[test]
fn claude_plan_and_edits() {
    let events = replay(&mut ClaudeProtocol::new(), include_str!("fixtures/claude-plan.jsonl"));
    let seen: Vec<Seen> = digest(&events).into_iter().filter(|s| matches!(s, Seen::Plan(..) | Seen::Tool(_))).collect();
    assert_eq!(
        seen,
        [
            Seen::Tool("ToolSearch".into()),
            Seen::Plan(0, 1),
            Seen::Plan(0, 2),
            Seen::Plan(0, 3),
            Seen::Plan(0, 3),
            Seen::Tool("Edit /home/dev/demo/hello.txt".into()),
            Seen::Plan(1, 3),
            Seen::Plan(1, 3),
            Seen::Tool("Edit /home/dev/demo/hello.txt".into()),
            Seen::Plan(2, 3),
            Seen::Plan(3, 3),
        ]
    );
    let last = events.iter().rev().find_map(|e| if let Event::Plan { items } = e { Some(items) } else { None }).unwrap();
    assert_eq!(last[1].text, "Change \"hi\" to \"hello\" in hello.txt");
    assert!(!events.iter().any(|e| matches!(e, Event::ToolStarted { tool: Tool::Other { name, .. }, .. } if name.starts_with("Task"))), "no cards for the plan's tools");
    let files: Vec<_> = events.iter().filter_map(|e| if let Event::ToolStarted { tool: Tool::Edit { files, .. }, .. } = e { Some(&files[0]) } else { None }).collect();
    assert_eq!((files[0].kind, files[0].hunks.as_str()), (ChangeKind::Write, "@@ -0,0 +1,1 @@\n+hi\n"));
    assert_eq!((files[1].kind, files[1].hunks.as_str()), (ChangeKind::Update, "@@ -1,1 +1,1 @@\n-hi\n+hello\n"));
    let finished = events.iter().filter(|e| matches!(e, Event::ToolFinished { .. })).count();
    assert_eq!(finished, 3, "only the results of the search and the edits");
}

/// Codex 0.164 patching a file twice (`apply_patch`): a new file comes as
/// its text, an update as hunks.
#[test]
fn codex_file_changes() {
    let mut protocol = CodexProtocol::new(&Config::new(Provider::CODEX, "/home/dev/demo"));
    let events = replay(&mut protocol, include_str!("fixtures/codex-edits.jsonl"));
    let files: Vec<_> = events.iter().filter_map(|e| if let Event::ToolStarted { tool: Tool::Edit { files, .. }, .. } = e { Some(&files[0]) } else { None }).collect();
    assert_eq!(files.len(), 2);
    assert_eq!((files[0].path.as_str(), files[0].kind, files[0].hunks.as_str()), ("/home/dev/demo/a.txt", ChangeKind::Add, "@@ -0,0 +1,1 @@\n+hi\n"));
    assert_eq!((files[1].kind, files[1].hunks.as_str(), files[1].added, files[1].removed), (ChangeKind::Update, "@@ -1 +1,2 @@\n-hi\n+hello\n+world\n", 2, 1));
    assert_eq!(digest(&events).iter().filter(|s| matches!(s, Seen::Finished(true))).count(), 2);
}

fn jobs(events: &[Event]) -> Vec<&nova_agent::Job> {
    events.iter().filter_map(|e| if let Event::Job(j) = e { Some(j) } else { None }).collect()
}

/// The steps of the subagent started by call `parent`.
fn sub_tools<'a>(events: &'a [Event], parent: &str) -> Vec<&'a Tool> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Sub { parent: p, event } if p == parent => match &**event {
                Event::ToolStarted { tool, .. } => Some(tool),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn claude_background_command_and_subagent_stopped() {
    let events = replay(&mut ClaudeProtocol::new(), include_str!("fixtures/claude-subagents.jsonl"));
    // Every message of the user is a checkpoint; the CLI's own news to the agent is not.
    let checkpoints: Vec<&str> = events.iter().filter_map(|e| if let Event::Checkpoint { id } = e { Some(id.as_str()) } else { None }).collect();
    assert_eq!(checkpoints, ["00000000-0000-4000-8000-000000000209", "00000000-0000-4000-8000-000000000260", "00000000-0000-4000-8000-000000000379"]);
    let call = events
        .iter()
        .find_map(|e| match e {
            Event::ToolStarted { id, tool } if tool.subagent().is_some() => Some((id.clone(), tool.subagent().unwrap().description.to_string())),
            _ => None,
        })
        .expect("the subagent's call");
    assert_eq!(call.1, "Read a.txt contents");
    let jobs = jobs(&events);
    let bash: Vec<_> = jobs.iter().filter(|j| j.id == "id_demo0012").collect();
    assert_eq!((bash[0].kind, bash[0].state, bash[0].title.as_str()), (JobKind::Command, JobState::Running, "Sleep 300 seconds then echo hi"));
    assert_eq!(bash.last().unwrap().state, JobState::Stopped, "stopped by stop_task");
    let agent: Vec<_> = jobs.iter().filter(|j| j.kind == JobKind::Agent).collect();
    assert_eq!(agent[0].call.as_deref(), Some(call.0.as_str()), "the job is the call's");
    assert_eq!((agent.last().unwrap().state, agent.iter().map(|j| j.steps).max()), (JobState::Stopped, Some(1)));
    assert_eq!(sub_tools(&events, &call.0), [&Tool::Read { path: "/home/dev/demo/a.txt".into() }], "its step, under its call");
    assert!(events.contains(&Event::Mode { mode: Autonomy::AcceptEdits }) && events.contains(&Event::Mode { mode: Autonomy::Plan }), "the modes init told");
    assert!(!digest(&events).iter().any(|s| matches!(s, Seen::Tool(t) if t.contains("a.txt") && t.starts_with("Read"))), "the subagent's read is not the agent's");
}

#[test]
fn claude_plan_accepted_then_a_subagent_to_its_end() {
    let config = Config { autonomy: Autonomy::Plan, ..Config::new(Provider::CLAUDE, "/home/dev/demo") };
    let events = replay(&mut ClaudeProtocol::of(&config), include_str!("fixtures/claude-plan-mode.jsonl"));
    let plan = events.iter().find_map(|e| if let Event::Approval(a) = e { a.tool.plan() } else { None }).expect("the plan handed over");
    assert!(plan.starts_with("# Plan: append \"two\" to a.txt"), "{plan}");
    assert!(events.contains(&Event::Mode { mode: Autonomy::AcceptEdits }), "out of plan mode as accepted");
    let call = events.iter().find_map(|e| match e {
        Event::ToolStarted { id, tool } if tool.subagent().is_some() => Some(id.clone()),
        _ => None,
    });
    let call = call.expect("the subagent's call");
    let job = jobs(&events).into_iter().rfind(|j| j.call.as_deref() == Some(&call)).expect("its job").clone();
    assert_eq!((job.state, job.steps, job.kind), (JobState::Done, 1, JobKind::Agent));
    assert!(matches!(sub_tools(&events, &call)[..], [Tool::Command { .. }]));
    let said: String = events
        .iter()
        .filter_map(|e| match e {
            Event::Sub { parent, event } if *parent == call => match &**event {
                Event::Text { delta, .. } => Some(delta.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(said.starts_with('2'), "its text, forwarded: {said}");
    let finished = events.iter().any(|e| matches!(e, Event::ToolFinished { id, ok: true, .. } if *id == call));
    assert!(finished, "the call ends when the subagent hands back");
}

/// What Claude Code 2.1.319 offers after `/`, as its `initialize` answer
/// and `init` said it (recorded 2026-11-12, #1269): every skill and command
/// with its words, not only the project's files.
#[test]
fn claude_says_what_it_offers() {
    let events = replay(&mut ClaudeProtocol::new(), include_str!("fixtures/claude-commands.jsonl"));
    let commands = events.iter().find_map(|e| if let Event::Commands { commands } = e { Some(commands) } else { None }).expect("told");
    let named = |n: &str| commands.iter().find(|c| c.name == n).unwrap_or_else(|| panic!("{n} in {commands:?}"));
    assert!(commands.len() > 90, "{}", commands.len());
    assert!(!named("engineering:code-review").builtin && named("engineering:code-review").about.starts_with("(engineering)"));
    assert!(named("simplify").builtin && named("loop").builtin && named("mcp").builtin);
    assert!(named("docx").aliases.iter().any(|a| a == "anthropic-skills:docx"));
    assert!(named("doctor").terminal && !named("compact").terminal);
    assert!(!commands.iter().any(|c| c.name.starts_with("__")));
}

#[test]
fn claude_published_takes_a_message_written_in_the_app_while_it_slept() {
    let mut config = Config::new(Provider::CLAUDE, "/home/dev/probe");
    config.publish = Some(nova_agent::publish::Publish::at("NovaOS проба", Some(&nova_agent::publish::Link { bridge: "cse_demo0001".into(), ..Default::default() })));
    let mut protocol = ClaudeProtocol::of(&config);
    let hello = protocol.hello();
    assert_eq!(hello.len(), 2, "initialize, then publish");
    assert!(hello[1].contains(r#""reattach_session_id":"cse_demo0001""#), "{}", hello[1]);
    let events: Vec<Event> = include_str!("fixtures/claude-remote-control.jsonl").lines().flat_map(|l| protocol.read(l).events).collect();
    let published = events.iter().find_map(|e| match e { Event::Published(l) => Some(l.clone()), _ => None }).expect("published");
    assert_eq!((published.bridge.as_str(), published.url.as_str()), ("cse_demo0001", "https://example.org/code/session_demo0001"));
    let said = events.iter().find_map(|e| match e { Event::Bridged { text, peer } => Some((text.clone(), *peer)), _ => None }).expect("the app's message");
    assert!(said.0.contains("Ответь одним словом: спящий") && said.1, "{said:?}");
    assert_eq!(digest(&events), [Seen::Started, Seen::Turn, Seen::Text("спящий".into()), Seen::Done(true)]);
    assert!(!events.iter().any(|e| matches!(e, Event::Error(_))), "nothing of it is an error: {events:?}");
}

/// Started again with nothing to answer, the CLI tells the end of a job its
/// last session left and writes an empty `result`: no turn of the chat's
/// begins, so none is left «working» (#1806).
#[test]
fn claude_resumed_with_no_message_begins_no_turn() {
    let events = replay(&mut ClaudeProtocol::new(), include_str!("fixtures/claude-resume-idle.jsonl"));
    assert_eq!(digest(&events), [Seen::Started], "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::TurnStarted | Event::TurnFinished { .. })), "{events:?}");
}

/// The same with a message sent at once: the empty `result` is not its
/// answer, the turn after it is (#1147).
#[test]
fn claude_resumed_with_a_message_answers_it_once() {
    let mut protocol = ClaudeProtocol::new();
    protocol.hello();
    protocol.say("Reply only: ok");
    let events: Vec<Event> = include_str!("fixtures/claude-resume-said.jsonl").lines().flat_map(|l| protocol.read(l).events).collect();
    assert_eq!(digest(&events), [Seen::Started, Seen::Turn, Seen::Text("ok".into()), Seen::Done(true)], "{events:?}");
    assert_eq!(events.iter().filter(|e| matches!(e, Event::TurnFinished { .. })).count(), 1, "{events:?}");
}
