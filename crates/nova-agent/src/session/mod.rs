// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A running CLI: a reader thread turns its output into events, a writer
//! thread ([`input`]) feeds its input, so the session's methods never wait
//! for the CLI; [`fn@stop`] ends it with what it started.

mod input;
mod stop;

use crate::words::agents as w;
use crate::{detect, rewind::Rewind, Config, Control, Decision, Event, Protocol};
use input::Input;
use nova_child::read::{self, Line};
use std::{
    collections::VecDeque,
    io::{self, BufReader},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex, PoisonError},
    time::Duration,
};

/// Called after new events are queued, so the shell's loop wakes up.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Last lines of the CLI's stderr kept for an error after it exits.
const STDERR_LINES: usize = 20;
/// The longest stderr line kept for the error tail. Why: the tail is a
/// few lines shown in the chat when the CLI fails, and a CLI may print a
/// whole JSON dump as one line. What it cuts: such a line is left out of
/// the tail and is not kept anywhere (the CLI itself and its output are
/// untouched). Who sees it: the user, in a shorter error text.
const STDERR_LINE: usize = 64 * 1024;
/// The longest line of the CLI's output taken: each line is one message of
/// its protocol, held whole until it ends (Go's `bufio.Scanner` bounds its
/// tokens the same way, `ErrTooLong`).
///
/// - Why: without it a CLI that writes without a line break would take all
///   the service's memory.
/// - What it cuts: one such message, skipped to its end; the reader goes on
///   with the next line and the chat says what was left out.
/// - Big work: the largest real lines are tool results (a file read, a
///   picture in base64) and the CLIs cut those themselves to megabytes;
///   this is a hundred times that.
/// - Who sees it: the user, as an error line in the chat.
pub const OUTPUT_LINE: usize = 256 * 1024 * 1024;
/// How long the reader waits for the CLI to exit after its output closed.
/// Why: a CLI closes its output as it exits, so its exit code follows at
/// once; one that closed its output and lives on is broken. What it cuts:
/// such a CLI is stopped ([`fn@stop`]) and its exit counts as unknown. Under
/// load: exiting is a few system calls, seconds are plenty; no work of the
/// agent's runs here (its turn is over: nothing reads its output). Who
/// sees it: the chat, as the agent's end without a code.
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// How long the reader waits, after a failed CLI exited, for its stderr to
/// be read to the end before the error is made of the last lines. Why: the
/// stderr thread reads on its own and may still be behind, and the last
/// line is mostly why it failed. What it cuts: only a stderr some child of
/// the CLI inherited and holds open past its exit; the error then has the
/// lines read so far. Under load: what is left is at most a pipe's buffer,
/// read in milliseconds. Who sees it: the user, in the error text.
const STDERR_DRAIN: Duration = Duration::from_secs(1);
/// How long a stopped CLI gets to finish (write its session, stop its
/// tools) before SIGTERM, and after SIGTERM before SIGKILL. Why: a CLI is
/// stopped when it is no longer wanted (idle, closed, configured anew), and
/// its tools would outlive it otherwise. What it cuts: whatever of its
/// group still runs after both periods, killed; a command the agent left
/// running in the background keeps it awake instead (the hub's idle check),
/// so no work the user waits for is cut. Who sees it: nobody; the next
/// message resumes the agent's session.
const GRACE: Duration = Duration::from_secs(3);
/// How many events wait for whoever takes them before the reader stops
/// reading the CLI's output.
///
/// - Why: an owner that takes events slower than the CLI writes them would
///   otherwise hold them all in memory.
/// - What it cuts: nothing is lost; the reader waits, the CLI's output pipe
///   fills, and the CLI waits on its write (the pipe's own backpressure).
///   Nothing the reader waits for waits for it: the session's methods never
///   wait for the reader, and the owner is woken before the reader waits.
/// - Under load: a turn's events come in hundreds; a thousand is a long
///   burst of text deltas, taken in a moment by an owner that is not stuck.
/// - Who sees it: nobody, unless the owner stops taking events; then the
///   agent stands still until it takes them again.
pub const EVENTS: usize = 1024;

pub struct Session {
    child: Arc<Mutex<Child>>,
    /// The CLI's process id, read without the lock.
    pid: u32,
    input: Input,
    protocol: Arc<Mutex<Box<dyn Protocol>>>,
    /// Checkpoints the session takes itself, for a CLI that keeps none
    /// ([`crate::rewind`]), and where their news goes.
    rewind: Option<Arc<dyn Rewind>>,
    events: mpsc::SyncSender<Event>,
    wake: Option<Waker>,
}

