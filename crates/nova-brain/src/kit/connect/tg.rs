// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Telegram through `tg` (demo-knowledge's `telegram/`): the program the
//! agents already reach Telegram by, as an MCP server. `tg status --json`
//! says whether it is connected, `tg connect --json` signs in (QR code
//! first, [`super::protocol`]), `tg disconnect --json` ends the session.
//! The app key, the session and every secret stay in tg and the keyring;
//! this side only passes what the person typed to tg's stdin.
//!
//! The program is looked up when used (on a thread): `~/.local/bin/tg`,
//! where `telegram/install.sh` links it, else the `PATH`.

use super::protocol::{self, Answer, Status, Step};
use super::{Connector, Flow};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The last of what tg wrote to stderr kept to say why it ended: a
/// Python traceback ends with the error.
const KEPT: usize = 8 * 1024;

/// Read all of `from` as it comes (on a thread of its own, so a program
/// that writes much to stderr never blocks on a full pipe while its stdout
/// is read), keeping only the last [`KEPT`] bytes.
fn tail_of(mut from: impl Read) -> Vec<u8> {
    let (mut kept, mut chunk) = (Vec::new(), [0u8; 4096]);
    loop {
        match from.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                kept.extend_from_slice(&chunk[..n]);
                if kept.len() > KEPT {
                    kept.drain(..kept.len() - KEPT);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    kept
}

pub struct Tg;

fn command(args: &[&str]) -> Result<Command, String> {
    let tg = nova_agent::telegram::program().ok_or_else(|| crate::words::kit::no_tg().to_string())?;
    let mut c = Command::new(tg);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(c)
}

/// The last line of `said` that has words: why it failed.
fn last_words(said: &[u8]) -> String {
    let text = String::from_utf8_lossy(said);
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// How long `tg status` and `tg disconnect` may take to answer their one line.
/// Why: tg starts Python, reads its secrets from the keyring (`secret-tool`) and asks Telegram whether the
/// session is alive — a few seconds on a loaded machine; but with the keyring locked and its prompt closed
/// `secret-tool` waits for ever, and the thread that asked waited with it (#2252). What it cuts: a tg that
/// has not answered by then is killed with all it started; nothing is half done by a status, and a
/// disconnect cut short is asked again by the person. Who sees it: the connection's row says tg did not
/// answer and why that may be, and «Обновить» asks again.
const ANSWER_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// A short run of tg whose one line of JSON is its answer. Blocks, at most [`ANSWER_LIMIT`]: it may
/// go to Telegram (whether the session is alive), so it runs on a thread.
fn ask(args: &[&str]) -> Result<String, String> {
    answer_of(command(args)?, ANSWER_LIMIT)
}

/// The last line `c` (tg, or a stand-in in a test) writes before it ends, waited for at most `limit`.
fn answer_of(c: Command, limit: std::time::Duration) -> Result<String, String> {
    use nova_child::probe::{self, Error};
    let out = match probe::output(c, limit) {
        Ok(out) => out,
        Err(Error::TimedOut(waited)) => return Err(crate::words::kit::tg_silent(&waited.as_secs().to_string()).to_string()),
        Err(e) => return Err(e.to_string()),
    };
    if !out.status.success() {
        return Err(last_words(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or("").to_string())
}

impl Connector for Tg {
    fn status(&self) -> Result<Status, String> {
        ask(&["status", "--json"]).map(|line| protocol::status(&line))
    }

    fn start(&self, heard: Box<dyn Fn(Step) + Send>) -> std::io::Result<Box<dyn Flow>> {
        let c = command(&["connect", "--json"]).map_err(std::io::Error::other)?;
        start_with(c, heard)
    }

    fn disconnect(&self) -> Result<(), String> {
        ask(&["disconnect", "--json"]).map(drop)
    }
}

/// Run `c` (`tg connect --json`, or a stand-in in a test) as a connecting:
/// its stdout lines are its steps, its stderr says why it failed.
fn start_with(mut c: Command, heard: Box<dyn Fn(Step) + Send>) -> std::io::Result<Box<dyn Flow>> {
    c.stdin(Stdio::piped());
    // tg dies with the thread that started it, which lives as long as tg does.
    nova_child::bind_to_parent(&mut c, libc::SIGTERM);
    let (started, rx) = channel();
    let ended_here = Arc::new(Mutex::new(false));
    let gone = ended_here.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let called_off = cancelled.clone();
    std::thread::Builder::new().name("nova-brain-connect-tg".into()).spawn(move || {
        let mut child: Child = match c.spawn() {
            Ok(child) => child,
            Err(err) => return drop(started.send(Err(err))),
        };
        let stdin = child.stdin.take();
        let _ = started.send(Ok((stdin, child.id() as i32)));
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        // Ends when tg closes its stderr (it ended, or was killed): joined below.
        let errs = stderr.map(|e| std::thread::Builder::new().name("nova-brain-connect-tg-err".into()).spawn(move || tail_of(e)));
        let mut ended = false;
        for line in stdout.into_iter().flat_map(|s| BufReader::new(s).lines().map_while(Result::ok)) {
            if let Some(step) = protocol::read(&line).filter(|_| !called_off.load(Ordering::SeqCst)) {
                ended |= matches!(step, Step::Done(_) | Step::Failed(_));
                heard(step);
            }
        }
        let said = match errs {
            Some(Ok(t)) => t.join().unwrap_or_default(),
            _ => Vec::new(),
        };
        // Said gone before it is reaped: a signal after this could reach another process with its pid.
        drop(gone.lock().map(|mut g| *g = true));
        let ok = child.wait().is_ok_and(|s| s.success());
        // A cancelled one says nothing more: its window may be showing the next try already.
        if !ended && !ok && !called_off.load(Ordering::SeqCst) {
            let why = last_words(&said);
            heard(Step::Failed(if why.is_empty() { crate::words::kit::tg_ended().into() } else { why }));
        }
    })?;
    let (stdin, pid) = rx.recv().map_err(|_| std::io::Error::other("tg's thread ended"))??;
    Ok(Box::new(Running { stdin, pid, gone: ended_here, cancelled }))
}

/// A `tg connect` going on.
struct Running {
    stdin: Option<ChildStdin>,
    pid: i32,
    /// tg ended (its thread is about to reap it): no signal after that.
    gone: Arc<Mutex<bool>>,
    /// Ended by the window: its end is not news.
    cancelled: Arc<AtomicBool>,
}

impl Flow for Running {
    fn answer(&mut self, answer: &Answer) -> std::io::Result<()> {
        let stdin = self.stdin.as_mut().ok_or_else(|| std::io::Error::other("tg has ended"))?;
        stdin.write_all(answer.line().as_bytes())?;
        stdin.flush()
    }

    fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = self.answer(&Answer::Cancel);
        // Its stdin closed: tg ends by itself; the signal is for one stuck reaching Telegram.
        self.stdin = None;
        if let Ok(gone) = self.gone.lock() {
            if !*gone {
                // SAFETY: a signal to the tg this flow started, not reaped yet (`gone` is held).
                unsafe { libc::kill(self.pid, libc::SIGTERM) };
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.stdin.is_some() {
            self.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Far more than a pipe holds (64 KB) read whole, only its end kept.
    #[test]
    fn stderr_is_read_whole_and_its_tail_kept() {
        let mut said = vec![b'x'; 200 * 1024];
        said.extend_from_slice(b"\nKeyringError: no secret-tool\n");
        let kept = tail_of(&said[..]);
        assert_eq!(kept.len(), KEPT);
        assert_eq!(last_words(&kept), "KeyringError: no secret-tool");
    }

    /// A program that writes more to stderr than its pipe holds before its
    /// one line on stdout is still heard (#1593): stderr is read as it comes.
    #[test]
    fn a_chatty_stderr_does_not_block_the_steps() {
        let mut c = Command::new("sh");
        // The shell's own echo: uutils' head gives up on a full pipe instead of waiting.
        let script = "i=0; while [ $i -lt 5000 ]; do echo 'a line of a traceback, 64 bytes or so, again and again' >&2; i=$((i+1)); done; \
                      echo '{\"event\":\"need_app_keys\"}'";
        c.args(["-c", script]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (tx, rx) = channel();
        let flow = start_with(c, Box::new(move |s| drop(tx.send(s)))).expect("sh starts");
        assert_eq!(rx.recv_timeout(nova_jobs::PATIENCE).ok(), Some(Step::AppKeys));
        drop(flow);
    }

    /// #2252: a tg that never answers (its `secret-tool` waiting at a locked keyring) is not waited for
    /// without end: it is killed at the limit and the person is told it did not answer.
    #[test]
    fn a_tg_that_never_answers_is_given_up_at_the_limit() {
        let mut c = Command::new("sh");
        c.args(["-c", "sleep 600"]);
        let (tx, rx) = channel();
        std::thread::spawn(move || drop(tx.send(answer_of(c, std::time::Duration::from_millis(300)))));
        let said = rx.recv_timeout(nova_jobs::PATIENCE).expect("the asking thread is not held by a silent tg");
        let why = said.expect_err("no answer is an error");
        assert_eq!(why, crate::words::kit::tg_silent("0").to_string());
    }

    /// An answer in time is taken as before: the last line of stdout.
    #[test]
    fn an_answer_in_time_is_the_last_line() {
        let mut c = Command::new("sh");
        c.args(["-c", "echo warming; echo '{\"session\":true}'"]);
        assert_eq!(answer_of(c, nova_jobs::PATIENCE).as_deref(), Ok("{\"session\":true}"));
        let mut c = Command::new("sh");
        c.args(["-c", "echo 'KeyringError: locked' >&2; exit 3"]);
        assert_eq!(answer_of(c, nova_jobs::PATIENCE), Err("KeyringError: locked".to_string()));
    }

    #[test]
    fn the_last_words_are_why_it_failed() {
        let said = b"Traceback (most recent call last):\n  File x\nKeyringError: no secret-tool\n\n";
        assert_eq!(last_words(said), "KeyringError: no secret-tool");
        assert_eq!(last_words(b""), "");
    }
}

/// Against the installed `tg` (demo-knowledge) as it was before it fetched its app
/// key from its server: the first step is the app key, a malformed one is
/// «wrong», cancel ends it. Ignored, and kept as a recipe rather than a check:
/// today's tg refuses `connect` in an agent's shell, first asks its server
/// (`TG_KB_URL` at an address that refuses makes it fall back to this step),
/// and with a key in the keyring would go on to Telegram.
#[cfg(test)]
mod live {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// How long tg may take to start Python and answer one line: generous for a loaded machine.
    const LINE: Duration = Duration::from_secs(60);

    #[test]
    #[ignore = "by hand only: a person's shell, NOVA_TEST_REAL_HOME=1, TG_KB_URL=http://127.0.0.1:9, no Telegram app key in the keyring"]
    fn the_real_tg_asks_for_the_app_key_and_ends_on_cancel() {
        let (tx, rx) = channel();
        let mut flow = Tg.start(Box::new(move |s| drop(tx.send(s)))).expect("tg starts");
        // The server refused first («wrong», field sign_in), then the key is asked by hand.
        let first = std::iter::from_fn(|| rx.recv_timeout(LINE).ok()).find(|s| !matches!(s, Step::Wrong { .. }));
        assert_eq!(first, Some(Step::AppKeys));
        flow.answer(&Answer::AppKeys { api_id: "x".into(), api_hash: "y".into() }).unwrap();
        assert!(matches!(rx.recv_timeout(LINE).unwrap(), Step::Wrong { field, .. } if field == "app_keys"));
        flow.cancel();
        assert!(rx.recv_timeout(LINE).is_err(), "a cancel is no failure to tell");
    }
}
