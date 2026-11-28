// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Show an agent a picture and print its answer: a check that the CLI
//! sees pictures (`Session::say_with`), read-only.
//!
//! ```text
//! cargo run -p nova-agent --example look -- claude|codex PICTURE.png "Что на снимке?"
//! ```

use nova_agent::{Config, Decision, Event, Provider, Session};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [provider, picture, question] = args.as_slice() else {
        eprintln!("usage: look CLI PICTURE.png QUESTION");
        std::process::exit(2);
    };
    let provider = nova_agent::providers::find(provider).map_or_else(Provider::default, |a| a.id());
    let picture = std::fs::canonicalize(picture).unwrap_or_else(|e| panic!("{picture}: {e}"));
    let cwd = picture.parent().map(PathBuf::from).unwrap_or_else(|| "/".into());
    let config = Config { read_only: true, ..Config::new(provider, cwd) };
    let (session, events) = Session::start(config, None).unwrap_or_else(|e| panic!("{e}"));
    session.say_with(question, &[picture]).unwrap_or_else(|e| panic!("{e}"));
    for event in events {
        match event {
            Event::Text { delta, .. } => print!("{delta}"),
            Event::Approval(a) => {
                eprintln!("\n[denied: {}]", a.tool.summary());
                let _ = session.answer(&a.id, Decision::Deny);
            }
            Event::ToolStarted { tool, .. } => eprintln!("\n[tool: {}]", tool.summary()),
            Event::TurnFinished { ok, error } => {
                println!("\n[done ok={ok} {}]", error.unwrap_or_default());
                session.close();
            }
            Event::Error(e) => eprintln!("\n[error: {e}]"),
            Event::Exited { code } => {
                eprintln!("[exited {code:?}]");
                break;
            }
            _ => {}
        }
    }
}
