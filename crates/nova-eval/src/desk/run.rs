// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One sample of a desk case in one manner: the sandbox emptied of
//! windows and set up as the case says, the model started with
//! `nova-mcp` of the manner, the user's words said, NovaOS checked. How
//! the model is started is the caller's ([`Start`]): the real CLI
//! ([`Cli`]) or a stand-in in tests.

use super::check::{self, Check, Seen};
use super::page::Page;
use super::state::Desk;
use super::Case;
use crate::agent::{Called, Dispatcher};
use nova_agent::{Config, Provider};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

/// How long the windows of the sample before may take to close.
///
/// - Why: a window closes in milliseconds; Chrome takes up to a second
///   or two to end its processes. Past this the sample cannot start clean.
/// - What it cuts: the sample: recorded as an error, left out of the rates.
/// - Who sees it: the person running the eval, in the errors.
const CLEAR_LIMIT: Duration = Duration::from_secs(15);

/// How long the case's setup may take to be ready (`setup.ready`).
///
/// - Why: an app the setup opens (Files) shows its window in a second on
///   a quiet machine, several on a loaded one.
/// - What it cuts: the sample, as an error.
/// - Who sees it: the person running the eval.
const READY_LIMIT: Duration = Duration::from_secs(30);

/// How long NovaOS may take to show what the turn did, once it is over.
///
/// - Why: the model's last call returns when the request is sent; a
///   setting lands in `settings.json` and a window in the list a moment
///   later.
/// - What it cuts: the checks stop waiting and say what they found.
/// - Who sees it: the person running the eval, in the failures.
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

/// How a manner runs the model's tools: which `nova-mcp` and its
/// environment (`NOVA_AGENT_MODE`).
#[derive(Debug, Clone)]
pub struct Manner {
    /// As the summary names it: «work», «human», «old».
    pub label: String,
    pub mcp: PathBuf,
    pub env: Vec<(String, String)>,
    /// The tools of that `nova-mcp`: the model uses them without asking.
    pub tools: Vec<String>,
}

/// Starts the model for a sample of `manner`, in folder `home`.
pub type Start<'a> = dyn Fn(&Manner, &Path) -> Result<Box<dyn Dispatcher>, String> + 'a;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sample {
    pub case: String,
    pub manner: String,
    pub n: usize,
    pub model: String,
    pub pass: bool,
    /// The run failed for a reason that is not the model (the sandbox,
    /// the CLI): left out of the pass rates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub failures: Vec<String>,
    pub said: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub calls: Vec<Called>,
    /// From the words said to the end of the turn.
    pub seconds: f64,
    /// The CLI's start, before the words.
    #[serde(default)]
    pub start_seconds: f64,
    /// Model turns (its replies, each with its calls) and tokens, from the
    /// CLI's own record of the session; none when it was not found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Steps>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steps {
    pub turns: usize,
    /// Tokens the model read (with the cache's) and wrote, over its turns.
    pub input: u64,
    pub output: u64,
}

/// What every sample of a run shares.
pub struct Bench<'a> {
    pub model: &'a str,
    pub desk: &'a dyn Desk,
    pub start: &'a Start<'a>,
    /// The samples' own folders go here.
    pub scratch: &'a Path,
    /// Where the CLI keeps its sessions (Claude Code's folder with
    /// `projects/`), to count the model's turns.
    pub transcripts: Option<&'a Path>,
}

/// Sample `n` of `case` in `manner`.
pub fn sample(case: &Case, manner: &Manner, n: usize, b: &Bench) -> Sample {
    let mut s = Sample {
        case: case.id.clone(),
        manner: manner.label.clone(),
        n,
        model: b.model.to_string(),
        pass: false,
        error: None,
        failures: Vec::new(),
        said: String::new(),
        text: String::new(),
        calls: Vec::new(),
        seconds: 0.0,
        start_seconds: 0.0,
        steps: None,
    };
    if let Err(err) = go(case, manner, b, &mut s) {
        s.error = Some(err);
    }
    s.pass = s.error.is_none() && s.failures.is_empty();
    s
}

