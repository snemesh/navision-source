// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl agent dispatch`: the dispatcher — the voice of NovaOS — in
//! text, without voice. Attaches to the user's dispatcher (made on first
//! use), says the prompt, and prints its replies and the task updates the
//! service tells it, as they come; lines typed meanwhile go to it too. It
//! keeps listening until Ctrl+C: updates come whenever the tasks move.

use crate::chat::{Chat, Look};
use nova_agent::{
    wire::{Entry, Message, Request},
    Autonomy,
};
use std::{io::BufRead, sync::mpsc};

pub const USAGE: &str = "       nova-ctl agent dispatch [--cli ID | --claude | --codex] [--model M] [--auto] [--project ID] [PROMPT...]
                                          talk to the dispatcher (made on first use: --cli ID or --<id>, --model;
                                          --auto lets its tasks act alone; --project: that project's dispatcher,
                                          on the agent of its role); prints its replies and the tasks'
                                          updates until Ctrl+C, and sends the lines typed meanwhile";

/// What the loop takes in: the service's entries and the user's lines.
enum Input {
    Entry(Entry),
    Line(String),
    End,
}

pub fn run(args: &[&str]) -> Result<(), String> {
    let (mut provider, mut model, mut autonomy, mut project) = (None, None, None, None);
    let mut prompt = Vec::new();
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        match a {
            "--cli" => provider = Some(crate::cli(args.next().ok_or("--cli needs a value")?)?),
            flag if flag.starts_with("--") && nova_agent::providers::find(&flag[2..]).is_some() => provider = Some(crate::cli(&flag[2..])?),
            "--auto" => autonomy = Some(Autonomy::Auto),
            "--model" => model = Some(args.next().ok_or("--model needs a value")?.to_string()),
            "--project" => project = Some(args.next().ok_or("--project needs a value")?.to_string()),
            "-h" | "--help" => return Err(USAGE.trim_start().into()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}\n{}", USAGE.trim_start())),
            word => prompt.push(word),
        }
    }
    let (mut client, entries) = crate::connect()?;
    let id = match client.request(&Request::Dispatcher { provider, model, autonomy, project }).map_err(|e| e.to_string())? {
        Message::Created { id } => id,
        Message::Error { message } => return Err(message),
        _ => return Err("unexpected reply".into()),
    };
    // Only what comes from now on: the history stays in the window.
    let Message::Attached { info, last_seq, .. } = client.request(&Request::Attach { id, after: u64::MAX }).map_err(|e| e.to_string())? else {
        return Err("unexpected reply".into());
    };
    let model = info.model.as_deref().unwrap_or(if info.project.is_some() { "its project's model" } else { "fast model" });
    println!("\x1b[2m● dispatcher {id} · {} · {model} · Ctrl+C to leave\x1b[0m", info.provider.label());
    let once = !prompt.is_empty();
    if once {
        client.request(&Request::say(id, prompt.join(" "))).map_err(|e| e.to_string())?;
    }
    let (tx, inputs) = mpsc::channel();
    let to = tx.clone();
    std::thread::spawn(move || {
        for (_, entry) in entries {
            if to.send(Input::Entry(entry)).is_err() {
                return;
            }
        }
        let _ = to.send(Input::End);
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(Input::Line(line)).is_err() {
                return;
            }
        }
        // Input ended: without a prompt there is nothing to wait for.
        if !once {
            let _ = tx.send(Input::End);
        }
    });
    // One turn at a time is shown; the chat never reads the terminal itself.
    let mut chat = Chat::new(client, id, true, Look::Full);
    chat.live_from = last_seq + 1;
    for input in inputs {
        match input {
            Input::Entry(entry) => {
                chat.show(entry)?;
            }
            Input::Line(line) if line.trim().is_empty() => {}
            Input::Line(line) => {
                if let Err(err) = chat.client.request(&Request::say(id, line)) {
                    println!("\x1b[31m! {err}\x1b[0m");
                }
            }
            Input::End => break,
        }
    }
    Ok(())
}
