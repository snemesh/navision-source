// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The host door: agents' commands out of their cage (`nova_host`). Its
//! socket is bound into every task agent's cage; a connection carries one
//! command with the caller's stdin, stdout and stderr.
//!
//! On the connection's thread: the kernel names the caller and `/proc` its
//! ancestors ([`peer`]); `nova_host::kind` says whether the command only
//! looks. The hub's actor finds the session and, for a change, asks the
//! user ([`crate::hub::host`]); its verdict comes back on a channel. Then
//! the command runs outside the cage ([`run`]) with the caller's files and
//! its exit code goes back. A second thread blocks on the connection: when
//! the client goes (killed, timed out), the question is withdrawn or the
//! command's process group stopped. Nothing polls.

#[cfg(test)]
mod live;
pub mod peer;
pub mod run;

use crate::{
    actor::Msg,
    hub::host::{Ask, Verdict},
};
use nova_host::{
    kind::Kind,
    pass,
    wire::{self, Reply},
};
use run::Runner;
use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::Duration,
};

/// How long a stopped command gets after SIGTERM before SIGKILL.
const GRACE: Duration = Duration::from_secs(3);

/// What a connection's thread waits for.
enum Step {
    Verdict(Verdict),
    /// The client closed its end.
    Gone,
    /// The command ended with this code.
    Exited(i32),
}

/// Serve the host door.
pub fn serve(listener: UnixListener, hub: Sender<Msg>, runner: Arc<dyn Runner>) {
    let mut served = 0u64;
    nova_child::accept::serve_logged("a command", listener.incoming(), |stream| {
        served += 1;
        let (hub, runner, token) = (hub.clone(), runner.clone(), served);
        if let Err(err) = std::thread::Builder::new().name(format!("nova-agentd-host-{token}")).spawn(move || serve_one(token, stream, &hub, &*runner)) {
            tracing::warn!(%err, "cannot serve a command");
        }
    });
}

fn serve_one(token: u64, stream: UnixStream, hub: &Sender<Msg>, runner: &dyn Runner) {
    let mut out = &stream;
    let mut say = |reply: Reply| {
        let mut line = serde_json::to_vec(&reply).unwrap_or_default();
        line.push(b'\n');
        let _ = out.write_all(&line);
    };
    match take(token, &stream, hub, runner) {
        Ok(()) => {}
        Err(message) => say(Reply::Refused { message }),
    }
}

/// One command: read, judge, ask, run. `Err`: the refusal to send.
fn take(token: u64, stream: &UnixStream, hub: &Sender<Msg>, runner: &dyn Runner) -> Result<(), String> {
    let (line, fds) = pass::recv(stream, wire::LIMIT).map_err(|e| format!("bad request: {e}"))?;
    let ask: wire::Ask = serde_json::from_slice(&line).map_err(|e| format!("bad request: {e}"))?;
    let stdio: [_; 3] = fds.try_into().map_err(|_| "a command comes with its stdin, stdout and stderr".to_string())?;
    let change = match nova_host::kind(&ask.tool, &ask.argv) {
        Some(Kind::Look) => false,
        Some(Kind::Change) => true,
        Some(Kind::Refused(why)) => return Err(why.into()),
        None => return Err(format!("only {} go out of the cage", nova_host::ways_out())),
    };
    let peer = peer::of(stream).map_err(|e| e.to_string())?;
    let chain = peer.chain();
    if !peer.still_there() {
        return Err("the caller is gone".into());
    }
    let shown = nova_root::command_line(&[], &std::iter::once(ask.tool.clone()).chain(ask.argv.iter().cloned()).collect::<Vec<_>>());
    let (tx, steps) = mpsc::channel();
    lifeline(token, stream, tx.clone(), hub.clone());
    let reply = tx.clone();
    let ask_hub = Ask { token, chain, line: shown, cwd: ask.cwd.clone(), change, reply: Box::new(move |v| drop(reply.send(Step::Verdict(v)))) };
    hub.send(Msg::Host(ask_hub)).map_err(|_| "nova-agentd is stopping".to_string())?;
    let mut out = stream;
    loop {
        match steps.recv() {
            Ok(Step::Verdict(Verdict::Run)) => break,
            Ok(Step::Verdict(Verdict::Asking(line))) => {
                let mut text = serde_json::to_vec(&Reply::Asking { line }).unwrap_or_default();
                text.push(b'\n');
                let _ = out.write_all(&text);
            }
            Ok(Step::Verdict(Verdict::Refused(why))) => return Err(why),
            Ok(Step::Gone) | Err(_) => return Ok(()),
            Ok(Step::Exited(_)) => {}
        }
    }
    let mut child = runner.start(&ask.tool, &ask.argv, Path::new(&ask.cwd), stdio).map_err(|e| format!("{}: {e}", ask.tool))?;
    let group = child.id() as libc::pid_t;
    let waited = std::thread::Builder::new().name(format!("nova-agentd-host-wait-{token}")).spawn(move || {
        let code = child.wait().map_or(1, run::code);
        let _ = tx.send(Step::Exited(code));
    });
    if waited.is_err() {
        stop(group, &steps);
        return Err("cannot follow the command".into());
    }
    loop {
        match steps.recv() {
            Ok(Step::Exited(code)) => {
                let mut text = serde_json::to_vec(&Reply::Done { code }).unwrap_or_default();
                text.push(b'\n');
                let _ = out.write_all(&text);
                return Ok(());
            }
            Ok(Step::Gone) | Err(_) => {
                stop(group, &steps);
                return Ok(());
            }
            Ok(Step::Verdict(_)) => {}
        }
    }
}

