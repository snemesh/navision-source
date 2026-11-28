// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Профили» page in the window: its buttons and fields under the
//! pointer, and the keys while it is open (Tab moves between the form's
//! fields, the rest goes to the page, [`nova_brain::profiles`]).

use super::{clip::Place, BrainWindow};
use crate::ui::BrainAction;
use nova_app::{Cx, KeyEvent};

impl BrainWindow {
    /// A press on the page; `pos`, `clicks` and `extend` place the cursor
    /// in a field. False when `action` is not the page's.
    pub(super) fn profiles_act(&mut self, action: &BrainAction, pos: (f32, f32), clicks: u32, extend: bool) -> bool {
        let app = &mut self.app;
        match action {
            BrainAction::Profiles => {
                // From «Кто делает»'s last row: the menu gives way to the page.
                app.menu.open = false;
                app.projects.close();
                app.open_profiles();
            }
            BrainAction::CloseProfiles => app.profiles.hide(),
            BrainAction::Sudo(on) => app.turn_full_access(*on),
            BrainAction::AddProfile => app.profiles.add(),
            BrainAction::EditProfile(name) => app.profiles.edit(name),
            BrainAction::DeleteProfile(name) => {
                if let Some(job) = app.profiles.delete(name) {
                    app.run(job);
                }
            }
            BrainAction::ProfileKind(kind) => app.profiles.set_kind(*kind),
            BrainAction::SaveProfile => {
                if let Some(job) = app.profiles.save() {
                    app.run(job);
                }
            }
            BrainAction::CancelProfile => app.profiles.cancel(),
            BrainAction::CheckProfile => {
                if let Some(job) = app.profiles.check() {
                    app.run(job);
                }
            }
            BrainAction::LookProfile(name) => {
                if let Some(job) = app.profiles.look(name) {
                    app.run(job);
                }
            }
            BrainAction::ServerModel(name) => app.profiles.pick_model(name),
            BrainAction::AssistantSettings => {
                app.menu.open = false;
                crate::open::assistant_settings();
            }
            BrainAction::ProfileField(field) => {
                app.profiles.focus(*field);
                let at = self.form.at(*field, pos.0);
                if let (Some(form), Some(at)) = (app.profiles.form.as_mut(), at) {
                    let f = form.field_mut(*field);
                    match clicks {
                        1 => f.place(at, extend),
                        2 => f.select(nova_edit::word_at(f.text(), at)),
                        _ => f.select_all(),
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// A key while the page is open.
    pub(super) fn profiles_key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        if k.key == nova_app::Key::Tab {
            self.app.profiles.tab();
        } else if let Some((key, mods)) = nova_app::edit_key(k) {
            let (job, effect) = self.app.profiles.key(key, mods);
            if let Some(job) = job {
                self.app.run(job);
            }
            self.clip(cx, Place::Profiles, effect);
        }
        cx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, window};
    use super::super::Launch;
    use crate::ui::BrainAction;
    use nova_agent::wire::{Role, SessionInfo, State};

    /// A chat in the sidebar, by its id.
    fn chat(id: u64) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id,
            provider: nova_agent::Provider::CLAUDE,
            cwd: "/home/u".into(),
            model: None,
            autonomy: nova_agent::Autonomy::Ask,
            effort: None,
            profile: None,
            title: format!("Чат {id}"),
            state: State::Idle,
            agent_session: None,
            created: 0,
            updated: id as i64,
            plan: None,
            role: Role::Chat,
            parent: None, voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            resume_at: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn a_chat_pressed_in_the_sidebar_shows_in_place_of_the_servers_page() {
        let (mut w, f) = window("servers-to-chat", &Launch { add_server: true, ..Launch::default() });
        w.app.sessions = vec![chat(1), chat(2)];
        w.app.current = Some(1);
        assert!(w.app.profiles.open, "the servers' page is open");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Select(2));
        assert!(!w.app.profiles.open && w.app.current == Some(2), "the chat pressed shows at once, not after «Готово»");

        // The chat shown already, pressed again: the page goes too.
        w.app.open_profiles();
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Select(2));
        assert!(!w.app.profiles.open);
    }
}
