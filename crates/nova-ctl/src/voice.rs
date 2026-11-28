// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl say`, `nova-ctl voices` and `nova-ctl voice-input`: «Голос
//! NovaOS» from the command line — text read aloud in the voice of
//! Settings → Голос through the compositor's one voice service, stopped,
//! the voices listed, and the engine that hears dictation chosen.

use nova_ipc::{Client, Event, Request, SpeechEnd, SpeechPriority};

pub const COMMANDS: [&str; 3] = ["say", "voices", "voice-input"];

pub const USAGE: &str = "nova-ctl say [--voice V] [--priority conversation|normal|notification] [--agent] [--wait] TEXT...
                                            read TEXT aloud in the voice of Settings → Голос; prints its id;
                                            --agent: as an agent (refused unless agents may speak);
                                            --wait: until it has been heard
       nova-ctl say --stop [ID]             silence speech ID, or every speech
       nova-ctl voices [--json]             the voices of the engine in use (* the chosen one)
       nova-ctl voice-input [ENGINE]        the engine that hears dictation (soniox, openai): shown, or chosen";

#[derive(Debug, PartialEq)]
enum Op {
    Say { request: Request, wait: bool },
    Stop(Option<u64>),
    Voices { json: bool },
    /// Show (`None`) or choose the recognition engine.
    Input(Option<String>),
}

fn parse(cmd: &str, args: &[&str]) -> Result<Op, String> {
    if cmd == "voice-input" {
        return match args {
            [] => Ok(Op::Input(None)),
            [engine] if !engine.starts_with('-') => Ok(Op::Input(Some(engine.to_string()))),
            _ => Err(USAGE.into()),
        };
    }
    if cmd == "voices" {
        return match args {
            [] => Ok(Op::Voices { json: false }),
            ["--json"] => Ok(Op::Voices { json: true }),
            _ => Err(USAGE.into()),
        };
    }
    if let ["--stop", rest @ ..] = args {
        return match rest {
            [] => Ok(Op::Stop(None)),
            [id] => Ok(Op::Stop(Some(id.parse().map_err(|_| format!("not a speech id: {id}"))?))),
            _ => Err(USAGE.into()),
        };
    }
    let (mut voice, mut priority, mut agent, mut wait, mut words) = (None, SpeechPriority::Normal, false, false, Vec::new());
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        match a {
            "--voice" => voice = Some(args.next().ok_or("--voice needs a value")?.to_string()),
            "--priority" => {
                priority = match *args.next().ok_or("--priority needs a value")? {
                    "conversation" => SpeechPriority::Conversation,
                    "normal" => SpeechPriority::Normal,
                    "notification" => SpeechPriority::Notification,
                    other => return Err(format!("conversation, normal or notification, not {other}")),
                }
            }
            "--agent" => agent = true,
            "--wait" => wait = true,
            "-h" | "--help" => return Err(USAGE.into()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}\n{USAGE}")),
            word => words.push(word),
        }
    }
    if words.is_empty() {
        return Err(USAGE.into());
    }
    Ok(Op::Say { request: Request::Speak { text: words.join(" "), voice, priority, utterance: None, more: false, agent }, wait })
}

pub fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let op = parse(cmd, args)?;
    let mut client = Client::connect().map_err(|e| format!("NovaOS is not reachable: {e}"))?;
    let err = |e: nova_ipc::Error| e.to_string();
    match op {
        Op::Say { request, wait } => {
            if wait {
                client.act(&Request::Subscribe).map_err(err)?;
            }
            let id = client.speak(&request).map_err(err)?;
            println!("{id}");
            if !wait {
                return Ok(());
            }
            loop {
                match client.next_event().map_err(err)? {
                    None => return Err("NovaOS closed the connection".into()),
                    Some(Event::SpeechEnded { utterance, reason }) if utterance == id => {
                        return match reason {
                            SpeechEnd::Done => Ok(()),
                            SpeechEnd::Stopped => Err("stopped".into()),
                            SpeechEnd::Cut => Err("cut off by a conversation".into()),
                        };
                    }
                    Some(Event::SpeechFailed { utterance, reason }) if utterance == id => return Err(reason),
                    Some(_) => {}
                }
            }
        }
        Op::Stop(utterance) => client.act(&Request::StopSpeech { utterance }).map_err(err),
        Op::Input(Some(engine)) => client.act(&Request::SetVoiceInput { engine }).map_err(err),
        Op::Input(None) => match client.request(&Request::SpeechStatus).map_err(err)? {
            nova_ipc::Message::SpeechStatus(status) => {
                println!("{}", status.hearing);
                Ok(())
            }
            other => Err(format!("unexpected answer: {other:?}")),
        },
        Op::Voices { json } => {
            let (engine, current, voices) = client.voices().map_err(err)?;
            if json {
                let value = serde_json::json!({ "engine": engine, "current": current, "voices": voices });
                println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
                return Ok(());
            }
            println!("{engine}: {}", if current.is_empty() { "the engine's own voice" } else { &current });
            for v in voices {
                let mark = if v.id == current { '*' } else { ' ' };
                let langs = if v.languages.is_empty() { String::new() } else { format!(" [{}]", v.languages.join(",")) };
                println!("{mark} {:<12} {:<6}{langs} {}", v.id, v.gender, v.description);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn say_takes_its_options_and_the_rest_is_the_text() {
        let op = parse("say", &["--voice", "Kirill", "--priority", "notification", "Сборка", "готова"]).unwrap();
        assert_eq!(
            op,
            Op::Say { request: Request::Speak { text: "Сборка готова".into(), voice: Some("Kirill".into()), priority: SpeechPriority::Notification, utterance: None, more: false, agent: false }, wait: false }
        );
        assert!(matches!(parse("say", &["--agent", "--wait", "Тест"]).unwrap(), Op::Say { request: Request::Speak { agent: true, .. }, wait: true }));
        assert_eq!(parse("say", &["--stop"]).unwrap(), Op::Stop(None));
        assert_eq!(parse("say", &["--stop", "7"]).unwrap(), Op::Stop(Some(7)));
        assert!(parse("say", &[]).is_err() && parse("say", &["--priority", "loud", "x"]).is_err() && parse("say", &["--stop", "x"]).is_err());
        assert_eq!(parse("voices", &["--json"]).unwrap(), Op::Voices { json: true });
        assert_eq!(parse("voice-input", &[]).unwrap(), Op::Input(None));
        assert_eq!(parse("voice-input", &["openai"]).unwrap(), Op::Input(Some("openai".into())));
        assert!(parse("voice-input", &["--x"]).is_err() && parse("voice-input", &["a", "b"]).is_err());
    }
}
