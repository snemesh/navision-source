// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-eval`: runs the dispatcher's eval (`docs/EVALS.md`) — the cases
//! this build ships, on a real model through its CLI, with this build's
//! `nova-agentd` (the texts) and `nova-dispatch` (the tools) found next to
//! this program. `--desk`: the desk eval instead — tasks in the user's
//! words done through this build's `nova-mcp` on the NovaOS sandbox this
//! process runs in (`scripts/eval-desk`), in the work manner and a person's.

use nova_agent::{profiles::Profiles, Provider};
use nova_eval::{case, desk, follow, mcp, observe, only::only, quick, quick_replay, report, run, scribe, texts, whom};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Mutex, PoisonError},
};

const USAGE: &str = "usage: nova-eval --out DIR [--case ID,…] [--cases FILE] [--samples N] [--model M] [--codex]
                 [--profile NAME] [--lang ru] [--jobs N] [--baseline results.jsonl]
       nova-eval --list | --dry-run [--case ID,…] | --report DIR [--baseline results.jsonl]
       nova-eval --desk --out DIR [--case ID,…] [--cases FILE] [--samples N] [--model M]
                 [--manners work,human] [--old-mcp PATH]   (in a sandbox: scripts/eval-desk)
       nova-eval --desk --list | --dry-run | --report DIR
       nova-eval --quick --out DIR [--case ID,…] [--samples N] [--model M] [--codex]
       nova-eval --quick-replay FILE --out DIR [--soul P] [--samples N] [--model M] [--codex]
       nova-eval --whom --out DIR [--case ID,…] [--samples N] [--model M] [--codex]
       nova-eval --observe --out DIR [--case ID,…] [--samples N] [--model M] [--codex]
       nova-eval --scribe --out DIR [--cases FILE] [--samples N] [--model M] [--codex]
  --samples N    samples of each case (2: a third when the two disagree)
  --model M      the CLI's model (its fast one, as the dispatcher runs, if left out)
  --profile NAME run on the user's model server NAME instead of the subscription
  --jobs N       cases at once (1; a model server that takes one request at a time needs 1)
  --baseline F   an earlier run's results.jsonl, put beside in summary.md
  --dry-run      print what the dispatcher is told and the cases, run nothing
  --report DIR   write DIR/summary.md again from DIR/results.jsonl (a baseline that ended later)
  --desk         the desk eval: cases/desk.json on the sandbox this runs in (1 sample each by default)
  --manners L    the manners to run each case in: work (the default manner), human (NOVA_AGENT_MODE=human)
  --old-mcp PATH one more manner, «old»: another build's nova-mcp (main's, before the work manner)
  --soul P       speak with this «Настройка души»: playful (the starting one), slacker, academic or off (none, as before)
  --quick        the quick voice's eval (cases/quick.json): Claude Code's warm Haiku, or Codex's fast model with --codex
  --quick-replay moments of real talks (FILE: their journals up to the moment), asked as the service asks them
  --whom         the eval of the judge of whom a phrase was said to (cases/whom.json), run as the quick voice is (never with a soul)
  --observe      the eval of the dispatcher's observers (cases/observe.json: four directions), its CLI asked once as the service asks it
  --scribe       the eval of the dispatcher's scribe (cases/scribe.json): its journal after a real turn (--model sonnet as the service)
  --follow F     between a case's turns tell the dispatcher nothing (none, the default), an observer's
                 concern again while no step was made on its task (repeat), or the scribe's journal (scribe, scribe:task; Sonnet)";

#[derive(Default)]
struct Args {
    out: Option<PathBuf>,
    cases: Vec<String>,
    file: Option<PathBuf>,
    samples: usize,
    model: Option<String>,
    profile: Option<String>,
    lang: String,
    jobs: usize,
    baseline: Option<PathBuf>,
    list: bool,
    dry: bool,
    report: Option<PathBuf>,
    desk: bool,
    samples_given: bool,
    manners: Vec<String>,
    old_mcp: Option<PathBuf>,
    quick: bool,
    replay: Option<PathBuf>,
    whom: bool,
    observe: bool,
    scribe: bool,
    follow: Option<String>,
    codex: bool,
    soul: Option<String>,
}

