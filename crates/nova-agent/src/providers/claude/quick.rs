// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code's quick voice ([`crate::quick`]): one `claude -p` kept warm
//! for the talk — its quick model (Haiku), no tools, no MCP, no settings,
//! no saved session, no thinking — told each phrase's prompt as a user
//! message of `stream-json` and read until its `result`. Warm, a phrase
//! comes in 1.1–1.3 s; a new process for each takes 2.2–2.3 s (measured
//! 13.11.2026). It starts with the first phrase, starts anew after
//! [`PHRASES_PER_PROCESS`] or a failure, and is killed with the talk.

use super::server;
use crate::quick::{QuickVoice, Spec, PHRASES_PER_PROCESS};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::Instant,
};

/// Claude Code's quick model when none is chosen; on a server, the name its
/// small model goes by there ([`server::env`]).
const QUICK: &str = "haiku";

pub(super) struct Warm {
    spec: Spec,
    running: Option<Running>,
    /// Phrases the running process answered.
    answered: usize,
}

struct Running {
    child: Child,
    stdin: ChildStdin,
    /// Its stdout's lines, read on a thread of its own; closed at its end.
    lines: Receiver<String>,
}

impl Warm {
    pub(super) fn new(spec: Spec) -> Warm {
        Warm { spec, running: None, answered: 0 }
    }

