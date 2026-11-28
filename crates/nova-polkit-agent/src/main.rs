// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-polkit-agent`: NovaOS's polkit authentication agent. It registers
//! for the login session it runs in (the compositor starts it with the
//! desktop), sleeps on the system bus, and when a program of the session
//! asks for an administrator's action it shows a NovaOS window asking for
//! the password; `polkit-agent-helper-1` checks it with PAM. When another
//! agent already serves the session it exits quietly.
//!
//! The work is `nova-polkit`'s; this binary is the window ([`window`]),
//! the threads and the signals.

mod ask;
mod demo;

use nova_polkit::{
    agent::{self, subject, RegisterError, Registration, Subject},
    driver::{self, Driver, Input},
    helper::system::SystemHelper,
    prompt::tty::Tty,
};
use std::{process::ExitCode, sync::Arc};
use nova_polkit_agent::window::{self, mailbox::{Mailbox, WindowPrompt}};

const USAGE: &str = "nova-polkit-agent [--tty] [--session ID | --process PID]
  --tty           ask on this terminal instead of in a window (tests, no desktop)
  --session ID    register for login session ID (default: this process's session)
  --process PID   register for one process only, as pkttyagent --process does (tests)
  --demo-root     only show the dialog for a made-up root command, without polkit (to look at it)
  --demo-ask WHAT only show an agent's ask without a password: dnd, shortcut or wifi (to look at it)
  --ask WHAT [--detail TEXT] [--pid PID]
                  ask the user whether the agent above PID may WHAT («включить «Не беспокоить»»);
                  exit status 0: allowed, 1: declined (the compositor starts this)";

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    tty: bool,
    demo_root: bool,
    demo_ask: Option<String>,
    ask: Option<ask::Ask>,
    subject: Option<Subject>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--tty" => o.tty = true,
            "--demo-root" => o.demo_root = true,
            "--demo-ask" => o.demo_ask = Some(it.next().filter(|w| demo::ASKS.contains(&w.as_str())).ok_or("--demo-ask needs dnd, shortcut or wifi")?.clone()),
            "--ask" => o.ask.get_or_insert_with(Default::default).what = it.next().ok_or("--ask needs what is asked")?.clone(),
            "--detail" => o.ask.get_or_insert_with(Default::default).detail = it.next().ok_or("--detail needs a line")?.clone(),
            "--pid" => o.ask.get_or_insert_with(Default::default).pid = Some(it.next().and_then(|p| p.parse().ok()).ok_or("--pid needs a pid")?),
            "--session" => o.subject = Some(Subject::Session(it.next().ok_or("--session needs an id")?.clone())),
            "--process" => {
                let pid = it.next().and_then(|p| p.parse().ok()).ok_or("--process needs a pid")?;
                o.subject = Some(Subject::process(pid)?);
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    if o.ask.as_ref().is_some_and(|a| a.what.is_empty()) {
        return Err("--detail and --pid go with --ask".into());
    }
    Ok(o)
}

fn main() -> ExitCode {
    // Never with a library preloaded into it: the password is typed here.
    nova_envguard::guard("nova-polkit-agent");
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let opts = match parse(&args) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("{err}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    if opts.demo_root {
        demo::run();
        return ExitCode::SUCCESS;
    }
    if let Some(ask) = &opts.ask {
        return ask::run(ask);
    }
    if let Some(what) = &opts.demo_ask {
        demo::ask(what);
        return ExitCode::SUCCESS;
    }
    // Before any thread starts, so every thread inherits the mask and the
    // signals reach only the thread that waits for them.
    let signals = signals::block();
    match run(opts, signals) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

/// Tries to register before giving way to another agent: right after a
/// restart of NovaOS the previous agent may still be unregistering.
const TRIES: u32 = 3;

fn run(opts: Options, signals: signals::Set) -> Result<(), String> {
    let subject = match opts.subject {
        Some(s) => s,
        None => Subject::Session(subject::own_session(&agent::system().map_err(|e| e.to_string())?)?),
    };
    let locale = subject::locale(|k| std::env::var(k).ok());
    let (to_driver, inputs) = driver::channel();
    let mut tries = 0;
    let mut registration = loop {
        let conn = agent::system().map_err(|e| e.to_string())?;
        match Registration::register(conn, subject.clone(), &locale, to_driver.clone()) {
            Ok(r) => break r,
            Err(RegisterError::Taken(msg)) => {
                tries += 1;
                if tries >= TRIES {
                    tracing::info!(%msg, "another polkit agent serves this session; NovaOS's steps aside");
                    return Ok(());
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            Err(err) => return Err(err.to_string()),
        }
    };
    let mailbox = Arc::new(Mailbox::default());
    {
        let (to_driver, mailbox) = (to_driver.clone(), mailbox.clone());
        std::thread::Builder::new()
            .name("signals".into())
            .spawn(move || {
                let sig = signals::wait(&signals);
                tracing::info!(sig, "stopping");
                let _ = to_driver.send(Input::Stop);
                mailbox.stop();
            })
            .map_err(|e| e.to_string())?;
    }
    let helper = SystemHelper::default();
    let driver = if opts.tty {
        let d = Driver::new(Tty::new(), helper, to_driver);
        std::thread::Builder::new().name("polkit-agent".into()).spawn(move || d.run(inputs))
    } else {
        let d = Driver::new(WindowPrompt(mailbox.clone()), helper, to_driver);
        std::thread::Builder::new().name("polkit-agent".into()).spawn(move || d.run(inputs))
    }
    .map_err(|e| e.to_string())?;
    if !opts.tty {
        window::serve(mailbox);
    }
    let _ = driver.join();
    registration.unregister();
    Ok(())
}

/// SIGTERM (the compositor going away), SIGINT and SIGHUP, waited for on
/// a thread of their own.
mod signals {
    pub struct Set(libc::sigset_t);

    /// Blocks the signals in this thread and the threads it starts later.
    pub fn block() -> Set {
        // SAFETY: plain libc calls on a set this function owns.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::sigaddset(&mut set, s);
            }
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            Set(set)
        }
    }

    /// Sleeps until one of the signals comes; returns it.
    pub fn wait(set: &Set) -> i32 {
        let mut sig = 0;
        // SAFETY: the set was filled by `block`.
        unsafe { libc::sigwait(&set.0, &mut sig) };
        sig
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Options, String> {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn options() {
        assert_eq!(args(&[]).unwrap(), Options::default());
        assert_eq!(args(&["--tty", "--session", "2"]).unwrap(), Options { tty: true, subject: Some(Subject::Session("2".into())), ..Options::default() });
        assert!(matches!(args(&["--process", &std::process::id().to_string()]).unwrap().subject, Some(Subject::Process { .. })));
        assert!(args(&["--process", "x"]).is_err());
        assert!(args(&["--session"]).is_err());
        assert!(args(&["--frob"]).is_err());
        assert!(args(&["--demo-root"]).unwrap().demo_root);
        assert_eq!(args(&["--demo-ask", "dnd"]).unwrap().demo_ask.as_deref(), Some("dnd"));
        assert!(args(&["--demo-ask", "frob"]).is_err());
        let ask = args(&["--ask", "выключить Wi‑Fi", "--detail", "Связь пропадёт.", "--pid", "42"]).unwrap().ask.unwrap();
        assert_eq!(ask, ask::Ask { what: "выключить Wi‑Fi".into(), detail: "Связь пропадёт.".into(), pid: Some(42) });
        assert!(args(&["--pid", "42"]).is_err(), "a pid alone asks nothing");
    }
}
