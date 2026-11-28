// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files as the picker, run by whoever needs one (the portal, the editor,
//! Помощник, the compositor's voice settings): `nova-files --pick` is
//! started, told the [`Pick`] and waited for until it answers. A process
//! of its own, so a crash in it only cancels the one request. The waiting
//! blocks: [`Choosing`] waits on a thread of its own and hands the answer
//! back.

use crate::{Answer, Pick};
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
};

/// Shows a file chooser and waits for its answer: [`Files`], or a fake in tests.
pub trait Chooser: Send + Sync {
    /// Blocks until the chooser answers. Err: none could be shown.
    fn choose(&self, pick: &Pick) -> Result<Answer, String>;
}

/// Files in picker mode.
pub struct Files {
    pub program: PathBuf,
    /// The Wayland socket it shows on, when the asker's own environment
    /// does not name it (the compositor runs without `WAYLAND_DISPLAY`).
    pub display: Option<OsString>,
}

impl Files {
    /// `nova-files` beside this program (both are built together), else the
    /// one on `PATH`; `NOVA_FILES_PICKER` names another (the checks' fake).
    pub fn beside_me() -> Self {
        let program = std::env::var_os("NOVA_FILES_PICKER").map(PathBuf::from).unwrap_or_else(|| nova_launch::sibling("nova-files"));
        Self { program, display: None }
    }

    /// The picker shows on the desktop of Wayland socket `socket`.
    pub fn on_display(self, socket: impl Into<OsString>) -> Self {
        Self { display: Some(socket.into()), ..self }
    }

    /// Runs the picker for `pick` until it answers; `started` gets its pid
    /// at once (to stop it from elsewhere: it is not reaped before this
    /// returns). A picker that ends without an answer cancelled.
    pub fn run(&self, pick: &Pick, started: impl FnOnce(u32)) -> Result<Answer, String> {
        let mut command = Command::new(&self.program);
        if let Some(socket) = &self.display {
            command.env("WAYLAND_DISPLAY", socket);
        }
        let mut child = command
            .arg("--pick")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e}", self.program.display()))?;
        started(child.id());
        if let Some(mut stdin) = child.stdin.take() {
            // A picker that died before reading answers nothing: a cancel.
            let _ = writeln!(stdin, "{}", pick.line());
        }
        let mut out = Vec::new();
        if let Some(mut stdout) = child.stdout.take() {
            let _ = stdout.read_to_end(&mut out);
        }
        let _ = child.wait();
        Ok(Answer::from_output(&out))
    }
}

impl Chooser for Files {
    fn choose(&self, pick: &Pick) -> Result<Answer, String> {
        self.run(pick, |_| {})
    }
}

/// The paths chosen (none: cancelled), or why no chooser showed.
pub type Chosen = Result<Vec<PathBuf>, String>;

/// A chooser while it is open, with `T` saying what it was opened for.
pub struct Choosing<T> {
    answer: Option<(T, Receiver<Chosen>)>,
}

impl<T> Default for Choosing<T> {
    fn default() -> Self {
        Self { answer: None }
    }
}

impl<T> Choosing<T> {
    /// A chooser is open (or its answer not yet taken).
    pub fn open(&self) -> bool {
        self.answer.is_some()
    }

    /// What the open chooser was opened for.
    pub fn purpose(&self) -> Option<&T> {
        self.answer.as_ref().map(|(t, _)| t)
    }

    /// Shows `chooser` for `pick` on a thread of its own; `wake` (an app's
    /// `nova_app::Waker`) tells the window when it answered. False when one
    /// is open already or no thread could be started.
    pub fn start(&mut self, chooser: Arc<dyn Chooser>, purpose: T, pick: Pick, wake: Arc<dyn Fn() + Send + Sync>) -> bool {
        if self.open() {
            return false;
        }
        let (tx, rx) = channel();
        // A job of the window until it answered (`nova_jobs`): its tests wait for the answer.
        let spawned = nova_jobs::spawn("choose-file", wake, move || {
            let paths = chooser.choose(&pick).map(|answer| match answer {
                Answer::Picked { paths, .. } => paths,
                Answer::Cancelled => Vec::new(),
            });
            let _ = tx.send(paths);
        });
        if spawned.is_ok() {
            self.answer = Some((purpose, rx));
        }
        spawned.is_ok()
    }

    /// What the chooser answered, once it did, with what it was opened for.
    pub fn answer(&mut self) -> Option<(T, Chosen)> {
        let (_, rx) = self.answer.as_ref()?;
        let got = match rx.try_recv() {
            Ok(got) => got,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the file chooser ended without an answer".into()),
        };
        self.answer.take().map(|(purpose, _)| (purpose, got))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    struct Fake(Result<Answer, String>);

    impl Chooser for Fake {
        fn choose(&self, _: &Pick) -> Result<Answer, String> {
            self.0.clone()
        }
    }

    fn wait(c: &mut Choosing<&'static str>) -> (&'static str, Chosen) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(got) = c.answer() {
                return got;
            }
            assert!(Instant::now() < until, "the chooser answers");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_picker_shows_on_the_desktop_it_is_told() {
        let program = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/display-picker");
        for display in ["wayland-test-a", "wayland-test-b"] {
            let files = Files { program: program.clone(), display: None }.on_display(display);
            assert_eq!(files.run(&Pick::default(), |_| {}), Ok(Answer::Picked { paths: vec![PathBuf::from(display)], filter: None }));
        }
    }

    #[test]
    fn the_answer_comes_back_once_with_its_purpose() {
        let mut c = Choosing::default();
        let picked = Answer::Picked { paths: vec![PathBuf::from("/a")], filter: None };
        assert!(c.start(Arc::new(Fake(Ok(picked))), "open", Pick::default(), Arc::new(|| {})));
        assert!(!c.start(Arc::new(Fake(Ok(Answer::Cancelled))), "again", Pick::default(), Arc::new(|| {})), "one at a time");
        assert_eq!(c.purpose(), Some(&"open"));
        assert_eq!(wait(&mut c), ("open", Ok(vec![PathBuf::from("/a")])));
        assert!(!c.open());
        assert!(c.start(Arc::new(Fake(Ok(Answer::Cancelled))), "save", Pick::default(), Arc::new(|| {})));
        assert_eq!(wait(&mut c), ("save", Ok(Vec::new())), "a cancel is no paths");
    }

    #[test]
    fn a_missing_picker_says_so() {
        let files = Files { program: PathBuf::from("/nonexistent/nova-files"), display: None };
        assert!(files.choose(&Pick::default()).unwrap_err().contains("/nonexistent/nova-files"));
    }
}
