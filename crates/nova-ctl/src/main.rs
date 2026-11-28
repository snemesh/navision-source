// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-ctl`: NovaOS from the command line.
//!
//! Windows, desktops and the theme go through the compositor's control
//! socket ([`comp`]), and so do Wi‑Fi, sound and the rest of the control
//! centre ([`system`]), the tray ([`tray`]) and the music ([`media`]). `nova-ctl agent` talks to System Brain's agents the way the chat window
//! will: through the `nova-agentd` service, so a session started here goes
//! on after `nova-ctl` exits and can be picked up again, here or in the
//! window. `nova-ctl term` is the same agent inside the terminal's shell
//! ([`term`], `session/bashrc`). `nova-ctl record` records the screen
//! ([`record`]).

use chat::{ask, Chat, Look};
use nova_agent::{
    client::Client,
    detect,
    wire::{self, Entry, Message, Request, State},
    Autonomy, Provider,
};
use std::{process::ExitCode, sync::mpsc::Receiver};

mod bar;
mod board;
mod chat;
mod comp;
mod desk;
mod dispatch;
mod event;
mod hands;
mod history;
mod idle;
mod media;
mod profiles;
mod project;
mod github;
mod record;
mod frame_stats;
mod restart;
mod scanout;
mod system;
mod term;
mod tray;
mod voice;
mod waiting;

const USAGE: &str = "usage: nova-ctl agent status              which agent CLIs are installed and signed in
       nova-ctl agent list                sessions of nova-agentd
       nova-ctl agent waiting             what waits for you: permissions, question cards, questions in words
       nova-ctl agent [--cli ID | --claude | --codex | --profile NAME] [--auto] [--model M] [--cwd DIR] [--attach PATH]... [PROMPT...]
                                          new session (on the subscription, or an LLM profile);
                                          --attach gives the first message a file or picture (repeatable);
                                          without PROMPT or --attach, chat until an empty line
       nova-ctl agent attach ID           show a session and go on with it
       nova-ctl agent close ID [--with-work]  archive a session with everything under it
                                          (work in it only with --with-work)
       nova-ctl agent autopilot ID on|off a dispatcher decides for you in its tasks' work, or asks you again
                                          (yours alone: refused to a command an agent runs)
       nova-ctl agent restart             restart the nova-agentd service through NovaOS (a new build;
                                          sessions go on), as the top bar's Помощник popover does
       nova-ctl lock                      lock the screen with NovaOS's own lock screen (⌃⌘Q)";

fn main() -> ExitCode {
    nova_panic::install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // Its own exit codes: busy is not a failure ([`idle::BUSY_EXIT`]).
    if let ["agent", "when-idle", rest @ ..] = words.as_slice() {
        return idle::when_idle(rest);
    }
    let result = match words.as_slice() {
        ["agent", "status"] => {
            status();
            Ok(())
        }
        ["agent", "list"] => list(),
        ["agent", "waiting"] => waiting::run(),
        ["agent", "attach", id] => id.parse().map_err(|_| USAGE.to_string()).and_then(attach),
        ["agent", "close", id] => id.parse().map_err(|_| USAGE.to_string()).and_then(|id| close(id, false)),
        ["agent", "close", id, "--with-work"] => id.parse().map_err(|_| USAGE.to_string()).and_then(|id| close(id, true)),
        ["agent", "restart"] => restart(),
        ["agent", "busy"] => idle::busy(),
        ["agent", "wait-idle"] => idle::wait_idle(),
        ["agent", "autopilot", id, turn @ ("on" | "off")] => id.parse().map_err(|_| USAGE.to_string()).and_then(|id| autopilot(id, *turn == "on")),
        ["lock"] => lock(),
        ["agent", "profiles"] => profiles::list(),
        ["agent", "profile", "add", name, rest @ ..] => profiles::add(name, rest),
        ["agent", "profile", "rm", name] => profiles::remove(name),
        ["agent", "profile", ..] => Err(profiles::USAGE.trim_start().to_string()),
        ["agent", "dispatch", rest @ ..] => dispatch::run(rest),
        ["agent", "github", rest @ ..] => github::run(rest),
        ["agent", "event", rest @ ..] => event::run(rest),
        ["project", rest @ ..] => project::run(rest),
        ["agent", "history" | "continue" | "worktree", ..] => history::run(&words[1..]),
        ["agent", rest @ ..] => new(rest),
        ["term", rest @ ..] => term::run(rest),
        ["system", rest @ ..] => system::run(rest),
        ["control", rest @ ..] => system::control(rest),
        ["command-bar", rest @ ..] => bar::run(rest),
        ["tray", rest @ ..] => tray::run(rest),
        ["media", rest @ ..] => media::run(rest),
        [cmd, rest @ ..] if comp::COMMANDS.contains(cmd) => comp::run(cmd, rest),
        [cmd, rest @ ..] if hands::COMMANDS.contains(cmd) => hands::run(cmd, rest),
        [cmd, rest @ ..] if record::COMMANDS.contains(cmd) => record::run(rest),
        [cmd, rest @ ..] if restart::COMMANDS.contains(cmd) => restart::run(rest),
        [cmd, rest @ ..] if scanout::COMMANDS.contains(cmd) => scanout::run(rest),
        [cmd, rest @ ..] if frame_stats::COMMANDS.contains(cmd) => frame_stats::run(rest),
        [cmd, rest @ ..] if desk::COMMANDS.contains(cmd) => desk::run(cmd, rest),
        [cmd, rest @ ..] if voice::COMMANDS.contains(cmd) => voice::run(cmd, rest),
        _ => Err(format!("usage: {}\n       {}\n       {}\n       {}\n       {}\n{}\n{}\n{}\n{}\n{}\n{}\n       {}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}", comp::USAGE, system::USAGE, tray::USAGE, bar::USAGE, media::USAGE, hands::USAGE, record::USAGE, restart::USAGE, scanout::USAGE, frame_stats::USAGE, desk::USAGE, voice::USAGE, USAGE.replacen("usage: ", "       ", 1), idle::USAGE, dispatch::USAGE, profiles::USAGE, github::USAGE, event::USAGE, project::USAGE, history::USAGE)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if !err.is_empty() {
                eprintln!("{err}");
            }
            ExitCode::FAILURE
        }
    }
}