fn go(case: &Case, manner: &Manner, b: &Bench, s: &mut Sample) -> Result<(), String> {
    let desk = b.desk;
    clear(desk)?;
    let home = desk.home().to_string_lossy().into_owned();
    for (path, text) in &case.setup.files {
        let at = inside(desk.home(), path)?;
        if let Some(dir) = at.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&at, text).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    let page = case.setup.page.as_deref().map(Page::serve).transpose()?;
    let address = page.as_ref().map(|p| p.address.clone()).unwrap_or_default();
    for command in &case.setup.ctl {
        let args: Vec<String> = command.iter().map(|a| super::fill(a, &home, &address)).collect();
        desk.ctl(&args).map_err(|e| format!("setup: {e}"))?;
    }
    let said = |page: &Option<Page>| page.as_ref().map(Page::said).unwrap_or_default();
    let not_ready = settle(&case.setup.ready, desk, &[], "", READY_LIMIT);
    if !not_ready.is_empty() {
        return Err(format!("setup not ready in {} s: {}", READY_LIMIT.as_secs(), not_ready.join("; ")));
    }
    let dir = b.scratch.join(format!("{}-{}-{}", case.id, manner.label, s.n));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    s.said = case.said(&home, &address);
    let began = Instant::now();
    let mut model = (b.start)(manner, &dir)?;
    s.start_seconds = began.elapsed().as_secs_f64();
    let began = Instant::now();
    let heard = model.turn(&s.said);
    s.seconds = began.elapsed().as_secs_f64();
    let session = model.session();
    if let Some(m) = model.model() {
        s.model = m;
    }
    drop(model);
    (s.text, s.calls) = (heard.text, heard.calls);
    for c in &mut s.calls {
        c.output = nova_agent::cut(&c.output, 400);
    }
    s.steps = session.and_then(|id| b.transcripts.and_then(|t| steps(t, &id)));
    if let Some(err) = heard.error {
        return Err(err);
    }
    s.failures = settle(&case.expect, desk, &said(&page), &s.text, SETTLE_LIMIT);
    Ok(())
}