/// The soul `--soul` names: the same block the service gives the Dispatcher and its quick voice.
fn soul(a: &Args) -> Result<Option<nova_agent::soul::Soul>, String> {
    use nova_agent::soul::{Profile, Soul};
    let profile = match a.soul.as_deref() {
        None => return Ok(None),
        Some("off") => return Ok(Some(Soul { on: false, ..Soul::default() })),
        Some("playful") => Profile::Playful,
        Some("slacker") => Profile::Slacker,
        Some("academic") => Profile::Academic,
        Some(other) => return Err(format!("--soul {other}: playful, slacker, academic or off")),
    };
    let mut chosen = Soul::default();
    chosen.choose(profile);
    Ok(Some(chosen))
}

fn args() -> Result<Args, String> {
    let mut a = Args { samples: 2, lang: "ru".into(), jobs: 1, manners: vec!["work".into(), "human".into()], ..Args::default() };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--out" => a.out = Some(value()?.into()),
            "--case" => a.cases.extend(value()?.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty())),
            "--cases" => a.file = Some(value()?.into()),
            "--samples" => {
                a.samples = value()?.parse().map_err(|_| "--samples takes a number".to_string())?;
                a.samples_given = true;
            }
            "--model" => a.model = Some(value()?),
            "--profile" => a.profile = Some(value()?),
            "--lang" => a.lang = value()?,
            "--jobs" => a.jobs = value()?.parse().map_err(|_| "--jobs takes a number".to_string())?,
            "--baseline" => a.baseline = Some(value()?.into()),
            "--list" => a.list = true,
            "--dry-run" => a.dry = true,
            "--report" => a.report = Some(value()?.into()),
            "--desk" => a.desk = true,
            "--manners" => a.manners = value()?.split(',').map(|m| m.trim().to_string()).filter(|m| !m.is_empty()).collect(),
            "--old-mcp" => a.old_mcp = Some(value()?.into()),
            "--quick" => a.quick = true,
            "--quick-replay" => a.replay = Some(value()?.into()),
            "--whom" => a.whom = true,
            "--observe" => a.observe = true,
            "--scribe" => a.scribe = true,
            "--follow" => a.follow = Some(value()?),
            "--codex" => a.codex = true,
            "--soul" => a.soul = Some(value()?),
            other => return Err(format!("unknown flag {other}")),
        }
    }
    if a.desk && !a.samples_given {
        a.samples = 1;
    }
    if a.samples == 0 || a.jobs == 0 {
        return Err("--samples and --jobs take 1 or more".into());
    }
    if a.out.is_none() && (!a.dry || a.replay.is_some()) && !a.list && a.report.is_none() {
        return Err("--out DIR is needed".into());
    }
    Ok(a)
}

