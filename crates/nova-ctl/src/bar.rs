// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl command-bar`: the command bar as the keyboard drives it —
//! open it, type a query, press its keys — and what it shows then: its
//! rows, or Nova's answer once she was asked.

use nova_ipc::{Client, CommandKey, Message, Request};

pub const USAGE: &str = "nova-ctl command-bar [open|close] [type TEXT] [up|down|left|right|enter|esc|tab]... [--json]
                                            drive the command bar; prints its rows (the selected one
                                            marked *) or Nova's answer; rows follow a query once its
                                            search answers, the answer as it streams in";

/// One step of the command line, in order.
#[derive(Debug, PartialEq)]
enum Step {
    Open(bool),
    Type(String),
    Key(CommandKey),
}

fn parse(args: &[&str]) -> Result<(Vec<Step>, bool), String> {
    let mut steps = Vec::new();
    let mut json = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        steps.push(match *arg {
            "open" => Step::Open(true),
            "close" => Step::Open(false),
            "type" => Step::Type(it.next().ok_or(format!("type needs the text\nusage: {USAGE}"))?.to_string()),
            "up" => Step::Key(CommandKey::Up),
            "down" => Step::Key(CommandKey::Down),
            "enter" => Step::Key(CommandKey::Enter),
            "esc" | "escape" => Step::Key(CommandKey::Escape),
            "tab" => Step::Key(CommandKey::Tab),
            "left" => Step::Key(CommandKey::Left),
            "right" => Step::Key(CommandKey::Right),
            "--json" => {
                json = true;
                continue;
            }
            other => return Err(format!("not a step of the command bar: {other}\nusage: {USAGE}")),
        });
    }
    Ok((steps, json))
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let (steps, json) = parse(args)?;
    let path = nova_ipc::socket_path();
    let mut c = Client::connect_to(&path).map_err(|e| format!("the NovaOS compositor is not reachable at {} ({e})", path.display()))?;
    let requests: Vec<Request> = match steps.is_empty() {
        true => vec![Request::CommandBar { open: None, text: None, key: None }],
        false => steps
            .into_iter()
            .map(|s| match s {
                Step::Open(open) => Request::CommandBar { open: Some(open), text: None, key: None },
                Step::Type(text) => Request::CommandBar { open: None, text: Some(text), key: None },
                Step::Key(key) => Request::CommandBar { open: None, text: None, key: Some(key) },
            })
            .collect(),
    };
    let mut last = None;
    for r in &requests {
        last = Some(c.request(r).map_err(|e| e.to_string())?);
    }
    match last {
        Some(Message::CommandBar { open, text, rows, selected, answer }) => {
            if json {
                let rows: Vec<_> = rows.iter().map(|r| serde_json::json!({ "title": r.title, "tag": r.tag })).collect();
                let answer = answer.map(|a| serde_json::json!({ "text": a.text, "phase": a.phase, "approval": a.approval, "session": a.session }));
                println!("{}", serde_json::json!({ "open": open, "text": text, "rows": rows, "selected": selected, "answer": answer }));
            } else if !open {
                println!("closed");
            } else if let Some(a) = answer {
                println!("«{text}» → Nova ({})", a.phase);
                println!("{}", a.text);
                if let Some(what) = a.approval {
                    println!("ждёт разрешения: {what}");
                }
            } else {
                println!("«{text}»");
                for (i, r) in rows.iter().enumerate() {
                    println!("{} {}  ({})", if i == selected { "*" } else { " " }, r.title, r.tag);
                }
            }
            Ok(())
        }
        Some(Message::Error { message }) => Err(message),
        other => Err(format!("unexpected answer: {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_in_order() {
        let (steps, json) = parse(&["open", "type", "тер", "down", "enter", "--json"]).unwrap();
        assert_eq!(steps, [Step::Open(true), Step::Type("тер".into()), Step::Key(CommandKey::Down), Step::Key(CommandKey::Enter)]);
        assert!(json);
        assert!(parse(&["type"]).is_err());
        assert!(parse(&["jump"]).is_err());
    }
}
