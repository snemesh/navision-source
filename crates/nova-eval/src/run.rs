// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One sample of a case: its world served, the dispatcher started on
//! this build's texts, each turn said and graded. How the dispatcher is
//! started is the caller's ([`Start`]): the real CLI ([`Cli`]) or a
//! stand-in in tests.

use crate::agent::{Dispatcher, Heard};
use crate::case::{Case, Kind};
use crate::follow::{Follow, Kept};
use crate::serve::Served;
use crate::texts::{Texts, Told};
use crate::world::World;
use nova_agent::{wire, Config, Endpoint, Provider};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::Instant,
};

/// What a sample's dispatcher is started with: what it is told, its own
/// folder, and the environment that points its tools at the sample's
/// world.
pub type Start<'a> = dyn Fn(&Told, &Path, Vec<(String, String)>) -> Result<Box<dyn Dispatcher>, String> + Sync + 'a;

/// How the machine is described to the dispatcher: made up, the same in
/// every run, so a run on another computer reads alike.
pub const MACHINE: &str = "This machine: box, Ubuntu 26.04 LTS, user user.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sample {
    pub case: String,
    pub kind: Kind,
    pub n: usize,
    pub model: String,
    pub pass: bool,
    /// The run failed for a reason that is not the text (the CLI, a
    /// server): left out of the pass rates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub turns: Vec<TurnRow>,
    pub seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnRow {
    /// What the dispatcher heard.
    pub said: String,
    pub heard: Heard,
    pub failures: Vec<String>,
    /// The scribe's journal after this turn (`--follow scribe`), or why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<String>,
}

/// Sample `n` of `case`, in folder `scratch`.
pub fn sample(case: &Case, n: usize, model: &str, texts: &dyn Texts, start: &Start, scratch: &Path, follow: &Follow) -> Sample {
    let began = Instant::now();
    let mut done = Sample { case: case.id.clone(), kind: case.kind, n, model: model.to_string(), pass: false, error: None, turns: Vec::new(), seconds: 0.0 };
    if let Err(err) = turns(case, texts, start, scratch, follow, &mut done) {
        done.error = Some(err);
    }
    done.pass = done.error.is_none() && done.turns.iter().all(|t| t.failures.is_empty());
    done.seconds = began.elapsed().as_secs_f64();
    done
}

