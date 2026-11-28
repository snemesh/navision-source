// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl term`: System Brain inside the terminal's shell. The user types
//! «сделай каталог dev» at the prompt; `session/bashrc` sees that the line
//! names no command and asks [`route`] what it is: a command typed in the
//! Russian layout (fixed and run), or anything else for the agent, which
//! `nova-ctl term ask` gets. The agent picks and runs the commands itself
//! (in nova-agentd, as every agent of NovaOS), its answer streams into the
//! terminal, and a folder it names becomes the shell's (`--cd-file`).
//!
//! Every terminal has one conversation: its id is kept per terminal session
//! ([`store`]), so «а теперь удали его» knows what «его» is. The chat is an
//! ordinary session of the service and can be opened in Помощник too.
//!
//! A link printed in the terminal opens through [`open`].

pub mod markdown;
mod open;
mod prompt;
mod route;
mod store;

use crate::chat::{Chat, Look};
use nova_agent::{
    client::Client,
    wire::{self, Message, Request},
};
use prompt::Context;
use std::process::{Command, Stdio};

pub const USAGE: &str = "usage: nova-ctl term ask [--status N] [--cd-file F] [WORDS...]
                                                   ask the terminal's agent (no words: chat until an empty line);
                                                   a folder it writes to F becomes the shell's
       nova-ctl term route LINE                    `fix LINE` (the Russian layout retyped) and/or `ask [REQUEST]`, or fail
       nova-ctl term new                           the next request starts a new conversation
       nova-ctl term open [--session ID] [--reveal] LINK
                                                   open a link of the terminal: a page, a file (path:line in the editor),
                                                   a folder as the shell's own (in Files when busy or with --reveal)";

pub fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["route", line @ ..] => {
            let r = route::route(&line.join(" "));
            if let Some(fix) = &r.fix {
                println!("fix {fix}");
            }
            match &r.ask {
                Some(ask) if ask.is_empty() => println!("ask"),
                Some(ask) => println!("ask {ask}"),
                None => {}
            }
            if r.fix.is_none() && r.ask.is_none() {
                return Err(String::new());
            }
            Ok(())
        }
        ["new"] => {
            store::forget(&store::key());
            Ok(())
        }
        ["ask", rest @ ..] => ask(rest),
        ["open", rest @ ..] => open::run(rest),
        _ => Err(USAGE.into()),
    }
}

fn ask(args: &[&str]) -> Result<(), String> {
    let mut status = None;
    let mut cd_file = None;
    let mut words = Vec::new();
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        match a {
            "--status" => status = args.next().and_then(|s| s.parse().ok()),
            "--cd-file" => cd_file = args.next().map(|f| f.to_string()),
            "--" => words.extend(args.by_ref()),
            word => words.push(word),
        }
    }
    let request = words.join(" ");
    let once = !request.trim().is_empty();
    // Ctrl+C stops the agent's turn (on a thread of its own, below); the
    // signal must be blocked before the client starts its threads.
    let signals = interrupt::block();
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    let socket = wire::socket_path();
    let (mut client, entries) = Client::connect(&socket, None).map_err(|e| format!("\x1b[31mАгент NovaOS недоступен: nova-agentd не запущен ({e}).\x1b[0m"))?;
    let key = store::key();
    let (id, last_seq, first) = match store::load(&key).and_then(|id| attach(&mut client, id).map(|seq| (id, seq))) {
        Some((id, seq)) => (id, seq, false),
        None => {
            let chat = nova_brain::settings::read_new_chat(cwd.clone());
            let create = Request::Create { provider: chat.provider, cwd: cwd.clone(), model: chat.model, autonomy: chat.autonomy, profile: None, role: Default::default(), parent: None };
            let Message::Created { id } = client.request(&create).map_err(|e| e.to_string())? else { return Err("unexpected reply".into()) };
            store::save(&key, id);
            client.request(&Request::Attach { id, after: 0 }).map_err(|e| e.to_string())?;
            (id, 0, true)
        }
    };
    interrupt::watch(signals, id);
    let mut chat = Chat::new(client, id, once, Look::Terminal);
    chat.live_from = last_seq + 1;
    chat.last_seq = last_seq;
    // Without words, a chat: its first line goes with the terminal's context too.
    let request = match once {
        true => request,
        false => match crate::chat::ask("> ").filter(|l| !l.is_empty()) {
            Some(line) => line,
            None => return Ok(()),
        },
    };
    let ctx = Context { cwd, status, screen: screen(), first, cd_file };
    chat.client.request(&Request::say(id, prompt::message(&request, &ctx))).map_err(|e| e.to_string())?;
    chat.run(&entries)
}

/// Follow session `id` from its next entry on; its last `seq`, or `None`
/// when the service no longer has it.
fn attach(client: &mut Client, id: u64) -> Option<u64> {
    match client.request(&Request::Attach { id, after: u64::MAX }) {
        Ok(Message::Attached { last_seq, .. }) => Some(last_seq),
        _ => None,
    }
}

/// The last lines of this terminal (nova-keeper keeps them, or tmux for a
/// terminal from before it), unless the user keeps the screen to themself
/// (`NOVA_TERM_SCREEN=0`).
fn screen() -> String {
    if std::env::var("NOVA_TERM_SCREEN").is_ok_and(|v| v == "0") {
        return String::new();
    }
    if let Some(session) = nova_keep::this_session() {
        return nova_keep::dump(session, 60).unwrap_or_default();
    }
    let Ok(pane) = std::env::var("TMUX_PANE") else { return String::new() };
    let out = Command::new("tmux").args(["capture-pane", "-p", "-J", "-S", "-60", "-t", &pane]).stderr(Stdio::null()).output();
    out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Ctrl+C while the agent works: the first one stops its turn, a second one
/// leaves at once (the service finishes what it must).
mod interrupt {
    use super::*;
    use std::sync::atomic::Ordering;

    /// Block SIGINT for this thread and those it starts; the set to wait on.
    pub fn block() -> libc::sigset_t {
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGINT);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            set
        }
    }

    pub fn watch(set: libc::sigset_t, id: u64) {
        std::thread::spawn(move || {
            let mut stops = 0;
            loop {
                let mut sig = 0;
                if unsafe { libc::sigwait(&set, &mut sig) } != 0 {
                    return;
                }
                stops += 1;
                // A question waits for a line: nothing would read the answer.
                if stops > 1 || crate::chat::ASKING.load(Ordering::SeqCst) {
                    println!("\x1b[0m");
                    stop(id);
                    std::process::exit(130);
                }
                println!("\x1b[0m\n\x1b[2m⏹ останавливаю… (ещё раз Ctrl+C — выйти сразу)\x1b[0m");
                crate::chat::STOPPED.store(true, Ordering::SeqCst);
                stop(id);
            }
        });
    }

    fn stop(id: u64) {
        if let Ok((mut client, _)) = Client::connect(&wire::socket_path(), None) {
            let _ = client.request(&Request::Interrupt { id });
        }
    }
}