impl Session {
    /// The last step before the CLI starts, on the config it starts with
    /// (its cage's `HOME`, its account, its tools): NovaOS's tools as a
    /// catalog for a CLI that would carry them whole, then the CLI's own
    /// files ([`crate::providers::CliAdapter::prepare_launch`]). Blocking:
    /// in the startup executor, never the hub. An error refuses the start.
    pub fn prepare(config: &mut Config) -> io::Result<()> {
        let adapter = config.provider.adapter().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no agent CLI «{}» is known", config.provider)))?;
        let defers = adapter.defers_tools(config);
        crate::tool_catalog::apply(config, defers);
        // As the CLI's process will have it: the config's last word, else this process's.
        let given = config.env.clone();
        let env = move |k: &str| given.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.clone()).or_else(|| std::env::var(k).ok());
        adapter.prepare_launch(config, &env)?;
        config.prepared = true;
        Ok(())
    }

    /// Start the CLI. Events arrive on the returned channel until
    /// [`Event::Exited`].
    ///
    /// Prepares `config` first ([`Self::prepare`]) unless it was: a
    /// caller with a thread of its own for that ([`Config::prepared`])
    /// keeps its own thread free of the files.
    pub fn start(config: Config, wake: Option<Waker>) -> io::Result<(Session, mpsc::Receiver<Event>)> {
        let mut config = config;
        if !config.prepared {
            Self::prepare(&mut config)?;
        }
        // On another computer the CLI is the host's own, by its name.
        let remote = config.cwd.to_str().and_then(crate::remote::of);
        let program = match (&config.program, remote) {
            (_, Some(_)) => std::path::PathBuf::from(config.provider.program()),
            (Some(p), None) => p.clone(),
            (None, None) => detect::find(config.provider)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{} is not installed", config.provider.program())))?,
        };
        let adapter = config.provider.adapter().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no agent CLI «{}» is known", config.provider)))?;
        let crate::providers::Launch { mut protocol, args, env } = adapter.launch(&config);
        let mut command = match remote {
            Some(r) => {
                let set: Vec<(String, String)> = config.env.iter().chain(&env.set).cloned().collect();
                let mut ssh = r.command(&program.to_string_lossy(), &args, &set, &env.remove);
                ssh.current_dir(nova_paths::xdg::home());
                ssh
            }
            None => {
                let mut command = match config.wrap.split_first() {
                    Some((wrapper, wrap)) => {
                        let mut c = Command::new(wrapper);
                        c.args(wrap).arg(program);
                        c
                    }
                    None => Command::new(program),
                };
                for key in &env.remove {
                    command.env_remove(key);
                }
                command.args(args).envs(config.env.iter().chain(&env.set).map(|(k, v)| (k, v))).current_dir(&config.cwd);
                command
            }
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // A group of its own: stopping it stops the MCP servers and
            // commands it started too.
            .process_group(0)
            .spawn()?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let input = match child.stdin.take().map(Input::start) {
            Some(Ok(input)) => input,
            failed => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed.and_then(Result::err).unwrap_or_else(|| io::Error::other("no input to the CLI")));
            }
        };
        if let Err(err) = input.send(protocol.hello()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        // A CLI that keeps no checkpoints gets git's, unless it only looks
        // or runs on another computer.
        let takes = !protocol.checkpoints() && !config.read_only && remote.is_none();
        let rewind = takes.then(|| Arc::new(crate::rewind::Git::new(&config.cwd)) as Arc<dyn Rewind>);
        let (tx, rx) = mpsc::sync_channel(EVENTS);
        let session = Session { pid: child.id(), child: Arc::new(Mutex::new(child)), input, protocol: Arc::new(Mutex::new(protocol)), rewind, events: tx.clone(), wake: wake.clone() };
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        // Closed as the stderr thread ends: its whole stderr is in the tail.
        let (read_out, stderr_read) = mpsc::channel::<()>();
        if let Some(stderr) = stderr {
            let tail = tail.clone();
            std::thread::Builder::new().name("nova-agent-stderr".into()).spawn(move || {
                let _read_out = read_out;
                for line in read::lines(BufReader::new(stderr), STDERR_LINE) {
                    let Line::Text(line) = line else { continue };
                    let mut tail = lock(&tail);
                    if tail.len() == STDERR_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
            })?;
        }
        let (child, input, protocol) = (session.child.clone(), session.input.clone(), session.protocol.clone());
        std::thread::Builder::new().name("nova-agent".into()).spawn(move || {
            let wake = || if let Some(w) = &wake { w() };
            for line in stdout.into_iter().flat_map(|s| read::lines(BufReader::new(s), OUTPUT_LINE)) {
                let step = match line {
                    Line::Text(line) => lock(&protocol).read(&line),
                    Line::TooLong(len) => {
                        tracing::warn!(len, "a line of the CLI's output past the limit, skipped");
                        crate::Step { events: vec![Event::Error(w::too_long(OUTPUT_LINE >> 20, len >> 20))], replies: Vec::new() }
                    }
                };
                // Replies never wait here: a CLI that does not read its
                // input must not stop its output being read.
                if let Err(err) = input.send(step.replies) {
                    tracing::warn!(%err, "a reply of the protocol did not reach the CLI");
                }
                if step.events.is_empty() {
                    continue;
                }
                for event in step.events {
                    if !deliver(&tx, event, &wake) {
                        return;
                    }
                }
                wake();
            }
            let code = stop::wait(&child, EXIT_WAIT).or_else(|| {
                // Its output closed but it lingers: stopped, and reaped.
                stop(&child);
                None
            });
            if code != Some(0) {
                let _ = stderr_read.recv_timeout(STDERR_DRAIN);
                // Its warnings at every start are no part of why it failed.
                let tail = lock(&tail).iter().filter(|l| !lock(&protocol).noise(l)).cloned().collect::<Vec<_>>().join("\n");
                if !tail.is_empty() {
                    let _ = tx.send(Event::Error(tail));
                }
            }
            let _ = tx.send(Event::Exited { code });
            wake();
        })?;
        Ok((session, rx))
    }

    /// Send a user message. It waits its turn if the agent is busy; the
    /// call never waits: a CLI that does not read gets an error
    /// ([`io::ErrorKind::WouldBlock`]), a gone one [`io::ErrorKind::BrokenPipe`].
    pub fn say(&self, text: &str) -> io::Result<()> {
        self.ready()?;
        let lines = lock(&self.protocol).say(text);
        self.send_message(lines)
    }

    /// A user message's lines, after a checkpoint of the files when the
    /// session takes them itself: on the messages' thread of the input, so
    /// neither the caller, nor the CLI's output, nor an answer or a stop
    /// sent meanwhile waits, and the CLI gets the message only once the
    /// files are kept.
    fn send_message(&self, lines: Vec<String>) -> io::Result<()> {
        let Some(rewind) = self.rewind.clone() else { return self.input.send(lines) };
        let (events, wake) = (self.events.clone(), self.wake.clone());
        let keep = Box::new(move || match rewind.checkpoint() {
            Ok(Some(id)) => {
                let wake = || if let Some(w) = &wake { w() };
                if deliver(&events, Event::Checkpoint { id }, &wake) {
                    wake();
                }
            }
            Ok(None) => {}
            // No checkpoint: the message still goes; going back to it is
            // not offered.
            Err(err) => tracing::warn!(%err, "no checkpoint of the files before a message"),
        });
        self.input.send_after(keep, lines)
    }

    /// Ask the running CLI for `control`. `Ok(false)`: it cannot while it
    /// runs (a mode then waits for its next start; a checkpoint the
    /// session took itself is rewound by whoever holds it, with
    /// [`crate::rewind::Git`], without the CLI).
    pub fn control(&self, control: &Control) -> io::Result<bool> {
        self.ready()?;
        match lock(&self.protocol).control(control) {
            Some(lines) => self.input.send(lines).map(|()| true),
            None => Ok(false),
        }
    }

    /// Send a user message with the pictures at `pictures` (PNG, JPEG,
    /// WebP or GIF), read here: Claude gets them inside the message, Codex
    /// by their paths.
    pub fn say_with(&self, text: &str, pictures: &[std::path::PathBuf]) -> io::Result<()> {
        let pictures = pictures.iter().map(|path| crate::Picture::read(path)).collect::<io::Result<Vec<_>>>()?;
        self.say_pictures(text, &pictures)
    }

    /// Send a user message with pictures already read (the service reads
    /// them off its hub's thread).
    pub fn say_pictures(&self, text: &str, pictures: &[crate::Picture]) -> io::Result<()> {
        self.ready()?;
        let lines = lock(&self.protocol).say_with(text, pictures);
        self.send_message(lines)
    }

    /// A user message into the running turn ([`crate::follow`]), with the
    /// pictures that go inside it; `Ok(false)`: the CLI cannot take it now
    /// and nothing was sent.
    pub fn steer(&self, text: &str, pictures: &[crate::Picture]) -> io::Result<bool> {
        self.ready()?;
        let Some(lines) = lock(&self.protocol).steer(text, pictures) else { return Ok(false) };
        self.send_message(lines).map(|()| true)
    }

    /// A note of the service's into the running turn ([`crate::Protocol::note`]);
    /// `Ok(false)`: the CLI cannot take it now and nothing was sent.
    pub fn note(&self, text: &str) -> io::Result<bool> {
        self.ready()?;
        let Some(lines) = lock(&self.protocol).note(text) else { return Ok(false) };
        self.send_message(lines).map(|()| true)
    }

    /// Answer a permission request.
    pub fn answer(&self, approval: &str, decision: Decision) -> io::Result<()> {
        self.ready()?;
        let lines = lock(&self.protocol).answer(approval, decision);
        self.input.send(lines)
    }

    /// Answer a question with options ([`crate::question`]) that came as
    /// a permission request: one answer per question.
    pub fn reply(&self, approval: &str, answers: &[String]) -> io::Result<()> {
        self.ready()?;
        let lines = lock(&self.protocol).reply(approval, answers);
        self.input.send(lines)
    }

    /// Stop what the agent is doing; the session stays open. The stop's
    /// lines go at once; the turns it ends by itself (messages that waited
    /// for a session not open yet) are told from the messages' thread, as a
    /// checkpoint is: the caller (the service's hub) never waits for the
    /// events' queue, which only it empties.
    pub fn interrupt(&self) -> io::Result<()> {
        self.ready()?;
        let crate::Step { events, replies } = lock(&self.protocol).interrupt();
        self.input.send(replies)?;
        if events.is_empty() {
            return Ok(());
        }
        let (tx, wake) = (self.events.clone(), self.wake.clone());
        let tell = Box::new(move || {
            let wake = || if let Some(w) = &wake { w() };
            if events.into_iter().all(|event| deliver(&tx, event, &wake)) {
                wake();
            }
        });
        self.input.send_after(tell, Vec::new())
    }

    /// The CLI's process: its wrapper's when it runs in one (`Config::wrap`).
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Close the CLI's input: it finishes and exits.
    pub fn close(&self) {
        self.input.close();
    }

    /// Whether a write may go, asked before the protocol is told anything:
    /// a refused message or answer leaves its state as it was (the user's
    /// answer stays pending and may be given again).
    fn ready(&self) -> io::Result<()> {
        // A CLI that exited takes nothing: told now, so the message is not
        // lost in a queue nobody reads (the hub starts it again). A child
        // being stopped holds its lock: not waited for.
        let exited = self.child.try_lock().is_ok_and(|mut c| matches!(c.try_wait(), Ok(Some(_)) | Err(_)));
        if exited {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the CLI has exited"));
        }
        self.input.ready()
    }
}