/// What of `checks` still does not hold after waiting up to `limit` for it.
fn settle(checks: &[Check], desk: &dyn Desk, page: &[String], answer: &str, limit: Duration) -> Vec<String> {
    let until = Instant::now() + limit;
    loop {
        let f = check::failures(checks, &Seen { desk, page, answer });
        if f.is_empty() || Instant::now() >= until {
            return f;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Every window closed, as the sample before left them.
pub fn clear(desk: &dyn Desk) -> Result<(), String> {
    let ids = |w: &Value| -> Vec<u64> { w.as_array().into_iter().flatten().filter_map(|w| w["id"].as_u64()).collect() };
    let until = Instant::now() + CLEAR_LIMIT;
    let mut asked = BTreeSet::new();
    loop {
        let open = ids(&desk.windows()?);
        if open.is_empty() {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("windows {open:?} stay open after {} s", CLEAR_LIMIT.as_secs()));
        }
        for id in open.into_iter().filter(|id| asked.insert(*id)) {
            let _ = desk.ctl(&["close".into(), id.to_string()]);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// `path` of a case's file inside `home`: no way out of it.
fn inside(home: &Path, path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    match p.components().all(|c| matches!(c, Component::Normal(_))) {
        true => Ok(home.join(p)),
        false => Err(format!("a case's file stays in the sandbox's home: {path}")),
    }
}

/// The model's turns of session `id` in Claude Code's record of it
/// (`DIR/projects/*/ID.jsonl`): its replies, counted by their message
/// ids — a reply comes as a line per part, each with the same id and
/// usage — without a subagent's (`isSidechain`).
pub fn steps(dir: &Path, id: &str) -> Option<Steps> {
    let projects = dir.join("projects");
    let file = std::fs::read_dir(&projects).ok()?.flatten().map(|d| d.path().join(format!("{id}.jsonl"))).find(|p| p.is_file())?;
    let text = std::fs::read_to_string(file).ok()?;
    Some(count(&text))
}

fn count(text: &str) -> Steps {
    let mut seen = BTreeSet::new();
    let mut s = Steps::default();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["type"] != "assistant" || v["isSidechain"] == true {
            continue;
        }
        let Some(id) = v["message"]["id"].as_str() else { continue };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let u = &v["message"]["usage"];
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        s.turns += 1;
        s.input += n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens");
        s.output += n("output_tokens");
    }
    s
}

/// What starts the model for a desk sample, as nova-agentd starts a chat
/// with NovaOS's tools: the chat's instructions, `nova-mcp` as «nova» with
/// its tools allowed. Only NovaOS's tools act: the CLI's own that write or
/// run commands are off (`read_only`), so the eval measures `nova-mcp` and
/// not a `nova-ctl` typed into a shell.
pub struct Cli {
    pub provider: Provider,
    pub model: Option<String>,
    pub instructions: String,
    /// More environment: the CLI's own folder, the language.
    pub env: Vec<(String, String)>,
}

impl Cli {
    pub fn config(&self, manner: &Manner, home: &Path) -> Config {
        let mut config = Config::new(self.provider, home);
        config.model = self.model.clone();
        config.read_only = true;
        config.mcp.push(("nova".into(), manner.mcp.clone()));
        config.allowed.extend(manner.tools.iter().map(|t| ("nova".to_string(), t.clone())));
        config.instructions = Some(self.instructions.clone());
        config.env = manner.env.iter().chain(&self.env).cloned().collect();
        config
    }

    pub fn start(&self, manner: &Manner, home: &Path) -> Result<Box<dyn Dispatcher>, String> {
        Ok(Box::new(crate::agent::Cli::start(self.config(manner, home), "nova")?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Heard;
    use crate::desk::check::tests::Fake;
    use serde_json::json;
    use std::{cell::RefCell, rc::Rc};

    /// A model that answers with one call and keeps what it heard.
    struct Doer(Rc<RefCell<Vec<String>>>);

    impl Dispatcher for Doer {
        fn turn(&mut self, message: &str) -> Heard {
            self.0.borrow_mut().push(message.to_string());
            let call = Called { tool: "how_to".into(), input: json!({ "task": message }), ok: Some(true), output: "x".repeat(1000) };
            Heard { text: "Готово.".into(), calls: vec![call], error: None }
        }
        fn session(&self) -> Option<String> {
            Some("s1".into())
        }
    }

    fn manner() -> Manner {
        Manner { label: "work".into(), mcp: "/b/nova-mcp".into(), env: vec![("NOVA_AGENT_MODE".into(), String::new())], tools: vec!["how_to".into(), "ui_act".into()] }
    }

    #[test]
    fn a_sample_clears_sets_up_says_and_checks() {
        let case: Case = serde_json::from_value(json!({
            "id": "night", "source": "#896", "experience": "e", "user": "включи ночной режим в {{HOME}}",
            "setup": { "files": { "Documents/отчёт.txt": "итоги" }, "ctl": [["system", "night", "off"], ["open", "{{HOME}}/Documents"]] },
            "expect": [{ "settings": { "night": true } }, { "answer": "Готово" }]
        }))
        .unwrap();
        let scratch = std::env::temp_dir().join(format!("nova-eval-desk-{}", std::process::id()));
        let home = scratch.join("home");
        let desk = Fake { settings: json!({ "night": true }), home: Some(home.clone()), ..Fake::default() };
        let heard = Rc::new(RefCell::new(Vec::new()));
        let (seen, transcripts) = (heard.clone(), scratch.join("cli"));
        std::fs::create_dir_all(transcripts.join("projects/-x")).unwrap();
        let record = [
            r#"{"type":"assistant","message":{"id":"m1","usage":{"input_tokens":10,"cache_read_input_tokens":90,"output_tokens":5}}}"#,
            r#"{"type":"assistant","message":{"id":"m1","usage":{"input_tokens":10,"cache_read_input_tokens":90,"output_tokens":5}}}"#,
            r#"{"type":"user","message":{}}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"id":"sub","usage":{"output_tokens":99}}}"#,
            r#"{"type":"assistant","message":{"id":"m2","usage":{"input_tokens":120,"output_tokens":7}}}"#,
        ];
        std::fs::write(transcripts.join("projects/-x/s1.jsonl"), record.join("\n")).unwrap();
        let start = move |m: &Manner, dir: &Path| -> Result<Box<dyn Dispatcher>, String> {
            assert!(m.label == "work" && dir.is_dir());
            Ok(Box::new(Doer(seen.clone())))
        };
        let b = Bench { model: "sonnet", desk: &desk, start: &start, scratch: &scratch, transcripts: Some(&transcripts) };
        let s = sample(&case, &manner(), 1, &b);
        assert_eq!((s.error.as_deref(), s.pass), (None, true), "{:?}", s.failures);
        let said = format!("включи ночной режим в {}", home.display());
        assert_eq!(heard.borrow().as_slice(), [said]);
        assert_eq!(std::fs::read_to_string(home.join("Documents/отчёт.txt")).unwrap(), "итоги");
        let ran = desk.ran.borrow();
        assert!(ran.contains(&vec!["system".to_string(), "night".into(), "off".into()]));
        assert!(ran.contains(&vec!["open".to_string(), format!("{}/Documents", home.display())]), "{ran:?}");
        assert_eq!(s.steps, Some(Steps { turns: 2, input: 220, output: 12 }), "a reply counts once, a subagent's not at all");
        assert!(s.calls[0].output.chars().count() < 500, "outputs are cut");
        let _ = std::fs::remove_dir_all(scratch);
    }

    #[test]
    fn a_failed_check_fails_the_sample_and_a_file_stays_home() {
        let case: Case = serde_json::from_value(json!({
            "id": "c", "source": "s", "experience": "e", "user": "x", "expect": [{ "settings": { "night": true } }]
        }))
        .unwrap();
        let desk = Fake { settings: json!({ "night": false }), ..Fake::default() };
        let start = |_: &Manner, _: &Path| -> Result<Box<dyn Dispatcher>, String> { Ok(Box::new(Doer(Rc::default()))) };
        let scratch = std::env::temp_dir().join(format!("nova-eval-desk-f-{}", std::process::id()));
        let s = sample(&case, &manner(), 1, &Bench { model: "m", desk: &desk, start: &start, scratch: &scratch, transcripts: None });
        assert!(!s.pass && s.error.is_none() && s.failures[0].contains("settings"), "{s:?}");
        assert!(inside(Path::new("/h"), "../x").is_err() && inside(Path::new("/h"), "/etc/x").is_err());
        let _ = std::fs::remove_dir_all(scratch);
    }

    #[test]
    fn windows_left_open_are_closed_first() {
        let desk = Fake { windows: RefCell::new(json!([{ "id": 3, "app_id": "google-chrome" }, { "id": 5 }])), ..Fake::default() };
        clear(&desk).unwrap();
        assert!(desk.ran.borrow().iter().any(|a| a == &["close", "3"]) && desk.windows.borrow().as_array().unwrap().is_empty());
    }

    #[test]
    fn the_cli_gets_novas_tools_and_none_of_its_own_that_act() {
        let cli = Cli { provider: Provider::CLAUDE, model: Some("sonnet".into()), instructions: "chat".into(), env: vec![("NOVA_LANG".into(), "ru".into())] };
        let c = cli.config(&manner(), Path::new("/s"));
        assert!(c.read_only, "no Bash: the eval measures nova-mcp");
        assert_eq!(c.mcp, [("nova".to_string(), PathBuf::from("/b/nova-mcp"))]);
        assert_eq!(c.allowed, [("nova".to_string(), "how_to".to_string()), ("nova".into(), "ui_act".into())]);
        assert_eq!(c.env[0], ("NOVA_AGENT_MODE".to_string(), String::new()));
        assert_eq!(c.instructions.as_deref(), Some("chat"));
    }
}