fn status() {
    for s in detect::all() {
        let state = match (&s.program, s.signed_in) {
            (None, _) => "not installed".to_string(),
            (Some(p), false) if s.error.is_some() => format!("cannot tell: {} ({})", s.error.as_deref().unwrap_or_default(), p.display()),
            (Some(p), false) => format!("not signed in ({})", p.display()),
            (Some(p), true) => format!("signed in: {} ({})", s.account, p.display()),
        };
        println!("{:<7} {state}", s.provider.label());
    }
}

fn connect() -> Result<(Client, Receiver<(u64, Entry)>), String> {
    let socket = wire::socket_path();
    Client::connect(&socket, None).map_err(|e| format!("nova-agentd is not running ({}: {e}); start it with scripts/nova-agentd", socket.display()))
}

fn request(client: &mut Client, req: Request) -> Result<Message, String> {
    client.request(&req).map_err(|e| e.to_string())
}

fn list() -> Result<(), String> {
    let (mut client, _) = connect()?;
    let Message::Sessions { sessions, .. } = request(&mut client, Request::List)? else { return Err("unexpected reply".into()) };
    for s in sessions {
        let on = s.profile.as_deref().unwrap_or(s.provider.label());
        let of = s.parent.map(|p| format!("↳ {p} ")).unwrap_or_default();
        println!("{:>4}  {:<8} {:<7} {of}{}  \x1b[2m{}\x1b[0m", s.id, state(s.state), on, if s.title.is_empty() { "—" } else { &s.title }, s.cwd);
    }
    Ok(())
}

/// The compositor restarts the service (`scripts/nova-agentd restart`)
/// and answers once the new one does.
fn restart() -> Result<(), String> {
    comp::connect()?.act(&nova_ipc::Request::RestartAgents).map_err(|e| e.to_string())?;
    println!("nova-agentd restarted");
    Ok(())
}

/// NovaOS locks the session with its own lock screen; the user's password opens it.
fn lock() -> Result<(), String> {
    comp::connect()?.act(&nova_ipc::Request::Lock).map_err(|e| e.to_string())?;
    println!("locked");
    Ok(())
}

/// Archive session `id` with its tree; work in it only `with_work`.
fn close(id: u64, with_work: bool) -> Result<(), String> {
    let (mut client, _) = connect()?;
    match request(&mut client, Request::CloseTree { id, with_work })? {
        Message::Kept { path, branch, why } => println!("worktree kept ({why}): {path} on {branch}; remove: nova-ctl agent worktree rm {path}"),
        Message::AtWork { going, working, .. } => {
            let who: Vec<String> = working.iter().map(|w| format!("{} ({:?})", w.id, w.why)).collect();
            let (n, who) = (working.len(), who.join(", "));
            return Err(format!("not archived: {n} of its {going} sessions are at work: {who}; again with --with-work to archive them too"));
        }
        _ => {}
    }
    Ok(())
}