fn main() -> ExitCode {
    nova_panic::install_default();
    let a = match args() {
        Ok(a) => a,
        Err(err) => {
            eprintln!("nova-eval: {err}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match go(&a) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("nova-eval: {err}");
            ExitCode::from(2)
        }
    }
}

/// The run; `false` when a case fails.
fn go(a: &Args) -> Result<bool, String> {
    if a.desk {
        return desk_eval(a);
    }
    if let Some(dir) = &a.report {
        let samples = report::read(&dir.join("results.jsonl"))?;
        return summarize(dir, &samples, a);
    }
    if let Some(file) = &a.replay {
        return replay_eval(a, file);
    }
    if a.quick {
        return quick_eval(a);
    }
    if a.observe {
        return observe_eval(a);
    }
    if a.whom {
        return whom_eval(a);
    }
    if a.scribe {
        return scribe::eval(a.file.as_deref(), &a.cases, a.samples, &quick_ask(a, a.codex, nova_agent::scribe::SYSTEM)?, lang(a), a.out.as_deref());
    }
    let cases = match &a.file {
        Some(f) => case::parse(&f.display().to_string(), &std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?)?,
        None => case::built_in()?,
    };
    let cases = only(cases, &a.cases, |c| &c.id)?;
    if a.list {
        for c in &cases {
            println!("{:<40} {:<8} {}  {}", c.id, format!("{:?}", c.kind), c.source, c.experience);
        }
        return Ok(true);
    }
    // The soul's block goes to the service's own code, which puts it among the rules as the service does (`nova-agentd texts`).
    let manner = soul(a)?.and_then(|s| nova_agent::soul::words(&s, 0));
    let texts = texts::Agentd { program: next_to_me("nova-agentd")?, lang: a.lang.clone(), manner };
    let told = texts::Texts::dispatcher(&texts, run::MACHINE, None, false)?;
    if a.dry {
        println!("{}\n\ntools of «{}»: {}\n", told.instructions, told.server, told.tools.join(", "));
        for c in &cases {
            println!("{} ({:?}, {}): {} turn(s)", c.id, c.kind, c.source, c.turns.len());
        }
        return Ok(true);
    }
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    std::fs::write(out.join("instructions.txt"), &told.instructions).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(out.join("results.jsonl"));
    let cli = cli(a, &out, next_to_me("nova-dispatch")?)?;
    let fast = || nova_agent::roles::fast_model(cli.provider).map(String::from);
    let model = a.model.clone().or_else(|| cli.endpoint.as_ref().and_then(|e| e.model.clone())).or_else(fast).unwrap_or_default();
    let start = |told: &texts::Told, home: &Path, env: Vec<(String, String)>| cli.start(told, home, env);
    // The scribe is asked as the service asks it: Claude Code's Sonnet, whatever CLI the dispatcher runs on.
    let sonnet = Some(nova_agent::scribe::MODEL.to_string());
    let scribe_on = || quick_ask(&Args { model: sonnet.clone(), out: Some(out.clone()), ..Default::default() }, false, nova_agent::scribe::SYSTEM);
    let follow = follow::Follow::read(a.follow.as_deref().unwrap_or("none"), scribe_on, lang(a))?;
    let samples = Mutex::new(Vec::new());
    let queue = Mutex::new(cases.iter());
    let scratch = out.join("samples");
    std::thread::scope(|scope| {
        for _ in 0..a.jobs.min(cases.len()) {
            scope.spawn(|| loop {
                let Some(case) = queue.lock().unwrap_or_else(PoisonError::into_inner).next() else { return };
                let mut mine: Vec<run::Sample> = Vec::new();
                let mut n = 0;
                while n < a.samples || report::needs_another(&mine.iter().collect::<Vec<_>>(), a.samples) {
                    n += 1;
                    let s = run::sample(case, n, &model, &texts, &start, &scratch, &follow);
                    let mark = match (&s.error, s.pass) {
                        (Some(err), _) => format!("error: {err}"),
                        (None, true) => "✓".into(),
                        (None, false) => format!("✗ {}", s.turns.iter().flat_map(|t| &t.failures).cloned().collect::<Vec<_>>().join("; ")),
                    };
                    eprintln!("{} #{n}: {mark} ({:.0} s)", case.id, s.seconds);
                    if let Err(err) = report::append(&out, &s) {
                        eprintln!("nova-eval: {err}");
                    }
                    mine.push(s);
                }
                samples.lock().unwrap_or_else(PoisonError::into_inner).extend(mine);
            });
        }
    });
    let mut samples = samples.into_inner().unwrap_or_else(PoisonError::into_inner);
    // In the cases' order, whatever order the workers ended in.
    samples.sort_by_key(|s| (cases.iter().position(|c| c.id == s.case), s.n));
    summarize(&out, &samples, a)
}

/// `name`, built next to this program.
fn next_to_me(name: &str) -> Result<PathBuf, String> {
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let missing = || format!("{name} is not built next to nova-eval ({})", here.display());
    Some(here.join(name)).filter(|p| p.is_file()).ok_or_else(missing)
}

/// The desk eval (`--desk`); `false` when a case fails in a manner.
fn desk_eval(a: &Args) -> Result<bool, String> {
    if a.profile.is_some() || a.baseline.is_some() || a.jobs != 1 {
        return Err("--profile, --baseline and --jobs are the dispatcher's: the desk eval runs one sample at a time on one sandbox".into());
    }
    if let Some(dir) = &a.report {
        return desk_summary(dir, &desk::report::read(&dir.join("results.jsonl"))?);
    }
    let cases = match &a.file {
        Some(f) => desk::parse(&f.display().to_string(), &std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?)?,
        None => desk::built_in()?,
    };
    let cases = only(cases, &a.cases, |c| &c.id)?;
    if a.list {
        for c in &cases {
            println!("{:<28} «{}»  {}", c.id, c.user, c.source);
        }
        return Ok(true);
    }
    let sandbox = desk::state::Sandbox::here(next_to_me("nova-ctl")?, next_to_me("nova-mcp")?)?;
    let instructions = texts::Agentd { program: next_to_me("nova-agentd")?, lang: a.lang.clone(), manner: None }.chat()?;
    let manners = manners(a, &sandbox.mcp)?;
    if a.dry {
        println!("{instructions}\n");
        for m in &manners {
            println!("manner {}: {} ({} tools), {:?}", m.label, m.mcp.display(), m.tools.len(), m.env);
        }
        for c in &cases {
            println!("{}: «{}», {} check(s)", c.id, c.user, c.expect.len());
        }
        return Ok(true);
    }
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    std::fs::write(out.join("instructions.txt"), &instructions).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(out.join("results.jsonl"));
    let mut env = vec![("NOVA_LANG".to_string(), a.lang.clone())];
    let home = cli_home(Provider::CLAUDE, &out)?;
    env.extend(home.clone());
    let cli = desk::run::Cli { provider: Provider::CLAUDE, model: a.model.clone(), instructions, env };
    let start = |m: &desk::run::Manner, dir: &Path| cli.start(m, dir);
    let transcripts = home.map(|(_, dir)| PathBuf::from(dir));
    let model = a.model.clone().unwrap_or_else(|| "the CLI's default model".into());
    let scratch = out.join("samples");
    let bench = desk::run::Bench { model: &model, desk: &sandbox, start: &start, scratch: &scratch, transcripts: transcripts.as_deref() };
    let mut samples = Vec::new();
    // A case's manners one after another, so the machine's load falls on each alike.
    for case in &cases {
        for n in 1..=a.samples {
            for m in &manners {
                let s = desk::run::sample(case, m, n, &bench);
                let mark = match (&s.error, s.pass) {
                    (Some(err), _) => format!("error: {err}"),
                    (None, true) => "✓".into(),
                    (None, false) => format!("✗ {}", s.failures.join("; ")),
                };
                let turns = s.steps.map_or_else(|| "?".into(), |t| t.turns.to_string());
                eprintln!("{} · {} #{n}: {mark} ({:.1} s, {turns} turns, {} calls)", case.id, m.label, s.seconds, s.calls.len());
                if let Err(err) = desk::report::append(&out, &s) {
                    eprintln!("nova-eval: {err}");
                }
                samples.push(s);
            }
        }
    }
    let _ = desk::run::clear(&sandbox);
    desk_summary(&out, &samples)
}

/// The manners `--manners` and `--old-mcp` ask for, each with its tools.
fn manners(a: &Args, mcp: &Path) -> Result<Vec<desk::run::Manner>, String> {
    let mut all = Vec::new();
    for label in &a.manners {
        let mode = match label.as_str() {
            // Empty: nova-mcp decides by itself, work unless something needs a person.
            "work" => "",
            "human" => "human",
            other => return Err(format!("a manner is work or human, not {other} (another build: --old-mcp PATH)")),
        };
        all.push((label.clone(), mcp.to_path_buf(), mode));
    }
    if let Some(old) = &a.old_mcp {
        all.push(("old".into(), old.clone(), ""));
    }
    if all.is_empty() {
        return Err("--manners names none".into());
    }
    all.into_iter()
        .map(|(label, mcp, mode)| {
            let env = vec![("NOVA_AGENT_MODE".to_string(), mode.to_string()), ("NOVA_LANG".to_string(), a.lang.clone())];
            let tools = mcp::Client::start(&mcp, &env)?.tools()?;
            Ok(desk::run::Manner { label, mcp, env, tools })
        })
        .collect()
}

/// `out/summary.md` of a desk run; `false` when a case fails in a manner.
fn desk_summary(out: &Path, samples: &[desk::run::Sample]) -> Result<bool, String> {
    let model = samples.first().map(|s| format!(" · {}", s.model)).unwrap_or_default();
    let sandbox = std::env::var("NOVA_SANDBOX").unwrap_or_default();
    let title = format!("Эвал стола{model}{}", if sandbox.is_empty() { String::new() } else { format!(" · песочница {sandbox}") });
    let (summary, passed) = desk::report::summary_and_verdict(samples, &title);
    std::fs::write(out.join("summary.md"), &summary).map_err(|e| e.to_string())?;
    println!("{summary}");
    Ok(passed)
}

/// The quick voice's eval: every case `--samples` times on one warm voice,
/// in order (as a talk asks it); `out/quick.jsonl` and `out/quick.md`.
fn quick_eval(a: &Args) -> Result<bool, String> {
    let mut cases = only(quick::parse(quick::BUILT_IN)?, &a.cases, |c| &c.id)?;
    let manner = soul(a)?.and_then(|s| nova_agent::soul::quick_words(&s)).unwrap_or_default();
    for case in &mut cases {
        case.manner = manner.clone();
    }
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let provider = if a.codex { Provider::CODEX } else { Provider::CLAUDE };
    let adapter = provider.adapter().ok_or("no such CLI")?;
    let program = nova_agent::detect::find(provider).ok_or_else(|| format!("{} is not installed", adapter.label()))?;
    let login = cli_home(provider, &out)?;
    let spec = nova_agent::quick::Spec { program, model: a.model.clone(), effort: Some("low".into()), endpoint: None, login, ..Default::default() };
    let mut voice = adapter.quick_voice(spec).ok_or_else(|| format!("{} has no quick voice", adapter.label()))?;
    let mut samples = Vec::new();
    for case in &cases {
        for n in 1..=a.samples {
            let s = quick::sample(case, n, voice.as_mut());
            let mark = if s.failures.is_empty() { "✓".to_string() } else { format!("✗ {}", s.failures.join("; ")) };
            eprintln!("{} #{n}: {mark} ({} ms) {:?}", case.id, s.ms, s.phrase);
            samples.push(s);
        }
    }
    let lines: Vec<String> = samples.iter().filter_map(|s| serde_json::to_string(s).ok()).collect();
    std::fs::write(out.join("quick.jsonl"), lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    let model = a.model.clone().or_else(|| adapter.fast_model().map(String::from)).unwrap_or_else(|| "haiku".into());
    let mut summary = quick::summary(&cases, &samples, &format!("Эвал быстрого голоса · {} {model} · {} сэмпл(а) на случай", adapter.label(), a.samples));
    // The live talk of 13.11 again, its phrases told to each other as in a real one.
    let live: Vec<&quick::Case> = cases.iter().filter(|c| c.id.starts_with("live-")).collect();
    let talk = quick::talk(&live, voice.as_mut());
    summary.push_str(&quick::talk_summary(&talk));
    std::fs::write(out.join("quick.md"), &summary).map_err(|e| e.to_string())?;
    println!("{summary}");
    Ok(samples.iter().chain(&talk).all(|s| s.failures.is_empty()))
}

/// Moments of real talks (`quick_replay`) in their order, each `--samples` times, on one warm
/// voice started for the run, as a talk has one; `out/replay.jsonl` holds every prompt and answer.
fn replay_eval(a: &Args, file: &Path) -> Result<bool, String> {
    let moments = quick_replay::parse(&std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?)?;
    let manner = soul(a)?.and_then(|s| nova_agent::soul::quick_words(&s)).unwrap_or_default();
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let provider = if a.codex { Provider::CODEX } else { Provider::CLAUDE };
    let adapter = provider.adapter().ok_or("no such CLI")?;
    let program = nova_agent::detect::find(provider).ok_or_else(|| format!("{} is not installed", adapter.label()))?;
    let login = cli_home(provider, &out)?;
    let spec = nova_agent::quick::Spec { program, model: a.model.clone(), effort: Some("low".into()), endpoint: None, login, ..Default::default() };
    let system = spec.system();
    // --dry-run: the prompts and the check against the log, no model asked.
    let mut voice = match a.dry {
        true => Box::new(quick_replay::Dry),
        false => adapter.quick_voice(spec.clone()).ok_or_else(|| format!("{} has no quick voice", adapter.label()))?,
    };
    let mut samples = Vec::new();
    for m in &moments {
        for n in 1..=a.samples {
            let s = quick_replay::sample(m, n, &manner, voice.as_mut())?;
            eprintln!("{} #{n}: {:?} ({} ms) {:?}", m.id, s.phrase, s.ms, s.failures);
            samples.push(s);
        }
    }
    let lines: Vec<String> = samples.iter().filter_map(|s| serde_json::to_string(s).ok()).collect();
    std::fs::write(out.join("replay.jsonl"), lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    std::fs::write(out.join("system.txt"), system).map_err(|e| e.to_string())?;
    std::fs::write(out.join("manner.txt"), &manner).map_err(|e| e.to_string())?;
    let model = a.model.clone().or_else(|| adapter.fast_model().map(String::from)).unwrap_or_else(|| "haiku".into());
    let summary = quick_replay::summary(&format!("Повтор быстрого голоса · {} {model}", adapter.label()), &samples);
    std::fs::write(out.join("replay.md"), &summary).map_err(|e| e.to_string())?;
    println!("{summary}");
    Ok(samples.iter().all(|s| s.failures.is_empty()))
}

/// `out/summary.md` of `samples`, beside the baseline if one; `false` when a case fails.
fn summarize(out: &Path, samples: &[run::Sample], a: &Args) -> Result<bool, String> {
    let baseline = a.baseline.as_deref().map(report::read).transpose()?;
    let tallies = report::tally(samples);
    let most = tallies.iter().map(|t| t.passed + t.failed + t.errors).max().unwrap_or_default();
    let details = samples.first().map(|s| format!(" · {} · до {most} сэмплов на случай", s.model)).unwrap_or_default();
    let title = format!("Эвал Диспетчера{details}");
    let summary = report::summary(samples, baseline.as_deref(), &title);
    std::fs::write(out.join("summary.md"), &summary).map_err(|e| e.to_string())?;
    println!("{summary}");
    Ok(!tallies.is_empty() && tallies.iter().all(|t| t.passes() == Some(true)))
}

/// The dispatcher's CLI for this run: the subscription's, or the CLI of
/// model server `--profile`'s API with its address and key.
fn cli(a: &Args, out: &Path, dispatch: PathBuf) -> Result<run::Cli, String> {
    let endpoint = a.profile.as_deref().map(|name| Profiles::user().endpoint(name)).transpose()?;
    if a.codex && endpoint.is_some() {
        return Err("--codex is the subscription's Codex: not with --profile".into());
    }
    let provider = endpoint.as_ref().map_or(if a.codex { Provider::CODEX } else { Provider::CLAUDE }, |e| e.kind.provider());
    let mut env = vec![("NOVA_LANG".to_string(), a.lang.clone())];
    env.extend(cli_home(provider, out)?);
    Ok(run::Cli { provider, dispatch, model: a.model.clone(), endpoint, env })
}

/// The CLI's own settings folder for the run, with only the user's login
/// linked in: the eval's conversations stay out of the user's history,
/// and the user's settings, hooks and MCP servers out of the eval.
fn cli_home(provider: Provider, out: &Path) -> Result<Option<(String, String)>, String> {
    let Some(home) = provider.adapter().and_then(|a| a.home()) else { return Ok(None) };
    let dir = std::fs::canonicalize(out).map_err(|e| e.to_string())?.join("cli").join(home.name);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let user = std::env::var_os(home.var).filter(|v| !v.is_empty()).map_or_else(|| nova_paths::xdg::home().join(home.user), PathBuf::from);
    // The login is the first of what the adapters share with their caged
    // agents (`.credentials.json`, `auth.json`).
    if let Some(login) = home.shared.first().map(|name| user.join(name)).filter(|p| p.exists()) {
        let link = dir.join(login.file_name().unwrap_or_default());
        if link.symlink_metadata().is_err() {
            std::os::unix::fs::symlink(&login, &link).map_err(|e| format!("{}: {e}", link.display()))?;
        }
    }
    Ok(Some((home.var.to_string(), dir.to_string_lossy().into_owned())))
}

/// The eval of the judge of whom a phrase was said to (#1771): every case
/// `--samples` times on one warm judge, run as the service runs it (the
/// quick voice's CLI and model, the judge's own instructions — no soul,
/// none of the dispatcher's); `out/whom.jsonl` and `out/whom.md`.
fn whom_eval(a: &Args) -> Result<bool, String> {
    let cases = only(whom::parse(whom::BUILT_IN)?, &a.cases, |c| &c.id)?;
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let provider = if a.codex { Provider::CODEX } else { Provider::CLAUDE };
    let adapter = provider.adapter().ok_or("no such CLI")?;
    let program = nova_agent::detect::find(provider).ok_or_else(|| format!("{} is not installed", adapter.label()))?;
    let login = cli_home(provider, &out)?;
    let spec = nova_agent::quick::Spec {
        program, model: a.model.clone(), effort: Some("low".into()), login,
        system: Some(nova_agent::whom::SYSTEM), wait: Some(nova_agent::whom::WAIT), fresh: true, ..Default::default()
    };
    let mut judge = adapter.quick_voice(spec).ok_or_else(|| format!("{} has no quick voice", adapter.label()))?;
    let mut samples = Vec::new();
    for case in &cases {
        for n in 1..=a.samples {
            let s = whom::sample(case, n, judge.as_mut());
            eprintln!("{} #{n}: {} ({} ms) {:?}", case.id, if s.pass { "✓" } else { "✗" }, s.ms, s.answer.as_deref().or(s.error.as_deref()));
            samples.push(s);
        }
    }
    let lines: Vec<String> = samples.iter().filter_map(|s| serde_json::to_string(s).ok()).collect();
    std::fs::write(out.join("whom.jsonl"), lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    let model = a.model.clone().or_else(|| adapter.fast_model().map(String::from)).unwrap_or_else(|| "haiku".into());
    let summary = whom::summary(&cases, &samples, &format!("Эвал судьи адресата · {} {model} · {} сэмпл(а) на случай", adapter.label(), a.samples));
    std::fs::write(out.join("whom.md"), &summary).map_err(|e| e.to_string())?;
    println!("{summary}");
    Ok(samples.iter().all(|s| s.pass))
}

/// The eval of the dispatcher's observer «Исполнители»
/// (`docs/system-brain/observers.md`): every case `--samples` times, each
/// a fresh conversation of the CLI's quick voice on its fast model (or
/// `--model`), as the service asks it; `out/observe.jsonl` and `out/observe.md`.
fn observe_eval(a: &Args) -> Result<bool, String> {
    let cases = only(observe::parse(observe::BUILT_IN)?, &a.cases, |c| &c.id)?;
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let provider = if a.codex { Provider::CODEX } else { Provider::CLAUDE };
    let adapter = provider.adapter().ok_or("no such CLI")?;
    let program = nova_agent::detect::find(provider).ok_or_else(|| format!("{} is not installed", adapter.label()))?;
    let login = cli_home(provider, &out)?;
    let model = a.model.clone().or_else(|| nova_agent::roles::fast_model(provider).map(String::from));
    let mut ask = |question: &str| -> Result<String, String> {
        let spec = nova_agent::quick::Spec {
            program: program.clone(), model: model.clone(), effort: Some("low".into()), login: login.clone(),
            system: Some(nova_agent::observe::SYSTEM), wait: Some(nova_agent::observe::WAIT), fresh: true, ..Default::default()
        };
        adapter.quick_voice(spec).ok_or_else(|| format!("{} has no quick voice", adapter.label()))?.phrase(question)
    };
    // The language the observer's line is in, as the service gives the user's (`--lang`).
    let lang = match a.lang.as_str() { "en" => "English", "uk" => "Ukrainian", "sk" => "Slovak", _ => "Russian" };
    let mut samples = Vec::new();
    for case in &cases {
        for n in 1..=a.samples {
            let s = observe::sample(case, n, lang, &mut ask);
            eprintln!("{} #{n}: {} ({} ms) {:?}", case.id, if s.pass { "✓" } else { "✗" }, s.ms, s.line.as_deref().or(s.error.as_deref()));
            samples.push(s);
        }
    }
    let lines: Vec<String> = samples.iter().filter_map(|s| serde_json::to_string(s).ok()).collect();
    std::fs::write(out.join("observe.jsonl"), lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    let shown = model.unwrap_or_else(|| "default".into());
    let title = format!("Эвал наблюдателей Диспетчера · {} {shown} · {} сэмпл(а) на случай", adapter.label(), a.samples);
    let summary = observe::summary(&cases, &samples, &title);
    std::fs::write(out.join("observe.md"), &summary).map_err(|e| e.to_string())?;
    println!("{summary}");
    Ok(samples.iter().all(|s| s.pass))
}

/// A question to a CLI's quick voice as the service asks its observers and
/// scribe: its fast model (or `--model`), `system` ahead, no tools, each
/// question a fresh conversation; Codex with `codex`.
fn quick_ask(a: &Args, codex: bool, system: &'static str) -> Result<Box<follow::Ask>, String> {
    let provider = if codex { Provider::CODEX } else { Provider::CLAUDE };
    let adapter = provider.adapter().ok_or("no such CLI")?;
    let program = nova_agent::detect::find(provider).ok_or_else(|| format!("{} is not installed", adapter.label()))?;
    let out = a.out.clone().unwrap_or_default();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let login = cli_home(provider, &out)?;
    let model = a.model.clone().or_else(|| nova_agent::roles::fast_model(provider).map(String::from));
    Ok(Box::new(move |question: &str| {
        let adapter = provider.adapter().ok_or("no such CLI")?;
        let spec = nova_agent::quick::Spec {
            program: program.clone(), model: model.clone(), effort: Some("low".into()), login: login.clone(),
            system: Some(system), wait: Some(nova_agent::observe::WAIT), fresh: true, ..Default::default()
        };
        adapter.quick_voice(spec).ok_or_else(|| format!("{} has no quick voice", adapter.label()))?.phrase(question)
    }))
}

/// The language the observers' and the scribe's lines are in, as the service gives the user's (`--lang`).
fn lang(a: &Args) -> &'static str {
    match a.lang.as_str() { "en" => "English", "uk" => "Ukrainian", "sk" => "Slovak", _ => "Russian" }
}
