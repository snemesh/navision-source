// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The paperclip in the window: a press opens NovaOS's file chooser
//! ([`crate::choose`]) in the chat's folder, and the files chosen become
//! the draft's attachments, as if dropped on the window. The folder chip of
//! a new chat opens it for a folder, the one the chat will run in; of an
//! open chat, for the folder it moves to (#1010); the project page, for a
//! folder of the project.

/// What the chooser is open for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    Files,
    ChatFolder,
    /// The folder open chat `.0` moves to.
    MoveChat(u64),
    ProjectFolder,
}

use crate::words::transcript as w;
use super::{BrainWindow, Focus};
use crate::choose;
use std::path::PathBuf;

impl BrainWindow {
    /// The paperclip: show the chooser, unless it is open already.
    pub(super) fn choose_files(&mut self) {
        if self.choosing.open() {
            return;
        }
        let cwd = self.app.current_info().map_or(self.app.new_chat.cwd.clone(), |s| s.cwd.clone());
        // A host's chat takes this computer's files (they go on to the host): from the home.
        let from = match nova_brain::remote::of(&cwd) {
            Some(_) => nova_paths::xdg::home(),
            None => PathBuf::from(cwd),
        };
        let pick = choose::request(&from);
        if !self.choosing.start(self.chooser.clone(), Want::Files, pick, self.wake.clone()) {
            self.app.status = Some(w::files_picker_failed().into());
        }
    }

    /// The folder chip: choose the folder a new chat runs in, or the one
    /// the open chat moves to (from its own, or the home when it went).
    pub(super) fn choose_folder(&mut self) {
        if self.choosing.open() {
            return;
        }
        let (want, from) = match self.app.current_info() {
            Some(s) if self.app.folder_gone().is_some() => (Want::MoveChat(s.id), nova_paths::xdg::home()),
            Some(s) => (Want::MoveChat(s.id), PathBuf::from(&s.cwd)),
            None => (Want::ChatFolder, PathBuf::from(self.app.new_chat.cwd.clone())),
        };
        let pick = match want {
            Want::MoveChat(_) => choose::titled_folder_request(&from, crate::words::folder::chat_moves_to()),
            _ => choose::folder_request(&from),
        };
        if !self.choosing.start(self.chooser.clone(), want, pick, self.wake.clone()) {
            self.app.status = Some(w::folder_picker_failed().into());
        }
    }

