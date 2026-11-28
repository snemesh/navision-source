// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a press does in the chat: a glass button goes in and acts when let
//! go over it, everything else acts on press; «Задачи», the
//! «Профили» page, a project's page, the chips' menus and the terminal take theirs first.

use super::{under, BrainWindow, Focus};
use crate::ui::{self, BrainAction};
use nova_app::Cx;
use nova_brain::settings::new_chat;
use nova_brain::tree::Fold;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a code block's button says its text was copied.
const COPIED_FOR: Duration = Duration::from_millis(1500);

impl BrainWindow {
    /// Left button pressed over the body, `clicks` times in a row; `extend`:
    /// Shift is held. A glass button goes in and waits for the release.
    pub(super) fn press(&mut self, cx: &mut Cx, pos: (f32, f32), clicks: u32, extend: bool) {
        let Some(hit) = under(&self.hits, pos) else { return };
        if hit.glass {
            self.buttons.press(hit.action.clone(), hit.rect, pos);
            return;
        }
        let action = hit.action.clone();
        if action == BrainAction::ResizeSidebar {
            self.press_sidebar(pos);
            return;
        }
        // A group's head folds on release: held and moved, it is dragged.
        if self.head_press.press(&action, pos) {
            return;
        }
        // A link is text too: the press selects, the release opens.
        if let BrainAction::OpenLink(link) = action {
            self.press_link(link);
            return self.act(cx, BrainAction::Transcript, pos, clicks, extend);
        }
        // A line of text for screen readers is the transcript's to the pointer.
        if let BrainAction::Said(_) = action {
            return self.act(cx, BrainAction::Transcript, pos, clicks, extend);
        }
        self.act(cx, action, pos, clicks, extend);
    }

