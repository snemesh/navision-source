// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's steps as the user reads them: tool calls in a row between
//! two things the agent or the user said fold into one line — «3 команды ·
//! lsblk, wipefs» with how many went well and how many failed — that opens
//! to the cards. What a step does is told in words (`label`: «Снимок
//! экрана», not `nova · screenshot`), the agent's own bookkeeping
//! (`ToolSearch`) is not shown, and a failure reads as what went wrong
//! («sudo не получил пароль»), its raw output a click away.

use crate::words::steps as w;
use nova_brain::{cmdline, tool_failure, Entry, Event, Item, Tool};
use std::collections::{HashMap, HashSet};

/// Where an entry of the transcript stands among the steps.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Place {
    /// The first step of a run: the run's line, and the step's card too
    /// when the run is open.
    Head(Run),
    /// A later step: its card shows only while the run is open.
    Member { open: bool },
    /// A step the user has no use for: nothing is shown.
    Hidden,
}

/// A run of steps as its line shows it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Run {
    /// What opens and folds it in `BrainApp::expanded`.
    pub key: String,
    pub text: String,
    pub steps: usize,
    pub failed: usize,
    /// Some step still runs.
    pub running: bool,
    pub open: bool,
    /// What went wrong, in words, for the line under a folded run.
    pub failure: Option<String>,
    /// The single step's tool when the run is one step (its glyph).
    pub only: Option<Tool>,
    /// Pictures its steps read: a gallery under its line ([`super::shots`]).
    pub pictures: Vec<String>,
}

impl std::hash::Hash for Run {
    /// What the run's line shows: the single step's tool by its words.
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (&self.key, &self.text, self.steps, self.failed, self.running, self.open, &self.failure, &self.pictures).hash(h);
        self.only.as_ref().map(label).hash(h);
    }
}

/// The places of the entries that are steps, by index into `entries`;
/// `results`: how each call ended, `expanded`: the runs opened.
pub(super) fn places(entries: &[Entry], results: &HashMap<&str, (bool, &str)>, expanded: &HashSet<String>) -> HashMap<usize, Place> {
    let mut out = HashMap::new();
    let mut run: Vec<(usize, &str, &Tool)> = Vec::new();
    let close = |run: &mut Vec<(usize, &str, &Tool)>, out: &mut HashMap<usize, Place>| {
        let Some(&(head, id, _)) = run.first() else { return };
        let key = format!("steps:{id}");
        let open = expanded.contains(&key);
        let tools: Vec<&Tool> = run.iter().map(|(_, _, t)| *t).collect();
        let ended: Vec<Option<(bool, &str)>> = run.iter().map(|(_, id, _)| results.get(id).copied()).collect();
        let running = run.iter().zip(&ended).rev().find(|(_, e)| e.is_none()).map(|((_, _, t), _)| *t);
        let failures: Vec<String> = ended.iter().flatten().filter(|(ok, _)| !ok).map(|(_, out)| failure(out)).collect();
        let text = match (running, tools.as_slice()) {
            (Some(now), _) => w::step_n(&label(now), tools.len()),
            (None, [one]) => label(one),
            (None, many) => summary(many),
        };
        let failure = failures.first().map(|f| match failures.iter().filter(|g| *g != f).count() {
            0 => f.clone(),
            n => w::and_more(f, &w::ERRORS.count(n)),
        });
        let only = (tools.len() == 1).then(|| tools[0].clone());
        let pictures = tools.iter().filter_map(|t| match t {
            Tool::Read { path } if nova_brain::attach::Kind::of(std::path::Path::new(path)) == nova_brain::attach::Kind::Image => Some(path.clone()),
            _ => None,
        });
        let pictures = pictures.collect();
        let r = Run { key, text, steps: tools.len(), failed: failures.len(), running: running.is_some(), open, failure, only, pictures };
        out.insert(head, Place::Head(r));
        for (i, ..) in run.drain(..).skip(1) {
            out.insert(i, Place::Member { open });
        }
    };
    // The agent's thoughts between a run's steps fold with them.
    let mut thoughts: Vec<usize> = Vec::new();
    let close = |run: &mut Vec<(usize, &str, &Tool)>, thoughts: &mut Vec<usize>, out: &mut HashMap<usize, Place>| {
        let head = run.first().map(|r| r.0);
        close(run, out);
        let open = matches!(head.and_then(|h| out.get(&h)), Some(Place::Head(r)) if r.open);
        for t in thoughts.drain(..) {
            out.insert(t, Place::Member { open });
        }
    };
    for (i, e) in entries.iter().enumerate() {
        match &e.item {
            Item::Agent { event: Event::ToolStarted { tool, .. } } if hidden(tool) => {
                out.insert(i, Place::Hidden);
            }
            // An edit shows what it changes as a diff of its own, a subagent
            // its line of its own.
            Item::Agent { event: Event::ToolStarted { tool: Tool::Edit { files, .. }, .. } } if !files.is_empty() => close(&mut run, &mut thoughts, &mut out),
            Item::Agent { event: Event::ToolStarted { tool, .. } } if tool.subagent().is_some() => close(&mut run, &mut thoughts, &mut out),
            Item::Agent { event: Event::ToolStarted { id, tool } } => run.push((i, id.as_str(), tool)),
            // What shows nothing does not part two steps.
            Item::Answered { .. } | Item::Voiced { .. } => {}
            Item::Agent { event: Event::Thinking { .. } } if !run.is_empty() => thoughts.push(i),
            Item::Agent { event: Event::ToolFinished { .. } | Event::Shots { .. } | Event::ToolOutput { .. } | Event::Plan { .. } | Event::Thinking { .. } | Event::Limits(_) | Event::Started { .. } | Event::TurnStarted } => {}
            Item::Agent { event: Event::Context(_) | Event::Mcp { .. } | Event::Commands { .. } | Event::McpDone { .. } } => {}
            // A subagent's steps, jobs, modes and checkpoints show elsewhere.
            Item::Agent { event: Event::Sub { .. } | Event::Job(_) | Event::Mode { .. } | Event::Checkpoint { .. } } => {}
            Item::Agent { event: Event::Exited { code: Some(0) } } => {}
            _ => close(&mut run, &mut thoughts, &mut out),
        }
    }
    close(&mut run, &mut thoughts, &mut out);
    out
}