/// Block on the connection until the client closes it, then say so here
/// and to the hub (which withdraws a question still waiting).
fn lifeline(token: u64, stream: &UnixStream, steps: Sender<Step>, hub: Sender<Msg>) {
    let Ok(mut watch) = stream.try_clone() else { return };
    let _ = std::thread::Builder::new().name(format!("nova-agentd-host-life-{token}")).spawn(move || {
        let mut buf = [0u8; 64];
        while matches!(watch.read(&mut buf), Ok(n) if n > 0) {}
        let _ = steps.send(Step::Gone);
        let _ = hub.send(Msg::HostGone(token));
    });
}

/// Stop the command's process group: SIGTERM, then SIGKILL after [`GRACE`].
fn stop(group: libc::pid_t, steps: &Receiver<Step>) {
    // SAFETY: kill(2) on the group the command was started in.
    unsafe { libc::kill(-group, libc::SIGTERM) };
    let deadline = std::time::Instant::now() + GRACE;
    loop {
        match steps.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(Step::Exited(_)) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => break,
        }
    }
    // SAFETY: as above.
    unsafe { libc::kill(-group, libc::SIGKILL) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_host::client::{self, Outcome};
    use std::{
        os::fd::{AsFd, OwnedFd},
        process::{Child, Command, Stdio},
        sync::Mutex,
    };

    /// Runs `script` in sh (`$0` the tool, then its arguments) and keeps its pid.
    struct Sh(&'static str, Arc<Mutex<Option<u32>>>);

    impl Runner for Sh {
        fn start(&self, tool: &str, argv: &[String], _cwd: &Path, [i, o, e]: [OwnedFd; 3]) -> std::io::Result<Child> {
            use std::os::unix::process::CommandExt;
            let child = Command::new("/bin/sh").arg("-c").arg(self.0).arg(tool).args(argv).stdin(Stdio::from(i)).stdout(Stdio::from(o)).stderr(Stdio::from(e)).process_group(0).spawn()?;
            *self.1.lock().unwrap() = Some(child.id());
            Ok(child)
        }
    }

    /// A door at a fresh socket, with a stand-in hub that gives every
    /// command `verdicts` and notes what it hears.
    fn door(script: &'static str, verdicts: Vec<Verdict>) -> (std::path::PathBuf, Receiver<String>, Arc<Mutex<Option<u32>>>) {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("host.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (hub, inbox) = mpsc::channel();
        let (heard_tx, heard) = mpsc::channel();
        std::thread::spawn(move || {
            for msg in inbox {
                match msg {
                    Msg::Host(ask) => {
                        let _ = heard_tx.send(format!("{} change={} chain0={}", ask.line, ask.change, ask.chain[0] == std::process::id()));
                        for v in &verdicts {
                            (ask.reply)(v.clone());
                        }
                    }
                    Msg::HostGone(_) => drop(heard_tx.send("gone".into())),
                    _ => {}
                }
            }
        });
        let pid = Arc::new(Mutex::new(None));
        let runner: Arc<dyn Runner> = Arc::new(Sh(script, pid.clone()));
        std::thread::spawn(move || serve(listener, hub, runner));
        (socket, heard, pid)
    }

    fn ask(argv: &str) -> wire::Ask {
        wire::Ask { tool: "systemctl".into(), argv: argv.split_whitespace().map(String::from).collect(), cwd: "/".into() }
    }

    /// Run `ask` at `socket` as the client does; what it printed and how it ended.
    fn call(socket: &Path, ask: &wire::Ask) -> (String, Outcome, Vec<String>) {
        let (mut out_r, out_w) = std::io::pipe().unwrap();
        let null = std::fs::File::open("/dev/null").unwrap();
        let mut asked = Vec::new();
        let outcome = client::run(socket, ask, [null.as_fd(), out_w.as_fd(), out_w.as_fd()], |l| asked.push(l.to_string())).unwrap();
        drop(out_w);
        let mut text = String::new();
        out_r.read_to_string(&mut text).unwrap();
        (text, outcome, asked)
    }

    #[test]
    fn a_look_runs_with_the_callers_files_and_its_code_comes_back() {
        let (socket, heard, _) = door(r#"echo "$0 $*"; exit 4"#, vec![Verdict::Run]);
        let (text, outcome, asked) = call(&socket, &ask("--user status nova-agentd"));
        assert_eq!((text.as_str(), outcome, asked.len()), ("systemctl --user status nova-agentd\n", Outcome::Ran(4), 0));
        assert_eq!(heard.recv().unwrap(), "systemctl --user status nova-agentd change=false chain0=true", "the kernel's pid, not the client's word");
    }

    #[test]
    fn the_other_tools_go_out_by_their_own_rules() {
        let (socket, heard, _) = door(r#"echo "$0 $*""#, vec![Verdict::Run]);
        // What the hub heard of each command, past the clients leaving.
        let heard = || heard.iter().find(|h| h != "gone").unwrap_or_default();
        let mut busctl = ask("--user list");
        busctl.tool = "busctl".into();
        assert_eq!(call(&socket, &busctl).0, "busctl --user list\n");
        assert_eq!(heard(), "busctl --user list change=false chain0=true");
        let mut run = ask("--user --wait true");
        run.tool = "systemd-run".into();
        assert_eq!(call(&socket, &run).1, Outcome::Ran(0));
        assert_eq!(heard(), "systemd-run --user --wait true change=true chain0=true", "it starts anything: a change");
        run.argv = vec!["true".into(), "--user".into()];
        assert!(matches!(call(&socket, &run).1, Outcome::Refused(why) if why.contains("busctl --user")), "an argument of the command is no scope");
    }

    #[test]
    fn a_change_is_asked_and_a_refusal_comes_back() {
        let (socket, heard, pid) = door("exit 0", vec![Verdict::Asking("systemctl --user restart x".into()), Verdict::Refused("отказано".into())]);
        let (_, outcome, asked) = call(&socket, &ask("--user restart x"));
        assert_eq!(outcome, Outcome::Refused("отказано".into()));
        assert_eq!(asked, ["systemctl --user restart x"], "the client tells why it waits");
        assert!(heard.recv().unwrap().contains("change=true"));
        assert_eq!(*pid.lock().unwrap(), None, "nothing ran");
    }

    #[test]
    fn what_never_leaves_is_refused_before_the_hub() {
        let (socket, heard, _) = door("exit 0", vec![Verdict::Run]);
        for argv in ["status ssh", "--user edit x.service"] {
            let (_, outcome, _) = call(&socket, &ask(argv));
            assert!(matches!(outcome, Outcome::Refused(_)), "{argv}: {outcome:?}");
        }
        let mut other = ask("--user status");
        other.tool = "/bin/sh".into();
        assert!(matches!(call(&socket, &other).1, Outcome::Refused(_)));
        assert!(heard.try_recv().is_err(), "the hub heard nothing of them");
    }

    #[test]
    fn the_whole_way_a_change_asks_in_the_chat_and_runs_on_allow() {
        use crate::hub::world::World;
        use nova_agent::{
            wire::{Item, Message, Request},
            Decision, Event,
        };
        let dir = crate::journal::tests::scratch();
        nova_agent::wire::private_dir(&dir).unwrap();
        let (w, inbox) = World::detached(dir.join("state"));
        // This test's process stands for the session's caged CLI.
        w.fakes.lock().unwrap().pid = Some(std::process::id());
        let (started, starts) = mpsc::channel();
        w.fakes.lock().unwrap().starts = Some(started);
        let (hub, client, seen) = (w.inbox.clone(), w.client.clone(), w.seen_rx);
        std::thread::spawn(move || crate::actor::run(w.hub, inbox));
        let ask_hub = |req: Request| {
            let (reply, answer) = mpsc::channel();
            hub.send(Msg::Request { client: client.clone(), req, reply }).unwrap();
            answer.recv_timeout(Duration::from_secs(5)).unwrap()
        };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id } = ask_hub(Request::Create { provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: nova_agent::Autonomy::Ask, profile: None, role: Default::default(), parent: None }) else { panic!() };
        ask_hub(Request::Attach { id, after: 0 });
        ask_hub(Request::say(id, "перезапусти службу"));
        // Say accepts the pending start. The host port must wait for the
        // fake CLI's pid to exist before attributing this process to it.
        assert_eq!(starts.recv_timeout(Duration::from_secs(5)).unwrap(), 1);

        let socket = dir.join("host.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let ran = Arc::new(Mutex::new(None));
        let runner: Arc<dyn Runner> = Arc::new(Sh(r#"echo "ran: $*""#, ran.clone()));
        let to_hub = hub.clone();
        std::thread::spawn(move || serve(listener, to_hub, runner));
        let caller = std::thread::spawn(move || call(&socket, &ask("--user restart nonexistent-xyz.service")));

        // The card in the chat: the session asks before changes.
        let card = loop {
            let line = seen.recv_timeout(Duration::from_secs(5)).unwrap();
            let Ok(Message::Entry { entry, .. }) = serde_json::from_str(&line) else { continue };
            if let Item::Agent { event: Event::Approval(a) } = entry.item {
                break a;
            }
        };
        assert_eq!(card.tool.summary(), "$ systemctl --user restart nonexistent-xyz.service");
        assert_eq!(ask_hub(Request::Answer { id, approval: card.id, decision: Decision::Allow }), Message::Ok);
        let (text, outcome, asked) = caller.join().unwrap();
        assert_eq!((text.as_str(), outcome), ("ran: --user restart nonexistent-xyz.service\n", Outcome::Ran(0)));
        assert_eq!(asked, ["systemctl --user restart nonexistent-xyz.service"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_client_that_goes_withdraws_its_question_or_stops_its_command() {
        let (socket, heard, _) = door("exit 0", vec![Verdict::Asking("systemctl --user restart x".into())]);
        let line = |a: &wire::Ask| format!("{}\n", serde_json::to_string(a).unwrap());
        let null = std::fs::File::open("/dev/null").unwrap();
        let stream = UnixStream::connect(&socket).unwrap();
        pass::send(&stream, line(&ask("--user restart x")).as_bytes(), &[null.as_fd(), null.as_fd(), null.as_fd()]).unwrap();
        let mut reply = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&stream), &mut reply).unwrap();
        assert!(reply.contains("asking"), "{reply}");
        drop(stream);
        assert!(heard.recv().unwrap().contains("change=true"));
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), "gone", "the hub withdraws it");

        let (socket, _heard, pid) = door("trap '' HUP; sleep 30 & sleep 30", vec![Verdict::Run]);
        let stream = UnixStream::connect(&socket).unwrap();
        pass::send(&stream, line(&ask("--user status")).as_bytes(), &[null.as_fd(), null.as_fd(), null.as_fd()]).unwrap();
        let started = std::time::Instant::now();
        let group = loop {
            if let Some(pid) = *pid.lock().unwrap() {
                break pid as libc::pid_t;
            }
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        };
        drop(stream);
        // SAFETY: signal 0 only asks whether the group is there.
        let alive = || unsafe { libc::kill(-group, 0) == 0 };
        while alive() {
            assert!(started.elapsed() < Duration::from_secs(10), "the command and its background child are stopped");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
