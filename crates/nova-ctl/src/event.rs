// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl agent event NAME [FILE]`: a GitHub event to the tasks of
//! Помощник that run by one (`nova_agent::trigger`). NAME is the event's
//! name as GitHub gives it (`$GITHUB_EVENT_NAME`, a webhook's
//! `X-GitHub-Event`), its payload is FILE or stdin (`$GITHUB_EVENT_PATH`).
//! The step on build-node's runner calls it (`.github/workflows/events.yml`).
//! The payload is read here, so only what a run is told goes to the
//! service; one that no task can run by (CI passed, a PR closed) goes nowhere.

use nova_agent::{
    client::Client,
    trigger::payload,
    wire::{self, Message, Request},
};
use std::io::Read;

pub const USAGE: &str = "       nova-ctl agent event NAME [FILE]   a GitHub event (NAME: workflow_run, pull_request, issues…;
                                          its payload from FILE or stdin) to the tasks that run by one";

pub fn run(args: &[&str]) -> Result<(), String> {
    let (name, file) = match args {
        [name] => (*name, None),
        [name, file] => (*name, Some(*file)),
        _ => return Err(USAGE.trim_start().to_string()),
    };
    let bytes = match file {
        Some(path) => std::fs::read(path).map_err(|e| format!("{path}: {e}"))?,
        None => {
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| format!("stdin: {e}"))?;
            bytes
        }
    };
    let Some(event) = payload::parse(name, &bytes)? else {
        println!("{name}: no task runs by an event like this one (CI passed, another branch, a PR closed…)");
        return Ok(());
    };
    let said = format!("{} {} ({})", event.repo, event.said(), event.key());
    let socket = wire::socket_path();
    let (mut client, _) = Client::connect(&socket, None).map_err(|e| format!("nova-agentd is not running ({}: {e}): {said} is not told", socket.display()))?;
    match client.request(&Request::Github { event: Box::new(event) }).map_err(|e| e.to_string())? {
        Message::Ok => {
            println!("told nova-agentd: {said}");
            Ok(())
        }
        Message::Error { message } => Err(format!("nova-agentd: {message}")),
        other => Err(format!("nova-agentd answered {other:?}")),
    }
}
