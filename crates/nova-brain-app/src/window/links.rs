// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Links and previews of answers in the window: a press on a link starts a
//! selection like any press on text, and letting go over the same link
//! without having dragged opens it (`open`); the link under the pointer is
//! underlined, and the window redraws only when that link changes. A
//! thumbnail opens its picture ([`open_argv`]). What a path is (a folder, a
//! file, a program) and where «Разметка» is are looked up on a worker
//! ([`Opening`]): the launch follows when the worker wakes the window. A
//! path that is not there opens nothing: the window says it is not there
//! (#728: Files showed the folder above it in silence).

use super::{under, BrainWindow};
use crate::lazy::Lazy;
use crate::open;
use crate::ui::BrainAction;
use nova_app::{Cx, Waker};
use nova_brain::markdown::Link;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

/// What was clicked to open.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Target {
    /// A link in an answer, and the chat's folder.
    Link(Link, String),
    /// A thumbnail's picture, and the chat shown: «Передать Помощнику»
    /// in «Разметка» brings it back there.
    Picture(PathBuf, Option<u64>),
}

/// A click: its number (each click is looked up anew) and what it opens.
type Click = (u64, Target);

/// How a picture opens: a PNG in «Разметка» (`nova-shot`, installed next
/// to this program), anything else in the default viewer.
pub(super) fn open_argv(path: &Path, chat: Option<u64>) -> Vec<OsString> {
    let png = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let markup = nova_launch::sibling("nova-shot");
    if png && markup.is_file() {
        let mut argv = vec![markup.into_os_string()];
        if let Some(chat) = chat {
            argv.extend(["--chat".into(), chat.to_string().into()]);
        }
        argv.push(path.as_os_str().to_owned());
        argv
    } else {
        nova_launch::open_argv(path)
    }
}

/// What a click comes to: a command line to launch, or the path it names
/// that is not there.
#[derive(Debug, Clone, PartialEq)]
enum Opened {
    Launch(Vec<OsString>),
    Missing(PathBuf),
}

/// What `target` comes to; looks at the disk.
fn argv(target: &Target) -> Opened {
    match target {
        Target::Link(link, cwd) => match nova_launch::link::missing(link, cwd, open::kind_of) {
            Some(path) => Opened::Missing(path),
            None => Opened::Launch(open::argv(link, cwd, open::kind_of, &nova_launch::sibling("nova-files"), &nova_launch::terminal())),
        },
        Target::Picture(path, chat) => Opened::Launch(open_argv(path, *chat)),
    }
}

/// What the window says of a link to `path`, which is not there.
pub(super) fn missing_note(path: &Path) -> String {
    crate::words::transcript::missing(&nova_paths::xdg::tilde(path))
}

/// How [`missing_note`] starts: the next link that opens takes it away.
fn missing_start() -> String {
    crate::words::transcript::missing("")
}

/// Clicks whose command line is being made off the window's thread.
pub(super) struct Opening {
    argv: Lazy<Click, Opened>,
    waiting: Vec<Click>,
    clicks: u64,
}

impl Opening {
    pub(super) fn new(wake: Waker) -> Self {
        Self { argv: Lazy::new("nova-brain-open", 64, 64, |_| 1, Arc::new(|(_, target): &Click| argv(target)), wake), waiting: Vec::new(), clicks: 0 }
    }

    fn ask(&mut self, target: Target) {
        self.clicks += 1;
        let click = (self.clicks, target);
        let _ = self.argv.get(&click);
        self.waiting.push(click);
    }

    /// No click is waiting to open.
    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Launch what was made since; `missing` gets the paths clicked that
    /// are not there. True when a click came to something.
    fn pump(&mut self, cx: &mut Cx, missing: &mut Vec<PathBuf>) -> bool {
        if !self.argv.pump() {
            return false;
        }
        let before = self.waiting.len();
        let argv = &self.argv;
        self.waiting.retain(|click| match argv.peek(click) {
            Some(Opened::Launch(made)) => {
                cx.launch(made.clone());
                false
            }
            Some(Opened::Missing(path)) => {
                missing.push(path.clone());
                false
            }
            None => true,
        });
        self.waiting.len() != before
    }
}

impl BrainWindow {
    /// Launch the clicks made since, and say which path is not there (in
    /// the line over the composer). True when the window changed.
    pub(super) fn pump_links(&mut self, cx: &mut Cx) -> bool {
        let mut missing = Vec::new();
        if !self.opening.pump(cx, &mut missing) {
            return false;
        }
        let status = &mut self.app.status;
        match missing.last() {
            Some(path) => *status = Some(missing_note(path)),
            // Something opened: the note of a path that was not there is old.
            None if status.as_deref().is_some_and(|s| s.starts_with(&missing_start())) => *status = None,
            None => {}
        }
        true
    }