fn turns(case: &Case, texts: &dyn Texts, start: &Start, scratch: &Path, follow: &Follow, done: &mut Sample) -> Result<(), String> {
    let dir = scratch.join(format!("{}-{}", case.id, done.n));
    let home = dir.join("home");
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let config = dir.join("config");
    servers(case, &config)?;
    let world = Arc::new(Mutex::new(World::new(&case.world, Provider::CLAUDE.as_str(), None)?));
    let socket = socket();
    let _served = Served::start(world.clone(), &socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    let project = case.world.project.as_deref();
    let told = match case.world.secretary {
        true => texts.secretary()?,
        false => texts.dispatcher(MACHINE, project, case.world.autopilot)?,
    };
    let mut env = vec![
        (wire::SOCKET_VAR.to_string(), socket.to_string_lossy().into_owned()),
        // A secretary's tools (`nova-subtasks`) reach the world by the tasks' door, talking for the dispatcher.
        (wire::TASK_SOCKET_VAR.to_string(), socket.to_string_lossy().into_owned()),
        (wire::DISPATCHER_VAR.to_string(), crate::world::DISPATCHER.to_string()),
        ("XDG_CONFIG_HOME".to_string(), config.to_string_lossy().into_owned()),
    ];
    // A project's dispatcher: its tools know it by this, as nova-agentd tells them.
    if let Some(name) = project {
        env.push((wire::PROJECT_VAR.to_string(), crate::world::project_id(name)));
    }
    if case.world.autopilot {
        env.push((nova_agent::autopilot::VAR.to_string(), "1".to_string()));
    }
    // A secretary is a session of its own (its tools know it by TASK_VAR, as nova-agentd starts it), talking for the dispatcher.
    if case.world.secretary {
        env.push((wire::COMPANION_VAR.to_string(), crate::world::DISPATCHER.to_string()));
        env.push((wire::SECRETARY_VAR.to_string(), "1".to_string()));
        env.push((wire::TASK_VAR.to_string(), crate::world::SECRETARY.to_string()));
    }
    let mut dispatcher = start(&told, &home, env)?;
    let (mut kept, mut between) = (Kept::default(), None::<String>);
    for turn in &case.turns {
        let lines = world.lock().unwrap_or_else(PoisonError::into_inner).apply(&turn.updates)?;
        let said = match &turn.user {
            Some(user) => user.clone(),
            None if case.world.autopilot => {
                let lines: Vec<_> = std::iter::once(crate::texts::Line::Autopilot).chain(lines).collect();
                texts.updates(&lines)?
            }
            None => texts.updates(&lines)?,
        };
        // What `--follow` tells after the last turn comes with this turn's updates.
        let said = match between.take() {
            Some(lines) => format!("{said}\n{lines}"),
            None => said,
        };
        // The quick voice's note comes in the turn, right after its message.
        let said = match &turn.quick {
            Some(phrase) => format!("{said}\n\n{}", nova_agent::quick::note(phrase)),
            None => said,
        };
        // What NovaOS tells ahead of the message, in the service's order: the time away, then the answer not heard.
        let old = turn.unheard.map(|n| done.turns.get(n).map(|t| t.heard.text.trim().to_string()).ok_or(format!("no turn {n} before")));
        let old = old.transpose()?;
        let away = turn.away.map(|m| nova_agent::quick::away(m, "14:20"));
        let notes = nova_agent::quick::missed(away, old.iter().map(|t| nova_agent::quick::unheard(t, false)).collect());
        // Said aloud: the note that the answer is heard comes last, closest to the words, as the service puts it.
        let notes = if turn.voice && turn.user.is_some() { nova_agent::quick::spoken(notes) } else { notes };
        let said = nova_agent::quick::ahead(&notes, &said);
        let heard = dispatcher.turn(&said);
        if let Some(err) = &heard.error {
            done.error = Some(err.clone());
        }
        let mut failures = crate::grade::grade_turn(&turn.expect, &heard, turn.user.is_none());
        if let Some(phrase) = turn.quick.as_deref().filter(|_| turn.expect.goes_on) {
            failures.extend(crate::grade::goes_on(phrase, &heard.text));
        }
        if old.is_some() {
            failures.extend(crate::grade::retells(&heard.text));
        }
        let (next, journal) = crate::follow::after(follow, &mut kept, &said, &heard);
        between = next;
        done.turns.push(TurnRow { said, heard, failures, follow: journal });
        if done.error.is_some() {
            break;
        }
    }
    Ok(())
}

/// The case's model servers, where `nova-dispatch` reads them
/// (`$XDG_CONFIG_HOME/nova/llm-profiles.json`); their keys are none.
fn servers(case: &Case, config: &Path) -> Result<(), String> {
    use nova_agent::profiles::{MemoryKeyring, Profile, Profiles, Runner};
    let profiles = Profiles::new(config.join("nova/llm-profiles.json"), Arc::new(MemoryKeyring::default()));
    for s in &case.world.profiles {
        let runner = Runner { slots: s.slots, about: s.about.clone() };
        let base_url = "http://192.0.2.1:8080".into();
        let profile = Profile { aliases: Vec::new(), window: None, name: s.name.clone(), kind: nova_agent::ApiKind::Anthropic, base_url, model: None, runner };
        profiles.save(profile, None, None)?;
    }
    Ok(())
}

/// A socket path short enough for `sun_path`, apart for each sample.
fn socket() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!("nova-eval-{}-{}.sock", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// What starts the real dispatcher's CLI, as nova-agentd does for its
/// dispatcher: `dispatch` is `nova-dispatch`; `model` the model to run
/// (else the CLI's fast one), on `endpoint` if the run goes to a model
/// server; `env` more environment (the language, the CLI's own folder).
pub struct Cli {
    pub provider: Provider,
    pub dispatch: PathBuf,
    pub model: Option<String>,
    pub endpoint: Option<Endpoint>,
    pub env: Vec<(String, String)>,
}

impl Cli {
    pub fn config(&self, told: &Told, home: &Path, env: Vec<(String, String)>) -> Config {
        let mut config = Config::new(self.provider, home);
        config.model = self.model.clone().or_else(|| match self.endpoint {
            Some(_) => None,
            None => nova_agent::roles::fast_model(self.provider).map(String::from),
        });
        config.read_only = true;
        config.endpoint = self.endpoint.clone();
        // A secretary's tools are `nova-subtasks`, beside `nova-dispatch`.
        let program = match told.server.as_str() {
            "subtasks" => self.dispatch.with_file_name("nova-subtasks"),
            _ => self.dispatch.clone(),
        };
        config.mcp.push((told.server.clone(), program));
        config.allowed.extend(told.tools.iter().map(|t| (told.server.clone(), t.clone())));
        config.tools_up_front = told.tools_up_front;
        config.instructions = Some(told.instructions.clone());
        config.env = env.into_iter().chain(self.env.iter().cloned()).collect();
        config
    }

    pub fn start(&self, told: &Told, home: &Path, env: Vec<(String, String)>) -> Result<Box<dyn Dispatcher>, String> {
        let cli = crate::agent::Cli::start(self.config(told, home, env), &told.server)?;
        Ok(Box::new(cli))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texts::Line;

    /// Texts that say what they were given.
    struct Echo;

    impl Texts for Echo {
        fn dispatcher(&self, machine: &str, project: Option<&str>, _autopilot: bool) -> Result<Told, String> {
            let machine = format!("{machine}{}", project.map(|p| format!(" project {p}")).unwrap_or_default());
            Ok(Told { instructions: format!("instructions; {machine}"), server: "dispatch".into(), tools: vec!["tasks".into()], tools_up_front: true })
        }
        fn updates(&self, lines: &[Line]) -> Result<String, String> {
            Ok(format!("[updates] {}", serde_json::to_string(lines).unwrap()))
        }
    }

    /// A dispatcher that answers every message with the same words and
    /// keeps what it heard.
    struct Parrot(Arc<Mutex<Vec<String>>>);

    impl Dispatcher for Parrot {
        fn turn(&mut self, message: &str) -> Heard {
            self.0.lock().unwrap().push(message.to_string());
            Heard { text: "Готово, её делает Local agent.".into(), calls: vec![], error: None }
        }
    }

    #[test]
    fn a_sample_says_each_turn_and_grades_it() {
        let case: Case = serde_json::from_value(serde_json::json!({
            "id": "c", "kind": "bad", "source": "#705", "experience": "e",
            "world": { "profiles": [{ "name": "Local agent", "slots": 1 }], "tasks": [{ "id": 5, "title": "баги", "state": "working", "profile": "Local agent" }] },
            "turns": [
                { "user": "Кто делает задачу?", "expect": { "text_must": ["Local agent"] } },
                { "updates": [{ "task": { "id": 5, "state": "idle", "text": "Нашла два бага." } }], "expect": { "silent": true } }
            ]
        }))
        .unwrap();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (seen, envs) = (heard.clone(), Arc::new(Mutex::new(Vec::new())));
        let envs_seen = envs.clone();
        let start = move |told: &Told, home: &Path, env: Vec<(String, String)>| -> Result<Box<dyn Dispatcher>, String> {
            assert!(told.instructions.ends_with(MACHINE) && home.is_dir());
            envs_seen.lock().unwrap().extend(env);
            Ok(Box::new(Parrot(seen.clone())))
        };
        let scratch = std::env::temp_dir().join(format!("nova-eval-run-{}", std::process::id()));
        let s = sample(&case, 1, "haiku", &Echo, &start, &scratch, &Follow::None);
        assert_eq!(s.error, None);
        assert!(s.turns[0].failures.is_empty() && !s.turns[1].failures.is_empty() && !s.pass, "{:?}", s.turns);
        let heard = heard.lock().unwrap();
        assert_eq!(heard[0], "Кто делает задачу?");
        assert!(heard[1].starts_with("[updates] [{\"task\"") && heard[1].contains("Нашла два бага."), "{}", heard[1]);
        let envs = envs.lock().unwrap();
        let config = envs.iter().find(|(k, _)| k == "XDG_CONFIG_HOME").map(|(_, v)| PathBuf::from(v)).unwrap();
        let profiles = std::fs::read_to_string(config.join("nova/llm-profiles.json")).unwrap();
        assert!(profiles.contains("Local agent"), "nova-dispatch reads the case's servers: {profiles}");
        assert!(envs.iter().any(|(k, v)| k == wire::DISPATCHER_VAR && v == "1"));
        let _ = std::fs::remove_dir_all(scratch);
    }

    #[test]
    fn the_cli_is_started_as_nova_agentd_starts_its_dispatcher() {
        let told = Told { instructions: "speak".into(), server: "dispatch".into(), tools: vec!["tasks".into(), "close_task".into()], tools_up_front: true };
        let cli = Cli { provider: Provider::CLAUDE, dispatch: "/b/nova-dispatch".into(), model: None, endpoint: None, env: vec![("NOVA_LANG".into(), "ru".into())] };
        let c = cli.config(&told, Path::new("/s/home"), vec![("A".into(), "1".into())]);
        assert!(c.read_only, "eyes only");
        assert_eq!(c.model.as_deref(), nova_agent::roles::fast_model(Provider::CLAUDE), "the fast model");
        assert_eq!(c.mcp, [("dispatch".to_string(), PathBuf::from("/b/nova-dispatch"))]);
        assert_eq!(c.allowed.len(), 2);
        assert!(c.tools_up_front, "#830: as the service tells, no tool search");
        assert_eq!(c.env, [("A".to_string(), "1".to_string()), ("NOVA_LANG".to_string(), "ru".to_string())]);
    }
}