/// What a step does, in words, and which steps are the agent's own
/// bookkeeping: `nova_agent::step`, the same words the phone shows.
pub(super) use nova_brain::step::{hidden, label};

/// What a run of several steps did: how many of each, and the programs
/// its commands ran.
pub(super) fn summary(tools: &[&Tool]) -> String {
    let count = |f: fn(&Tool) -> bool| tools.iter().filter(|t| f(t)).count();
    let commands = count(|t| matches!(t, Tool::Command { .. }));
    let kinds = [
        commands,
        count(|t| matches!(t, Tool::Read { .. })),
        count(|t| matches!(t, Tool::Search { .. })),
        count(|t| matches!(t, Tool::Web { .. })),
        count(|t| matches!(t, Tool::Edit { .. })),
        count(|t| matches!(t, Tool::Other { name, .. } if name.starts_with("nova · "))),
        count(|t| matches!(t, Tool::Other { name, .. } if name.starts_with("dispatch · "))),
        count(|t| matches!(t, Tool::Other { name, .. } if !name.starts_with("nova · ") && !name.starts_with("dispatch · "))),
    ];
    let mut parts: Vec<String> = kinds.iter().zip(&w::KINDS).filter(|(n, _)| **n > 0).map(|(&n, forms)| forms.count(n)).collect();
    let mut programs: Vec<&str> = Vec::new();
    for t in tools {
        if let Tool::Command { command, .. } = t {
            for p in cmdline::programs(command) {
                if !programs.contains(&p) {
                    programs.push(p);
                }
            }
        }
    }
    if !programs.is_empty() {
        let more = programs.len().saturating_sub(3);
        let named = programs[..programs.len().min(3)].join(", ");
        parts.push(if more > 0 { format!("{named} +{more}") } else { named });
    }
    parts.join(" · ")
}

/// What went wrong with a step, from its output (`tool_failure::read`,
/// the one rule for every provider): a known trouble in words, else the
/// line that names the error, else its exit code in words.
pub(super) fn failure(output: &str) -> String {
    let f = tool_failure::read(output);
    let known_said = f.error.and_then(known).or_else(|| f.lines.iter().find_map(|l| known(l)));
    known_said.or_else(|| f.error.map(String::from)).unwrap_or_else(|| f.code.map_or(w::failed_silently().into(), w::exit_code))
}

/// An error of the agent or the service, as the user reads it.
pub(super) fn human_error(text: &str) -> String {
    text.lines().find_map(known).unwrap_or_else(|| text.trim().to_string())
}

