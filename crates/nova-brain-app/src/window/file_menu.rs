// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files in the transcript: a click on a link to a picture opens it in
//! «Разметка» (other links as `links` does), a right click on a file opens
//! its menu (`ui::file_menu`), and the menu's choices.

use super::BrainWindow;
use crate::ui::file_menu::{file_of, FileAct};
use crate::ui::BrainAction;
use nova_app::Cx;
use nova_brain::attach::Kind;
use nova_brain::markdown::Link;
use nova_brain::project::Popup;
use std::path::{Path, PathBuf};

/// Whether a click on `link` shows a picture rather than the file in Files.
fn picture(link: &Link) -> Option<&str> {
    match link {
        Link::Path { path, line: None } if Kind::of(Path::new(path)) == Kind::Image => Some(path),
        _ => None,
    }
}

impl BrainWindow {
    /// A click on `link`: a picture in «Разметка», the rest as [`Self::open_link`].
    pub(super) fn click_link(&mut self, link: &Link) {
        match picture(link) {
            Some(path) if !self.remote() => self.open_picture(PathBuf::from(path)),
            _ => self.open_link(link),
        }
    }

    /// The shown chat works on a host: its files are not this computer's.
    fn remote(&self) -> bool {
        let cwd = self.app.current_info().map_or(self.app.new_chat.cwd.as_str(), |s| s.cwd.as_str());
        nova_brain::remote::of(cwd).is_some()
    }

    /// A right click at `pos`: on a file of this computer, its menu there.
    pub(super) fn file_menu_at(&mut self, pos: (f32, f32)) -> bool {
        if self.remote() {
            return false;
        }
        let Some(link) = super::under(&self.hits, pos).and_then(|h| file_of(&h.action)) else { return false };
        self.app.projects.popup = Some(Popup::File { link, at: pos });
        true
    }

    /// A press of a file's menu: true when it was one.
    pub(super) fn file_act(&mut self, cx: &mut Cx, action: &BrainAction) -> bool {
        let BrainAction::File(act) = action else { return false };
        self.app.projects.popup = None;
        match act {
            FileAct::Open(link) => self.click_link(link),
            // Without a line a file is shown selected in its folder.
            FileAct::Show(Link::Path { path, .. }) => self.open_link(&Link::Path { path: path.clone(), line: None }),
            FileAct::Copy(Link::Path { path, .. }) => {
                let cwd = self.app.current_info().map_or(self.app.new_chat.cwd.as_str(), |s| s.cwd.as_str());
                cx.copy(crate::open::resolve(path, cwd).to_string_lossy().into_owned());
            }
            // The menu opens on paths only (`file_of`): a page or a chat has none.
            FileAct::Show(Link::Url(_) | Link::Chat(_)) | FileAct::Copy(Link::Url(_) | Link::Chat(_)) => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{answer, draw, spot};
    use super::*;
    use nova_app::{prints::Frames, Button, Event, Request};

    /// The window at rest (what the click opens is looked at off its
    /// thread, a job of the window): what it launched.
    fn launched(w: &mut BrainWindow, f: &mut Frames, mut cx: Cx) -> Vec<String> {
        f.quiet_in(w, &mut cx);
        let launch = cx.requests().iter().find_map(|r| if let Request::Launch(argv) = r { Some(argv.clone()) } else { None });
        launch.expect("it opens").iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_picture_link_opens_the_picture_and_its_menu_shows_it_in_files() {
        let dir = std::env::temp_dir().join(format!("nova-brain-file-menu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("1-before.png");
        std::fs::write(&shot, b"png").unwrap();
        let (mut w, mut f, _) = answer("file-menu", &format!("Снимок: {}", shot.display()));
        let link = Link::Path { path: shot.to_string_lossy().into_owned(), line: None };
        let at = spot(&w, &BrainAction::OpenLink(link.clone()));
        // A click: the picture itself, not Files.
        let mut cx = Cx::default();
        nova_app::App::event(&mut w, &mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Default::default() });
        nova_app::App::event(&mut w, &mut cx, Event::Release { pos: at, button: Button::Left, mods: Default::default() });
        let argv = launched(&mut w, &mut f, cx);
        assert!(!argv[0].ends_with("nova-files") && argv.last() == Some(&shot.to_string_lossy().into_owned()), "{argv:?}");
        // A right click: its menu, at the pointer.
        draw(&mut w, &f);
        let mut cx = Cx::default();
        nova_app::App::event(&mut w, &mut cx, Event::Press { pos: at, button: Button::Right, clicks: 1, mods: Default::default() });
        assert_eq!(w.app.projects.popup, Some(Popup::File { link: link.clone(), at }));
        draw(&mut w, &f);
        let show = spot(&w, &BrainAction::File(FileAct::Show(link.clone())));
        let mut cx = Cx::default();
        nova_app::App::event(&mut w, &mut cx, Event::Press { pos: show, button: Button::Left, clicks: 1, mods: Default::default() });
        nova_app::App::event(&mut w, &mut cx, Event::Release { pos: show, button: Button::Left, mods: Default::default() });
        assert_eq!(w.app.projects.popup, None, "a choice closes the menu");
        let argv = launched(&mut w, &mut f, cx);
        assert!(argv[0].ends_with("nova-files") && argv[1..] == ["--folder".to_string(), shot.to_string_lossy().into_owned()], "Files, selected: {argv:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_link_to_a_picture_shows_it_and_others_go_as_links_do() {
        let at = |p: &str, line| Link::Path { path: p.into(), line };
        assert_eq!(picture(&at("/t/1-before.PNG", None)), Some("/t/1-before.PNG"));
        assert_eq!(picture(&at("shots/a.jpg", None)), Some("shots/a.jpg"));
        assert_eq!(picture(&at("/t/a.png", Some(3))), None, "at a line: the editor");
        assert_eq!(picture(&at("/t/", None)), None);
        assert_eq!(picture(&Link::Url("https://x.org/a.png".into())), None);
    }
}