impl Drop for Session {
    /// Its input closes and it gets [`GRACE`] to finish, then its process
    /// group is stopped: off the caller's thread, which never waits.
    fn drop(&mut self) {
        self.close();
        let child = self.child.clone();
        let spawned = std::thread::Builder::new().name("nova-agent-stop".into()).spawn(move || stop(&child));
        if spawned.is_err() {
            let _ = lock(&self.child).kill();
        }
    }
}

/// Queue `event` for the session's owner; when [`EVENTS`] wait already,
/// wake the owner first and wait for room. False when the owner is gone.
fn deliver(tx: &mpsc::SyncSender<Event>, event: Event, wake: &dyn Fn()) -> bool {
    match tx.try_send(event) {
        Ok(()) => true,
        Err(mpsc::TrySendError::Full(event)) => {
            wake();
            tx.send(event).is_ok()
        }
        Err(mpsc::TrySendError::Disconnected(_)) => false,
    }
}

/// Stop the CLI whose input is closed, and what it started ([`fn@stop`]).
fn stop(child: &Mutex<Child>) {
    stop::stop_after(child, GRACE);
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Picture, Provider};
    use std::time::Instant;

    /// A session whose "CLI" is `script` run by `sh`, speaking Claude's protocol.
    fn fake(script: &str) -> (Session, mpsc::Receiver<Event>) {
        let mut config = Config::new(Provider::CLAUDE, "/");
        config.program = Some("/bin/true".into());
        config.wrap = vec!["sh".into(), "-c".into(), script.into(), "fake-cli".into()];
        Session::start(config, None).unwrap()
    }

    #[test]
    fn the_last_stderr_line_of_a_failed_cli_is_told() {
        // Its stderr read to the end before the error is made: before, the
        // reader often took the tail while the last lines were still unread.
        for run in 0..20 {
            let (_session, events) = fake("seq 1 8000 >&2; echo FATAL-boom >&2; exit 3");
            let told: Vec<Event> = events.iter().take_while(|e| !matches!(e, Event::Exited { .. })).collect();
            assert!(told.iter().any(|e| matches!(e, Event::Error(t) if t.contains("FATAL-boom"))), "run {run}: {told:?}");
        }
    }

    #[test]
    fn a_cli_that_does_not_read_its_input_never_holds_the_caller_up() {
        // Never reads stdin: before, the first big write blocked the hub.
        let (session, _events) = fake("exec sleep 30");
        let picture = Picture { path: "/s.png".into(), media_type: "image/png", bytes: vec![7; 6 * 1024 * 1024] };
        let started = Instant::now();
        let refused = (0..64).find_map(|_| session.say_pictures("что тут?", std::slice::from_ref(&picture)).err());
        assert!(started.elapsed() < Duration::from_secs(10), "every say came back at once: {:?}", started.elapsed());
        let err = refused.expect("the queue said no");
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        assert!(err.to_string().contains("не читает"), "{err}");
        let pid = session.pid();
        let dropped = Instant::now();
        drop(session);
        assert!(dropped.elapsed() < Duration::from_millis(500), "dropping it does not wait for the CLI");
        let deadline = Instant::now() + 3 * GRACE + Duration::from_secs(2);
        while std::path::Path::new(&format!("/proc/{pid}")).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists(), "the CLI was stopped");
    }

    #[test]
    fn a_cli_with_no_checkpoints_of_its_own_gets_git_ones_before_each_message() {
        let dir = std::env::temp_dir().join(format!("nova-session-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Command::new("git").arg("-C").arg(&dir).args(["init", "-q"]).status().unwrap().success());
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        // Codex keeps none: the session takes them. Its CLI here reads and says nothing.
        let mut config = Config::new(Provider::CODEX, &dir);
        config.program = Some("/bin/true".into());
        config.wrap = vec!["sh".into(), "-c".into(), "cat > /dev/null".into(), "fake-cli".into()];
        let (session, events) = Session::start(config, None).unwrap();
        session.say("привет").unwrap();
        // `git add` in a fresh repository of one file: milliseconds; the
        // wait only ends a hung test.
        let checkpoint = events.recv_timeout(Duration::from_secs(30)).expect("a checkpoint");
        let Event::Checkpoint { id } = checkpoint else { panic!("{checkpoint:?}") };
        assert!(id.starts_with(crate::rewind::git::PREFIX), "{id}");
        session.close();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// `ssh` here is `scripts`' own: it runs the host's command on this
    /// computer, in a home of its own, the CLI a script that answers.
    #[test]
    #[ignore = "needs PATH=<dir with a fake ssh> (scripts/check-agent-ssh)"]
    fn a_session_on_a_host_runs_its_cli_there() {
        let home = std::env::var("NOVA_FAKE_SSH_HOME").expect("NOVA_FAKE_SSH_HOME");
        std::fs::create_dir_all(format!("{home}/my work")).unwrap();
        let mut config = Config::new(Provider::CLAUDE, "ssh://fakehost/~/my work");
        config.program = Some("/nonexistent/claude".into());
        config.instructions = Some("Say «hi», then $HOME".into());
        let (session, events) = Session::start(config, None).unwrap();
        session.say("hi").unwrap();
        let finished = events.iter().find(|e| matches!(e, Event::TurnFinished { .. } | Event::Exited { .. }));
        assert!(matches!(finished, Some(Event::TurnFinished { ok: true, .. })), "{finished:?}");
        session.close();
        let ran = std::fs::read_to_string(format!("{home}/ran")).unwrap();
        assert!(ran.starts_with(&format!("{home}/my work|")), "in the folder on the host: {ran}");
        assert!(ran.contains("|Say «hi», then $HOME|"), "its words whole: {ran}");
    }

    #[test]
    fn a_stop_while_the_session_opens_ends_the_turn_through_the_events() {
        // #1131: a CLI that never answers its handshake held the chat
        // «working», and «Стоп» sent nothing and ended nothing.
        let mut config = Config::new(Provider::CODEX, "/");
        config.read_only = true;
        config.program = Some("/bin/true".into());
        config.wrap = vec!["sh".into(), "-c".into(), "cat > /dev/null".into(), "fake-cli".into()];
        let (session, events) = Session::start(config, None).unwrap();
        session.say("hi").unwrap();
        session.interrupt().unwrap();
        // Told from the input's thread at once: milliseconds; the wait only
        // ends a test that would hang without the fix.
        let end = std::iter::from_fn(|| events.recv_timeout(Duration::from_secs(30)).ok()).find(|e| matches!(e, Event::TurnFinished { .. }));
        assert!(end.as_ref().is_some_and(Event::is_stop), "{end:?}");
        session.close();
    }

    #[test]
    fn a_cli_that_reads_gets_messages_and_ends_on_close() {
        // Echoes the user's text back as Claude's result line.
        let script = r#"read hello; while read line; do echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'; done"#;
        let (session, events) = fake(script);
        session.say("hi").unwrap();
        let finished = events.iter().find(|e| matches!(e, Event::TurnFinished { .. } | Event::Exited { .. }));
        assert!(matches!(finished, Some(Event::TurnFinished { ok: true, .. })), "{finished:?}");
        session.close();
        let exited = events.iter().find(|e| matches!(e, Event::Exited { .. }));
        assert_eq!(exited, Some(Event::Exited { code: Some(0) }), "its input closed: it ended");
        assert_eq!(session.say("late").unwrap_err().kind(), io::ErrorKind::BrokenPipe, "a gone CLI is told apart from a stuck one");
    }

    #[test]
    fn events_nobody_takes_stop_the_cli_instead_of_piling_up() {
        // Writes far more turns than the queue holds, as fast as it can,
        // and notes how far it got.
        let n = 8 * EVENTS;
        let at = std::env::temp_dir().join(format!("nova-session-events-{}", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let script = format!(r#"i=0; while [ $i -lt {n} ]; do echo '{{"type":"result","subtype":"success","is_error":false,"result":"ok"}}'; i=$((i+1)); printf x >> {}; done"#, at.display());
        let (_session, events) = fake(&script);
        let written = || std::fs::metadata(&at).map_or(0, |m| m.len() as usize);
        // Nobody takes the events: the reader fills the queue and waits, the
        // pipe fills, and the CLI waits on its write.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut before = usize::MAX;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(300));
            let now = written();
            if now == before {
                break;
            }
            before = now;
        }
        assert!(before < n, "the CLI stood still before its end: {before} of {n}");
        // Taken again: it goes on, and nothing was lost on the way.
        let finished = events.iter().take_while(|e| !matches!(e, Event::Exited { .. })).filter(|e| matches!(e, Event::TurnFinished { .. })).count();
        assert_eq!(finished, n, "every turn arrived");
        let _ = std::fs::remove_file(&at);
    }

    #[test]
    fn a_full_queue_wakes_its_owner_before_it_waits() {
        // The owner takes events only when woken, like a window's loop.
        let (tx, rx) = mpsc::sync_channel(1);
        tx.send(Event::TurnStarted).unwrap();
        let woken = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let owner = {
            let woken = woken.clone();
            std::thread::spawn(move || {
                let (flag, cv) = &*woken;
                let mut flag = cv.wait_timeout_while(lock(flag), Duration::from_secs(10), |w| !*w).unwrap().0;
                assert!(*flag, "woken");
                *flag = false;
                rx.iter().take(2).count()
            })
        };
        let wake = || {
            let (flag, cv) = &*woken;
            *lock(flag) = true;
            cv.notify_all();
        };
        assert!(deliver(&tx, Event::TurnStarted, &wake), "it waited for room and got it");
        assert_eq!(owner.join().unwrap(), 2);
    }
}