    /// What the chooser answered, if it has: true when the window changed.
    pub(super) fn chosen(&mut self) -> bool {
        match self.choosing.answer() {
            None => false,
            Some((_, Ok(paths))) if paths.is_empty() => false,
            // Chosen for a new chat that is still new: it runs there.
            Some((Want::ProjectFolder, Ok(paths))) => {
                if let Some(form) = self.app.projects.form.as_mut() {
                    for p in paths {
                        form.add_folder(&p.to_string_lossy());
                    }
                }
                true
            }
            Some((Want::ProjectFolder, Err(why))) => {
                self.app.projects.status = Some(w::folder_picker_why(&why));
                true
            }
            Some((Want::ChatFolder, Ok(paths))) => {
                if self.app.current.is_none() {
                    self.app.new_chat.cwd = paths[0].to_string_lossy().into_owned();
                }
                true
            }
            // The chat shown still is the one it was chosen for: it moves there.
            Some((Want::MoveChat(id), Ok(paths))) => {
                if self.app.current == Some(id) {
                    self.app.move_chat(paths[0].to_string_lossy().into_owned());
                }
                true
            }
            Some((Want::Files, Ok(paths))) => {
                self.app.attach_files(paths);
                self.focus = Focus::Draft;
                true
            }
            Some((_, Err(why))) => {
                self.app.status = Some(w::files_picker_why(&why));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, window};
    use super::super::Launch;
    use nova_pick::Chooser;
    use crate::ui::BrainAction;
    use nova_pick::{Answer, Pick};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    struct Fake {
        answer: Result<Answer, String>,
        asked: Mutex<Vec<Pick>>,
    }

    impl Chooser for Fake {
        fn choose(&self, pick: &Pick) -> Result<Answer, String> {
            self.asked.lock().unwrap().push(pick.clone());
            self.answer.clone()
        }
    }

    #[test]
    fn the_paperclip_attaches_the_files_chosen() {
        let (mut w, mut f) = window("choose", &Launch::default());
        let paths = vec![PathBuf::from("/home/u/shot.png"), PathBuf::from("/home/u/log.txt")];
        let fake = Arc::new(Fake { answer: Ok(Answer::Picked { paths: paths.clone(), filter: None }), asked: Mutex::default() });
        w.chooser = fake.clone();
        let plus = |w: &mut super::BrainWindow| {
            draw(w, &f);
            click_on(w, &BrainAction::ChipMenu(nova_brain::models::Chip::Add));
            draw(w, &f);
            click_on(w, &BrainAction::Attach);
        };
        plus(&mut w);
        // A second press while it is open opens no second chooser.
        plus(&mut w);
        // The chooser answers on a thread of its own, a job of the window.
        f.quiet(&mut w);
        let attached: Vec<PathBuf> = w.app.composer.attachments.list().iter().map(|a| a.path.clone()).collect();
        assert_eq!(attached, paths);
        assert_eq!(fake.asked.lock().unwrap().len(), 1);
        assert_eq!(fake.asked.lock().unwrap()[0].folder, Some(PathBuf::from(w.app.new_chat.cwd.clone())), "in the chat's folder");
    }

    #[test]
    fn the_folder_chip_of_a_new_chat_sets_where_it_runs() {
        let (mut w, mut f) = window("choose-folder", &Launch::default());
        let fake = Arc::new(Fake { answer: Ok(Answer::Picked { paths: vec![PathBuf::from("/srv/app")], filter: None }), asked: Mutex::default() });
        w.chooser = fake.clone();
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ChipMenu(nova_brain::models::Chip::Folder));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::PickFolder);
        assert!(!w.app.menu.open, "the chooser takes the menu's place");
        // The chooser answers on a thread of its own, a job of the window.
        f.quiet(&mut w);
        assert!(fake.asked.lock().unwrap()[0].folders, "folders are asked for");
        assert_eq!(w.app.new_chat.cwd, "/srv/app");
        assert!(w.app.composer.attachments.list().is_empty(), "a folder is no attachment");
    }

    #[test]
    fn the_folder_chip_of_an_open_chat_moves_it_to_the_folder_chosen() {
        let (mut w, mut theme) = window("choose-move", &Launch::default());
        let fake = Arc::new(Fake { answer: Ok(Answer::Picked { paths: vec![PathBuf::from("/srv/app")], filter: None }), asked: Mutex::default() });
        w.chooser = fake.clone();
        use nova_brain::{Autonomy, Provider, Role, SessionInfo, State};
        // A folder that is there: one that went is chosen from the home.
        let old = std::env::temp_dir();
        w.app.sessions = vec![SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id: 5, provider: Provider::CLAUDE, cwd: old.to_string_lossy().into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None,
            title: "старый".into(), state: State::Asleep, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat,
            parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }];
        w.app.select(5);
        draw(&mut w, &theme);
        click_on(&mut w, &BrainAction::ChipMenu(nova_brain::models::Chip::Folder));
        draw(&mut w, &theme);
        click_on(&mut w, &BrainAction::PickFolder);
        // The chooser answers on a thread of its own, a job of the window.
        theme.quiet(&mut w);
        assert_eq!(fake.asked.lock().unwrap()[0].folder, Some(old), "from its own folder");
        assert_eq!(fake.asked.lock().unwrap()[0].title, "Новая папка чата", "not a new chat's");
        // Asked of the service, which is not there in a test: it says why, and the chat is not moving.
        assert!(!w.app.moving_folder() && w.app.status.is_some(), "asked of the service: {:?}", w.app.status);
    }

    #[test]
    fn a_chooser_that_cannot_open_says_so() {
        let (mut w, mut f) = window("choose-missing", &Launch::default());
        w.chooser = Arc::new(Fake { answer: Err("nova-files: not found".into()), asked: Mutex::default() });
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::ChipMenu(nova_brain::models::Chip::Add));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Attach);
        // The chooser answers on a thread of its own, a job of the window.
        f.quiet(&mut w);
        assert!(w.app.status.as_deref().is_some_and(|s| s.contains("nova-files")), "{:?}", w.app.status);
        assert!(w.app.composer.attachments.list().is_empty());
    }
}