/// Dispatcher `id`'s autopilot, as the Помощник's header button turns it.
fn autopilot(id: u64, on: bool) -> Result<(), String> {
    let (mut client, _) = connect()?;
    request(&mut client, Request::Autopilot { id, on }).map(|_| ())
}

fn new(args: &[&str]) -> Result<(), String> {
    let mut provider = Provider::default();
    let mut autonomy = Autonomy::Ask;
    let mut model = None;
    let mut profile = None;
    let mut cwd = std::env::current_dir().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    let mut prompt = Vec::new();
    let mut attachments = Vec::new();
    let mut args = args.iter();
    while let Some(&a) = args.next() {
        let mut val = || args.next().map(|v| v.to_string()).ok_or(format!("{a} needs a value"));
        match a {
            "--cli" => provider = cli(&val()?)?,
            flag if flag.starts_with("--") && nova_agent::providers::find(&flag[2..]).is_some() => provider = cli(&flag[2..])?,
            "--auto" => autonomy = Autonomy::Auto,
            "--model" => model = Some(val()?),
            "--profile" => profile = Some(val()?),
            "--cwd" => cwd = val()?,
            "--attach" => attachments.push(attachment(&val()?)?),
            "-h" | "--help" => return Err(USAGE.into()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}\n{USAGE}")),
            word => prompt.push(word),
        }
    }
    // A profile's API decides the CLI.
    if let Some(name) = &profile {
        provider = profiles::provider_of(name)?;
    }
    let once = !prompt.is_empty() || !attachments.is_empty();
    let first = if once { prompt.join(" ") } else { ask("> ").unwrap_or_default() };
    if first.trim().is_empty() && attachments.is_empty() {
        return Ok(());
    }
    let (mut client, entries) = connect()?;
    let Message::Created { id } = request(&mut client, Request::Create { provider, cwd, model, autonomy, profile, role: Default::default(), parent: None })? else {
        return Err("unexpected reply".into());
    };
    request(&mut client, Request::Attach { id, after: 0 })?;
    request(&mut client, Request::Say { id, text: first, attachments, follow: Default::default(), aside: None, reaction: None, heard: false })?;
    Chat::new(client, id, once, Look::Full).run(&entries)
}

fn attach(id: u64) -> Result<(), String> {
    let (mut client, entries) = connect()?;
    let Message::Attached { info, last_seq, pending } = request(&mut client, Request::Attach { id, after: 0 })? else {
        return Err("unexpected reply".into());
    };
    println!("\x1b[2m● session {} · {} · {}\x1b[0m", info.id, info.provider.label(), info.cwd);
    let mut chat = Chat::new(client, id, false, Look::Full);
    chat.live_from = last_seq + 1;
    chat.pending = pending.into_iter().collect();
    // The journal is already queued: show it, then answer what still waits.
    for (_, entry) in entries.try_iter().collect::<Vec<_>>() {
        if !chat.show(entry)? {
            return Ok(());
        }
    }
    if chat.pending.is_empty() && matches!(info.state, State::Idle | State::Asleep) && !chat.next()? {
        return Ok(());
    }
    chat.run(&entries)
}

fn state(s: State) -> &'static str {
    match s {
        State::Asleep => "asleep",
        State::Idle => "idle",
        State::Working => "working",
        State::Waiting => "waiting",
        State::Unknown => "unknown",
    }
}

/// A file to attach, as the service needs it: absolute (the service runs
/// elsewhere), and checked here, before a session is created for it: it
/// is there and is no folder (the service takes files only).
fn attachment(path: &str) -> Result<String, String> {
    let full = std::path::absolute(path).map_err(|e| format!("{path}: {e}"))?;
    match std::fs::metadata(&full) {
        Ok(meta) if meta.is_dir() => Err(format!("{path} is a folder: only files can be attached (name the folder in the message instead)")),
        Ok(_) => Ok(full.to_string_lossy().into_owned()),
        Err(e) => Err(format!("{path}: {e}")),
    }
}

/// The agent CLI named `id` (`--cli gemini`, or `--codex` for short).
pub(crate) fn cli(id: &str) -> Result<Provider, String> {
    nova_agent::providers::find(id).map(|a| a.id()).ok_or_else(|| format!("no agent CLI «{id}»: {}", nova_agent::providers::ids()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachments_must_be_files_that_are_there() {
        let dir = std::env::temp_dir().join(format!("nova-ctl-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(attachment(file.to_str().unwrap()), Ok(file.to_string_lossy().into_owned()));
        assert!(attachment(dir.to_str().unwrap()).unwrap_err().contains("is a folder"));
        assert!(attachment(dir.join("none.txt").to_str().unwrap()).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