    /// Open `link`: a web address in the browser, a folder in Files, a file
    /// selected in its folder in Files or (with a line) in the editor —
    /// once the worker has looked at what the path is; a chat's link shows
    /// that chat here.
    pub(super) fn open_link(&mut self, link: &Link) {
        if let Link::Chat(id) = link {
            return self.app.show_chat(*id);
        }
        let cwd = self.app.current_info().map_or(self.app.new_chat.cwd.as_str(), |s| s.cwd.as_str()).to_owned();
        // A host's file is not this computer's: a folder of one name here
        // would be the wrong one (its «Терминал» is the host's).
        if matches!(link, Link::Path { .. }) && nova_brain::remote::of(&cwd).is_some() {
            return;
        }
        self.opening.ask(Target::Link(link.clone(), cwd));
    }

    /// Open a thumbnail's picture, or a file a step of the agent read (a
    /// relative path from the chat's folder; a host's file is not here).
    pub(super) fn open_picture(&mut self, path: PathBuf) {
        let cwd = self.app.current_info().map_or(self.app.new_chat.cwd.as_str(), |s| s.cwd.as_str());
        if path.is_relative() && nova_brain::remote::of(cwd).is_some() {
            return;
        }
        let path = if path.is_relative() { open::resolve(&path.to_string_lossy(), cwd) } else { path };
        self.opening.ask(Target::Picture(path, self.app.current));
    }

    /// A block's preview, written and opened off this thread.
    pub(super) fn preview(&self, kind: open::Preview, code: String) {
        open::preview(kind, code, self.dark);
    }

    /// A press over a link: remembered for the release, and a press on
    /// the text all the same.
    pub(super) fn press_link(&mut self, link: Link) {
        self.link_press = Some(link);
    }

    /// The button went up at `pos`: the link pressed opens if it is still
    /// under the pointer and nothing was selected on the way.
    pub(super) fn release_link(&mut self, pos: (f32, f32)) {
        let Some(link) = self.link_press.take() else { return };
        let over = matches!(under(&self.hits, pos).map(|h| &h.action), Some(BrainAction::OpenLink(l)) if *l == link);
        if over && self.selection.text().is_none() {
            self.click_link(&link);
        }
    }

    /// The pointer moved to `pos` (none: it left): true when the link
    /// under it changed, so its underline must be drawn anew.
    pub(super) fn hover(&mut self, pos: Option<(f32, f32)>) -> bool {
        self.pointer = pos;
        // A link, or a picture or step card that opens a file: underlined.
        let link = pos.and_then(|p| match under(&self.hits, p).map(|h| &h.action) {
            Some(a @ (BrainAction::OpenLink(_) | BrainAction::Open(_))) => Some(a.clone()),
            _ => None,
        });
        if link == self.hovered {
            return false;
        }
        self.hovered = link;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::window, Launch};
    use super::*;
    use nova_app::{prints::Frames, Request};

    /// The window at rest, the clicks looked at (a job of the window
    /// each): whether it launched anything.
    fn settle(w: &mut BrainWindow, f: &mut Frames) -> bool {
        let mut cx = Cx::default();
        f.quiet_in(w, &mut cx);
        assert!(w.opening.idle(), "the click is looked at");
        cx.requests().iter().any(|r| matches!(r, Request::Launch(_)))
    }

    /// #728: a link to a path that is not there opened the folder above it in silence.
    #[test]
    fn a_path_that_is_not_there_opens_nothing_and_is_told() {
        let (mut w, mut f) = window("link-missing", &Launch::default());
        let gone = "/nonexistent-nova-728/нет-такого.md";
        w.open_link(&Link::Path { path: gone.into(), line: None });
        assert!(!settle(&mut w, &mut f), "nothing opens");
        assert_eq!(w.app.status.as_deref(), Some(format!("Нет такого файла или папки: {gone}").as_str()));
        // A link that is there opens, and the note goes.
        w.open_link(&Link::Path { path: "/".into(), line: None });
        assert!(settle(&mut w, &mut f), "Files opens");
        assert_eq!(w.app.status, None);
    }

    #[test]
    fn the_note_names_the_path_from_home() {
        let home = nova_paths::xdg::home();
        assert_eq!(missing_note(&home.join("projects/x.md")), "Нет такого файла или папки: ~/projects/x.md");
    }
}
