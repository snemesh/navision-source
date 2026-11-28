// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A CLI NovaOS does not ship goes the whole way of a session: an adapter
//! made here, and nothing else, starts a real process through
//! [`nova_agent::Session`], hears a message, answers, is stopped mid-turn
//! and closed, and shows in the lists Settings and the window choose from.
//! It is the proof that a new provider is one module and one line of the
//! registry (`nova_agent::providers`).

use super::world::World;
use crate::journal::tests::scratch;
use nova_agent::{
    detect, effort,
    providers::{self, CliAdapter, Launch},
    roles,
    wire::{Entry, Item, Message, Request},
    Config, Decision, Event, Protocol, Provider, Session, Step,
};

const ID: Provider = Provider::new("echo-agent");

/// An agent in a few lines of `sh`: it says it started, repeats what it
/// hears and ends the turn, but for «долго», which runs until stopped.
const AGENT: &str = r#"echo started
while read -r cmd rest; do
  case "$cmd" in
    say) echo "text:$rest"; [ "$rest" = "долго" ] || echo done ;;
    stop) echo stopped ;;
  esac
done"#;

struct Echo;

impl CliAdapter for Echo {
    fn id(&self) -> Provider {
        ID
    }
    fn label(&self) -> &'static str {
        "Эхо"
    }
    fn program(&self) -> &'static str {
        "sh"
    }
    fn launch(&self, config: &Config) -> Launch {
        let cwd = config.cwd.to_string_lossy().into_owned();
        Launch { protocol: Box::new(EchoProtocol { cwd }), args: vec!["-c".into(), AGENT.into()], env: Default::default() }
    }
}

/// Its wire protocol: a word and the rest of the line, both ways.
struct EchoProtocol {
    cwd: String,
}

impl Protocol for EchoProtocol {
    fn hello(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn read(&mut self, line: &str) -> Step {
        let events = match line.split_once(':').unwrap_or((line, "")) {
            ("started", _) => vec![Event::Started { session: "echo-1".into(), model: "echo".into(), cwd: self.cwd.clone() }],
            ("text", text) => vec![Event::TurnStarted, Event::Text { id: "t".into(), delta: text.into() }],
            ("done", _) => vec![Event::TurnFinished { ok: true, error: None }],
            ("stopped", _) => vec![Event::TurnFinished { ok: false, error: Some("остановлено".into()) }],
            _ => Vec::new(),
        };
        Step { events, replies: Vec::new() }
    }
    fn say(&mut self, text: &str) -> Vec<String> {
        vec![format!("say {}", text.replace('\n', " "))]
    }
    fn answer(&mut self, _: &str, _: Decision) -> Vec<String> {
        Vec::new()
    }
    fn interrupt(&mut self) -> Step {
        Step { events: Vec::new(), replies: vec!["stop".into()] }
    }
}

/// The agent's events the client saw, until one `until` takes.
fn heard_until(w: &mut World, until: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut heard = Vec::new();
    loop {
        let seen: Vec<Event> = w.seen().into_iter().filter_map(|e: Entry| if let Item::Agent { event } = e.item { Some(event) } else { None }).collect();
        let done = seen.iter().any(&until);
        heard.extend(seen);
        if done {
            return heard;
        }
        w.next();
    }
}

#[test]
fn a_third_cli_runs_a_whole_session_from_its_adapter_alone() {
    providers::register(Box::new(Echo)).unwrap();

    // The lists Settings and the window choose from know it.
    assert!(providers::all().iter().any(|a| a.id() == ID));
    assert_eq!((providers::find("Echo-Agent").map(|a| a.label()), ID.label()), (Some("Эхо"), "Эхо"));
    let status = detect::all().into_iter().find(|s| s.provider == ID).expect("its status is asked");
    assert!(status.program.is_some() && status.signed_in, "installed, and with no sign-in of its own ready: {status:?}");
    assert!(effort::levels(ID).is_empty() && roles::fast_model(ID).is_none() && detect::models(ID).is_empty(), "nothing it does not have");

    // The service runs it as it runs any CLI.
    let mut w = World::new(scratch());
    w.hub.start = std::sync::Arc::new(|config, _role| {
        let (session, events) = Session::start(config, None)?;
        Ok((Box::new(session) as Box<dyn super::Agent>, events))
    });
    let id = w.create_on(ID, None);
    assert!(matches!(w.ask(Request::Attach { id, after: 0 }), Message::Attached { .. }));
    assert_eq!(w.ask(Request::say(id, "привет")), Message::Ok);
    let heard = heard_until(&mut w, |e| matches!(e, Event::TurnFinished { .. }));
    assert!(heard.iter().any(|e| matches!(e, Event::Started { model, .. } if model == "echo")), "{heard:?}");
    assert!(heard.iter().any(|e| matches!(e, Event::Text { delta, .. } if delta == "привет")), "{heard:?}");
    assert!(heard.contains(&Event::TurnFinished { ok: true, error: None }));
    assert_eq!(w.hub.list()[0].provider, ID);

    // A long turn, stopped.
    assert_eq!(w.ask(Request::say(id, "долго")), Message::Ok);
    heard_until(&mut w, |e| matches!(e, Event::Text { delta, .. } if delta == "долго"));
    assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
    let heard = heard_until(&mut w, |e| matches!(e, Event::TurnFinished { .. }));
    assert!(heard.contains(&Event::TurnFinished { ok: false, error: Some("остановлено".into()) }), "{heard:?}");

    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(w.hub.list().is_empty());
}