    fn command(&self) -> Command {
        let s = &self.spec;
        let mut claude = Command::new(&s.program);
        claude.args(["-p", "--model", s.model.as_deref().unwrap_or(QUICK), "--system-prompt", s.system()]);
        claude.args(["--tools", "", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", ""]);
        claude.args(["--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
        if let Some(effort) = &s.effort {
            claude.args(["--effort", effort]);
        }
        // A phrase, not a problem: no thinking before it (it took 200–280
        // tokens and a second more in half the tries without this).
        claude.env("MAX_THINKING_TOKENS", "0");
        if let Some(endpoint) = &s.endpoint {
            let env = server::env(endpoint);
            for var in env.remove {
                claude.env_remove(var);
            }
            claude.envs(env.set);
        }
        if let Some((var, folder)) = &s.login {
            claude.env(var, folder);
        }
        claude.current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        claude
    }

    fn start(&mut self) -> Result<&mut Running, String> {
        if self.running.is_none() || self.answered >= PHRASES_PER_PROCESS {
            self.stop();
            let mut child = self.command().process_group(0).spawn().map_err(|e| format!("cannot start claude: {e}"))?;
            let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
            let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
                let _ = child.kill();
                let _ = child.wait();
                return Err("claude has no pipes".into());
            };
            let (tx, lines) = mpsc::channel();
            let reader = std::thread::Builder::new().name("nova-quick-read".into()).spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            });
            if let Err(e) = reader {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no thread to read claude: {e}"));
            }
            self.running = Some(Running { child, stdin, lines });
            self.answered = 0;
        }
        self.running.as_mut().ok_or_else(|| "claude is not running".into())
    }

    fn stop(&mut self) {
        if let Some(mut r) = self.running.take() {
            // SAFETY: a signal to its own process group, its leader not reaped yet.
            unsafe { libc::kill(-(r.child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = r.child.wait();
        }
    }

    fn ask(&mut self, prompt: &str) -> Result<String, String> {
        let wait = self.spec.wait();
        let r = self.start()?;
        let message = json!({ "type": "user", "message": { "role": "user", "content": prompt } });
        writeln!(r.stdin, "{message}").and_then(|()| r.stdin.flush()).map_err(|e| format!("claude did not take the prompt: {e}"))?;
        let deadline = Instant::now() + wait;
        loop {
            let line = match r.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(format!("no answer in {} s", wait.as_secs())),
                Err(RecvTimeoutError::Disconnected) => return Err("claude ended".into()),
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["type"] != "result" {
                continue;
            }
            let text = v["result"].as_str().unwrap_or_default().to_string();
            return match v["is_error"].as_bool().unwrap_or(false) {
                false => Ok(text),
                true => Err(format!("claude: {}", if text.is_empty() { v["subtype"].as_str().unwrap_or("error") } else { &text })),
            };
        }
    }
}

impl QuickVoice for Warm {
    fn phrase(&mut self, prompt: &str) -> Result<String, String> {
        let said = self.ask(prompt);
        match &said {
            // Asked each on its own: the next process starts now, while nothing is asked, and waits for its question.
            Ok(_) if self.spec.fresh => {
                self.stop();
                if let Err(err) = self.start() {
                    tracing::debug!(%err, "quick: the next process did not start; the next answer starts one");
                }
            }
            Ok(_) => self.answered += 1,
            // Late, ended or failed: the next phrase starts anew.
            Err(_) => self.stop(),
        }
        said
    }
}

impl Drop for Warm {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, path::PathBuf};

    /// A stand-in `claude`: its arguments into `args`, then a result per
    /// line read, numbered by its own process (`$$`).
    fn fake(dir: &std::path::Path, answer: &str) -> PathBuf {
        let path = dir.join("claude");
        let script = format!(
            "#!/bin/sh\necho \"$@\" > \"{}/args\"\necho \"$MAX_THINKING_TOKENS\" > \"{}/thinking\"\n\
             while read line; do echo '{{\"type\":\"system\"}}'; echo '{{\"type\":\"result\",\"is_error\":false,\"result\":\"{answer} '$$'\"}}'; done\n",
            dir.display(),
            dir.display()
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-quick-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The first phrase of a script just written, asked again while it is
    /// busy: another test's fork may hold its descriptor for a moment
    /// (ETXTBSY), as `providers::tests::ask_fresh` does.
    fn first_phrase(voice: &mut Warm, asked: &str) -> Result<String, String> {
        for _ in 0..50 {
            match voice.phrase(asked) {
                Err(e) if e.contains("Text file busy") => {
                    std::thread::sleep(std::time::Duration::from_millis(20)); // not a wait: a pause before trying again, ETXTBSY ends with no event
                }
                read => return read,
            }
        }
        voice.phrase(asked)
    }

    #[test]
    fn a_fresh_voice_answers_each_from_a_process_of_its_own_started_ahead() {
        let dir = scratch("fresh");
        let mut voice = Warm::new(Spec { program: fake(&dir, "aside"), fresh: true, ..Spec::default() });
        let first = first_phrase(&mut voice, "Саш, я занят").unwrap();
        assert!(voice.running.is_some(), "the next process waits for its question");
        let second = voice.phrase("отдохни пока").unwrap();
        assert_ne!(first, second, "another process, with no conversation before");
    }

    #[test]
    fn one_warm_process_answers_phrase_after_phrase_then_starts_anew() {
        let dir = scratch("warm");
        let mut voice = Warm::new(Spec { program: fake(&dir, "Так, гляну"), effort: Some("low".into()), ..Spec::default() });
        let first = first_phrase(&mut voice, "что там?").unwrap();
        assert!(first.starts_with("Так, гляну "), "{first}");
        assert_eq!(voice.phrase("а теперь?").unwrap(), first, "the same process");
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(args.contains("--model haiku") && args.contains("--input-format stream-json") && args.contains("--effort low"), "{args}");
        assert!(args.contains("--system-prompt") && args.contains("--tools  --no-session-persistence"), "{args}");
        assert_eq!(std::fs::read_to_string(dir.join("thinking")).unwrap().trim(), "0");
        voice.answered = PHRASES_PER_PROCESS;
        assert_ne!(voice.phrase("ещё?").unwrap(), first, "a new process after so many");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_process_that_ends_is_an_error_and_the_next_phrase_starts_one() {
        let dir = scratch("ends");
        let path = dir.join("claude");
        std::fs::write(&path, "#!/bin/sh\nread line\nexit 1\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut voice = Warm::new(Spec { program: path, ..Spec::default() });
        assert_eq!(first_phrase(&mut voice, "что там?"), Err("claude ended".into()));
        assert!(voice.running.is_none(), "stopped, to start anew");
        let mut none = Warm::new(Spec { program: dir.join("absent"), ..Spec::default() });
        assert!(none.phrase("что там?").unwrap_err().starts_with("cannot start claude"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