    /// What `action` does, pressed (or let go over, for a glass button) at `pos`.
    pub(super) fn act(&mut self, cx: &mut Cx, action: BrainAction, pos: (f32, f32), clicks: u32, extend: bool) {
        // «Открыть» on a task's card does what the task's row does (#1795).
        let action = match action {
            BrainAction::TaskCard(ui::waiting::TaskAct::Open(s)) => BrainAction::Select(s),
            a => a,
        };
        self.author_blur(&action);
        self.note_blur(&action);
        self.rename_blur(&action);
        self.snooze_blur(&action);
        self.erase_blur(&action);
        self.autopilot_blur(&action);
        self.forget_blur(&action);
        self.archive_blur(&action);
        // «Отложить»'s choices close the menu they are in ([`Self::snooze_act`]).
        let menus = self.chat_act(cx, &action) || self.snooze_act(&action) || self.tidy_act(&action) || self.shelf_act(&action, pos);
        if menus || self.erase_act(&action) || self.forget_act(&action) || self.file_act(cx, &action) || self.edit_act(cx, &action) {
            return;
        }
        if self.autopilot_act(&action) {
            return;
        }
        if self.archive_act(&action) {
            return;
        }
        if self.board_act(&action, pos, clicks, extend) || self.reclaim_act(&action) || self.kit_act(&action) || self.tasks_act(&action) || self.profiles_act(&action, pos, clicks, extend) || self.project_act(&action, pos, clicks, extend) || self.menu_act(&action) || self.terminal_act(&action, pos, clicks, extend) {
            return;
        }
        let app = &mut self.app;
        match action {
            // In the shown chat's place, else the one chosen in the sidebar.
            BrainAction::NewChat => {
                let place = app.next_place();
                let cwd = app.new_chat.cwd.clone();
                app.new_chat = new_chat(self.settings.text(), cwd);
                app.start_new_in(place);
            }
            // From the tasks' page even the chat shown before it: the page goes.
            BrainAction::Select(s) if app.tasks_page_open() => app.open_task(s),
            BrainAction::Select(s) => app.show_chat(s),
            BrainAction::ShowArchived(s) => app.show_archived(s),
            BrainAction::Asked(crate::ui::asked::AskedAct::NotAQuestion(id)) => app.not_a_question(id),
            BrainAction::Asked(crate::ui::asked::AskedAct::Card) => {}
            BrainAction::TaskCard(act) => crate::ui::waiting::act(app, act),
            BrainAction::Answer(approval, decision) => app.answer(&approval, decision),
            BrainAction::Pick(approval, at, label) => app.pick(&approval, at, &label),
            BrainAction::Reply(approval) => app.reply_picked(&approval),
            BrainAction::Interrupt | BrainAction::Stop => app.interrupt(),
            BrainAction::Rest(rest) => app.rest_dispatcher(rest),
            BrainAction::Send => app.send(),
            BrainAction::Suggest(i) => {
                if let Some(prompt) = app.hints.list().get(i).map(|h| h.prompt.clone()) {
                    app.say(&prompt);
                }
            }
            BrainAction::ToBottom => {
                // The program puts it at the bottom itself: over the
                // viewer's offsets from before, and a glide under way.
                app.scroll.transcript = self.talk_bottom;
                app.scroll.stick = true;
                self.talk_scroll.halt();
            }
            BrainAction::ToggleSidebar => app.layout.toggle_sidebar(),
            BrainAction::TogglePane(pane) => {
                app.layout.toggle(pane);
                self.pane_toggled(pane);
            }
            BrainAction::Pane(pane, what) => {
                // From «+»'s menu (an element of the page): the menu is done.
                app.menu.open = false;
                ui::pane_act(app, pane, &what);
            }
            BrainAction::Search => self.press_search(),
            BrainAction::Take(i) => self.take(cx, i),
            BrainAction::Retry => app.retry(),
            BrainAction::CancelResume => app.cancel_resume(),
            BrainAction::Compact => {
                app.compact();
                app.menu.open = false;
            }
            BrainAction::CopyCode(key, code) => {
                cx.copy(code);
                self.copied = Some((key, Instant::now() + COPIED_FOR));
            }
            BrainAction::OpenLink(link) => self.click_link(&link),
            BrainAction::React(i) => drop(self.react(i)),
            BrainAction::Preview(kind, code) => self.preview(kind, code),
            // One selection at a time: pressing in one part drops the other's.
            BrainAction::Transcript | BrainAction::Plan | BrainAction::RunMark(_) | BrainAction::Output(..) => {
                self.focus = Focus::Transcript;
                app.composer.draft.deselect();
                if extend && clicks == 1 {
                    self.selection.extend_to(pos);
                } else {
                    self.selection.press(pos, clicks);
                }
            }
            BrainAction::Composer => {
                self.focus = Focus::Draft;
                self.selection.clear();
                self.draft.press(&mut app.composer.draft, pos, clicks, extend);
            }
            // The chip's ×: the composer keeps the keyboard and its selection.
            BrainAction::Unattach(i) => app.composer.attachments.remove(i),
            BrainAction::Sidebar | BrainAction::ResizeSidebar => {}
            // A group's head chooses its place for new chats ([`nova_brain::aim`]).
            BrainAction::Fold(Fold::Group(group)) => app.press_head(&group, &crate::ui::sidebar::clock()),
            BrainAction::Fold(f) => app.toggle_fold(f),
            BrainAction::History(a) => crate::ui::sidebar::history::act(app, a),
            BrainAction::Cloud(a) => crate::ui::cloud::act(app, a),
            BrainAction::Group(a) => {
                // A new task in a folder's project: the composer gets the keyboard, as a project's «+».
                if matches!(a, crate::ui::sidebar::arrange::GroupAction::NewTask(_)) {
                    self.focus = Focus::Draft;
                }
                crate::ui::sidebar::arrange::act(app, a, pos)
            }
            BrainAction::Talk(action) => self.talk_act(action),
            BrainAction::SignIn(provider) if provider == nova_brain::Provider::CLAUDE => app.sign_in_claude(),
            BrainAction::SignIn(_) => crate::open::settings("accounts"),
            BrainAction::Expand(key) => {
                if !app.expanded.remove(&key) {
                    app.expanded.insert(key);
                }
            }
            BrainAction::Open(path) => self.open_picture(PathBuf::from(path)),
            BrainAction::Work(act) => app.work_act(act),
            BrainAction::Queue(act) => match act {
                ui::queued::QueueAct::Edit(n) | ui::queued::QueueAct::Row(n) => {
                    app.edit_queued(n);
                    self.focus = super::Focus::Draft;
                }
                ui::queued::QueueAct::Now(n) => app.queued_now(n),
                ui::queued::QueueAct::Remove(n) => app.remove_queued(n),
                ui::queued::QueueAct::Resume => app.resume_queue(),
                ui::queued::QueueAct::Card => self.focus = super::Focus::Draft,
            },
            BrainAction::Note(ui::note::NoteAct::OtherFolder) => self.choose_folder(),
            BrainAction::Note(act) => ui::note::act(app, act),
            BrainAction::Aside(ui::aside::AsideAct::Close) => app.close_aside(),
            BrainAction::Aside(ui::aside::AsideAct::Carry) => app.carry_aside(),
            BrainAction::Aside(ui::aside::AsideAct::Copy) => {
                if let Some(Ok(text)) = app.shown_aside().and_then(|a| a.answer.clone()) {
                    cx.copy(text);
                }
            }
            BrainAction::Summary(act) => {
                use ui::summary::SummaryAct;
                match act {
                    SummaryAct::Toggle => app.toggle_summary(),
                    SummaryAct::Refresh => app.refresh_summary(),
                    SummaryAct::Close => app.close_summary(),
                    SummaryAct::Copy => {
                        if let Some(Ok(text)) = app.shown_summary().and_then(|s| s.text.clone()) {
                            cx.copy(text);
                        }
                    }
                    SummaryAct::Card => {}
                }
            }
            // The pages' and the menu's own, taken above.
            BrainAction::Dispatcher
            | BrainAction::Tasks(_)
            | BrainAction::Snooze(_)
            | BrainAction::File(_)
            | BrainAction::Edit(_)
            | BrainAction::Tidy(_)
            | BrainAction::Shelf(_)
            | BrainAction::Erase(_)
            | BrainAction::Autopilot(_)
            | BrainAction::Forget(_)
            | BrainAction::ArchiveWork(_)
            | BrainAction::Close(_)
            | BrainAction::Kit(_)
            | BrainAction::Reclaim(_)
            | BrainAction::Board(_)
            | BrainAction::Profiles
            | BrainAction::CloseProfiles
            | BrainAction::AddProfile
            | BrainAction::EditProfile(_)
            | BrainAction::DeleteProfile(_)
            | BrainAction::ProfileKind(_)
            | BrainAction::SaveProfile
            | BrainAction::CancelProfile
            | BrainAction::CheckProfile
            | BrainAction::LookProfile(_)
            | BrainAction::ServerModel(_)
            | BrainAction::AssistantSettings
            | BrainAction::ProfileField(_)
            | BrainAction::Sudo(_)
            | BrainAction::ModelMenu
            | BrainAction::ChipMenu(_)
            | BrainAction::PickFolder
            | BrainAction::RemakeFolder
            | BrainAction::TakeDesk
            | BrainAction::Attach
            | BrainAction::Begin(_)
            | BrainAction::Flyout(_)
            | BrainAction::PickRecent(_)
            | BrainAction::PickHost(_)
            | BrainAction::Menu
            | BrainAction::CloseMenu
            | BrainAction::PickModel(_)
            | BrainAction::Who(_)
            | BrainAction::PickEffort(_)
            | BrainAction::PickAutonomy(_)
            | BrainAction::RefreshLimits
            | BrainAction::Said(_)
            | BrainAction::Chat(_)
            | BrainAction::Project(_) => {}
        }
    }
}
