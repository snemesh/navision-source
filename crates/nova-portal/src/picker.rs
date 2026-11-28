// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What shows the picker: the [`Picker`] trait, and its adapter
//! [`FilesPicker`], which runs `nova-files --pick` — a process of its own
//! per request, so a picker that crashes or hangs only ends its own
//! request. [`Stop`] lets the app's Request.Close end a picker early.

use nova_pick::{Answer, Pick};
use std::sync::Mutex;

/// Shows a picker for a request and waits for its answer.
pub trait Picker: Send + Sync {
    /// Blocks until the picker answers, or `stop` ends it (then the answer
    /// does not matter). Err: no picker could be shown.
    fn pick(&self, pick: &Pick, stop: &Stop) -> Result<Answer, String>;
}

/// Ends a running picker from another thread.
#[derive(Default)]
pub struct Stop(Mutex<StopState>);

#[derive(Default)]
struct StopState {
    stopped: bool,
    hook: Option<Box<dyn FnOnce() + Send>>,
}

impl Stop {
    /// End the picker: the hook runs (under the lock, so it never runs
    /// after [`Stop::clear`] returned).
    pub fn stop(&self) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.stopped = true;
        if let Some(hook) = s.hook.take() {
            hook();
        }
    }

    /// Run `hook` to end the picker when stopped; at once if it already was.
    pub fn on_stop(&self, hook: impl FnOnce() + Send + 'static) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.stopped {
            hook();
        } else {
            s.hook = Some(Box::new(hook));
        }
    }

    /// The picker ended by itself: nothing to stop any more.
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).hook = None;
    }

    pub fn stopped(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).stopped
    }
}

/// The Files window as the picker.
pub struct FilesPicker(pub nova_pick::Files);

impl FilesPicker {
    pub fn beside_me() -> Self {
        Self(nova_pick::Files::beside_me())
    }
}

impl Picker for FilesPicker {
    fn pick(&self, pick: &Pick, stop: &Stop) -> Result<Answer, String> {
        let answer = self.0.run(pick, |pid| {
            let pid = pid as libc::pid_t;
            // Until it is reaped the pid is the child's own.
            stop.on_stop(move || {
                // SAFETY: a plain signal to our own unreaped child.
                unsafe { libc::kill(pid, libc::SIGTERM) };
            });
        });
        stop.clear();
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn a_stop_ends_the_picker_once_and_never_after_it_ended() {
        let runs = Arc::new(AtomicUsize::new(0));
        let stop = Stop::default();
        let r = runs.clone();
        stop.on_stop(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        stop.stop();
        stop.stop();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        let r = runs.clone();
        stop.on_stop(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(runs.load(Ordering::SeqCst), 2, "stopped already: ends at once");

        let late = Stop::default();
        let r = runs.clone();
        late.on_stop(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        late.clear();
        late.stop();
        assert_eq!(runs.load(Ordering::SeqCst), 2, "an ended picker is not stopped");
        assert!(late.stopped());
    }

    /// A shell script in place of Files: it answers what it was told.
    fn script(name: &str, body: &str) -> FilesPicker {
        let dir = std::env::temp_dir().join(format!("nova-portal-picker-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("nova-files");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        FilesPicker(nova_pick::Files { program: path, display: None })
    }

    /// `pick`, again while the script just written is busy: another test's
    /// fork may hold its descriptor until that child execs (ETXTBSY).
    fn pick_fresh(p: &FilesPicker, pick: &Pick) -> Result<Answer, String> {
        pick_fresh_until(p, pick, &Stop::default())
    }

    /// [`pick_fresh`] that `stop` can end.
    fn pick_fresh_until(p: &FilesPicker, pick: &Pick, stop: &Stop) -> Result<Answer, String> {
        for _ in 0..50 {
            match p.pick(pick, stop) {
                Err(e) if e.contains("Text file busy") => std::thread::sleep(std::time::Duration::from_millis(20)),
                other => return other,
            }
        }
        p.pick(pick, stop)
    }

    #[test]
    fn files_answers_on_its_stdout() {
        let p = script("answer", r#"read line; case "$line" in *'"title":"Open"'*) echo '{"answer":"picked","paths":["/a"]}';; esac"#);
        let pick = Pick { title: "Open".into(), ..Pick::default() };
        assert_eq!(pick_fresh(&p, &pick), Ok(Answer::Picked { paths: vec!["/a".into()], filter: None }));
        let crash = script("crash", "exit 3");
        assert_eq!(pick_fresh(&crash, &pick), Ok(Answer::Cancelled), "a picker that dies cancels");
        assert!(FilesPicker(nova_pick::Files { program: "/nonexistent/nova-files".into(), display: None }).pick(&pick, &Stop::default()).is_err());
    }

    #[test]
    fn a_stopped_picker_is_ended() {
        let p = script("hang", "exec sleep 30");
        let stop = Arc::new(Stop::default());
        let s = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            s.stop();
        });
        let started = std::time::Instant::now();
        assert_eq!(pick_fresh_until(&p, &Pick::default(), &stop), Ok(Answer::Cancelled));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }
}