/// Troubles that come up again and again, in words.
fn known(line: &str) -> Option<String> {
    let l = line.to_lowercase();
    let said = if l.contains("running an older build") {
        w::old_build()
    } else if l.contains("authentication required but not attempted") || l.contains("a password is required") || l.contains("no askpass program") {
        w::no_password()
    } else if l.contains("incorrect password") || l.contains("sorry, try again") {
        w::wrong_password()
    } else if l.contains("a terminal is required") {
        w::no_terminal()
    } else if l.contains("permission denied") {
        w::denied()
    } else if let Some(at) = find_ascii(line, ": command not found") {
        let program = line[..at].rsplit([':', ' ']).next().unwrap_or("").trim();
        return Some(w::no_program(program));
    } else if l.contains("no such file or directory") {
        w::no_file()
    } else if nova_brain::agents::says_signed_out(&l) {
        w::signed_out()
    } else if l.contains("rate limit") || l.contains("usage limit") || l.contains("limit reached") {
        w::limit_spent()
    } else if l.contains("connection refused") || l.contains("could not resolve host") || l.contains("network is unreachable") {
        w::offline()
    } else {
        return None;
    };
    Some(said.to_string())
}

/// Where `needle` (ASCII) is in `line`, whatever the case of its letters:
/// a place of `line` itself. One found in `line.to_lowercase()` is no place
/// of `line` — `İ` and `K` (Kelvin) change their length in lower case.
fn find_ascii(line: &str, needle: &str) -> Option<usize> {
    line.char_indices().map(|(i, _)| i).find(|&i| line.get(i..i + needle.len()).is_some_and(|s| s.eq_ignore_ascii_case(needle)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(c: &str) -> Tool {
        Tool::Command { command: c.into(), cwd: None }
    }
    fn started(id: &str, tool: Tool) -> Entry {
        Entry { seq: 0, at: 0, item: Item::Agent { event: Event::ToolStarted { id: id.into(), tool } } }
    }
    fn finished(id: &str, ok: bool, output: &str) -> Entry {
        Entry { seq: 0, at: 0, item: Item::Agent { event: Event::ToolFinished { id: id.into(), ok, output: output.into() } } }
    }
    fn text(t: &str) -> Entry {
        Entry { seq: 0, at: 0, item: Item::Agent { event: Event::Text { id: "t".into(), delta: t.into() } } }
    }
    fn results(entries: &[Entry]) -> HashMap<&str, (bool, &str)> {
        entries
            .iter()
            .filter_map(|e| match &e.item {
                Item::Agent { event: Event::ToolFinished { id, ok, output } } => Some((id.as_str(), (*ok, output.as_str()))),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn steps_in_a_row_fold_into_one_line_that_tells_what_failed() {
        let askpass = "Exit code 1\nnova-askpass: NovaOS is running an older build that does not know this request\nsudo: Authentication required but not attempted";
        let search = Tool::Other { name: "ToolSearch".into(), input: serde_json::Value::Null };
        let entries = vec![
            started("s", search),
            started("a", cmd("lsblk -o NAME,SIZE /dev/sdb")),
            finished("a", true, "sdb 111G"),
            started("b", cmd("set -e\nsudo -A bash -c \"wipefs -a /dev/sdb\"")),
            finished("b", false, askpass),
            started("c", cmd("mkdir -p ~/s && cat > ~/s/f.sh")),
            finished("c", false, askpass),
            text("Не получилось"),
            started("d", cmd("ls")),
        ];
        let at = places(&entries, &results(&entries), &HashSet::new());
        assert_eq!(at[&0], Place::Hidden, "the agent's bookkeeping is not shown");
        let Place::Head(run) = &at[&1] else { panic!("{:?}", at[&1]) };
        assert_eq!(run.text, "3 команды · lsblk, bash, wipefs +2");
        assert_eq!((run.steps, run.failed, run.running, run.open), (3, 2, false, false));
        assert_eq!(run.failure.as_deref(), Some(w::old_build()), "the same failure is told once");
        assert_eq!(at[&3], Place::Member { open: false });
        assert_eq!(at[&5], Place::Member { open: false });
        let Place::Head(last) = &at[&8] else { panic!() };
        assert_eq!((last.text.as_str(), last.running, last.only.is_some()), ("$ ls · шаг 1", true, true), "the text parts runs; a running step names itself");
        let open = places(&entries, &results(&entries), &HashSet::from(["steps:a".to_string()]));
        assert!(matches!(&open[&1], Place::Head(r) if r.open) && open[&3] == Place::Member { open: true });
    }

    #[test]
    fn tools_are_told_in_words() {
        let nova = |t: &str, input| Tool::Other { name: format!("nova · {t}"), input };
        assert_eq!(label(&nova("screenshot", serde_json::Value::Null)), w::screenshot());
        assert_eq!(label(&nova("launch_app", serde_json::json!({"name": "Steam"}))), "Открыть «Steam»");
        assert_eq!(label(&nova("toggle_tiling", serde_json::Value::Null)), "NovaOS: toggle tiling");
        assert_eq!(label(&Tool::Other { name: "dispatch · task_status".into(), input: serde_json::Value::Null }), w::task_status());
        let dispatch = |t: &str, input| Tool::Other { name: format!("dispatch · {t}"), input };
        assert_eq!(label(&dispatch("check_back", serde_json::json!({"minutes": 3}))), "Обход задач через 3 мин");
        assert_eq!(label(&dispatch("project_status", serde_json::json!({}))), "Посмотреть задачи проекта, ветки и PR");
        assert_eq!(label(&dispatch("pause_microphone", serde_json::json!({}))), "Выключить микрофон");
        assert_eq!(label(&dispatch("check_back", serde_json::json!({"minutes": "0"}))), w::no_round());
        assert_eq!(label(&dispatch("answer_task", serde_json::json!({"id": 2, "decision": "deny"}))), w::refuse_task());
        assert_eq!(label(&dispatch("close_task", serde_json::json!({"id": 2}))), w::archive_task());
        let start = Tool::Other { name: "dispatch · start_task".into(), input: serde_json::json!({"task": "Прогони тесты NovaOS и пришли, что упало, с логами каждого падения\nподробно"}) };
        assert_eq!(label(&start), "Поставить задачу «Прогони тесты NovaOS и пришли, что упало, с…»");
        assert_eq!(label(&cmd("set -e\nls")), "$ set -e …");
        let read = Tool::Read { path: "/a".into() };
        assert_eq!(summary(&[&read, &read, &nova("click", serde_json::Value::Null)]), "2 файла · 1 действие в NovaOS");
    }

    #[test]
    fn failures_say_what_went_wrong() {
        assert_eq!(failure("Exit code 127\nbash: line 1: docker: command not found"), "Нет такой программы: docker");
        assert_eq!(failure("Exit code 2\nmake: *** No rule to make target"), "make: *** No rule to make target");
        assert_eq!(failure("Exit code 1"), w::exit_code(1), "a code with nothing said is told as the code");
        assert_eq!(failure(""), w::failed_silently());
    }

    /// #2506: the program's name is cut from the line as it is. Cut where
    /// the lower-cased line had the words, `İ` gave no name and the Kelvin
    /// sign a cut inside a letter — the window fell on a tool's output.
    #[test]
    fn a_missing_program_is_named_whatever_its_letters() {
        assert_eq!(failure("Exit code 127\nbash: İİx: command not found"), "Нет такой программы: İİx");
        assert_eq!(failure("Exit code 127\nbash: \u{212A}ж\u{212A}: command not found"), "Нет такой программы: \u{212A}ж\u{212A}");
        assert_eq!(failure("Exit code 127\nsh: 1: Docker: Command Not Found"), "Нет такой программы: Docker");
    }

    #[test]
    fn a_failed_command_is_told_by_its_error_not_by_its_first_line() {
        // #1595: what printed fine came first, the traceback after it.
        let out = "Exit code 1\nrole_models {\"chats\": {\"claude\": \"opus\"}}\nrole_agents null\n\
            Traceback (most recent call last):\n  File \"<string>\", line 1, in <module>\n\
            json.decoder.JSONDecodeError: Expecting value: line 1 column 1 (char 0)";
        assert_eq!(failure(out), "json.decoder.JSONDecodeError: Expecting value: line 1 column 1 (char 0)");
        assert_eq!(failure("Exit code 1\nsdb 111G\nsdc 2T"), w::exit_code(1), "not what it printed fine");
        assert_eq!(failure("Exit code 1\nok\nerror: bad flag --x"), "error: bad flag --x");
        assert_eq!(failure("String to replace not found in file.\nString: foo"), "String to replace not found in file.", "a tool's message");
        let ok = vec![started("a", cmd("ls")), finished("a", true, "a.rs\nb.rs")];
        let Place::Head(run) = &places(&ok, &results(&ok), &HashSet::new())[&0] else { panic!() };
        assert_eq!((run.text.as_str(), run.failure.as_ref()), ("$ ls", None), "a step that went well reads as before");
        assert_eq!(human_error("API Error: 429 rate limit exceeded"), w::limit_spent());
        assert_eq!(human_error("Not logged in · Please run /login"), w::signed_out());
        assert_eq!(human_error("что-то своё"), "что-то своё");
    }
}
