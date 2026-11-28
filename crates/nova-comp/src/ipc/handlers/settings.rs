// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings as an app sees them over the socket: a section's model to
//! draw, watched for changes, and a control's action done as a click on
//! it would.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request, SectionId, SectionModel, SettingsAction};

/// What Settings' requests need of the compositor.
pub(crate) trait SettingsPort {
    /// The model of `section`, a key typed as stars; with `watch` client
    /// `asker` is told when it changes, without it no longer.
    fn settings_model(&mut self, asker: u64, section: SectionId, watch: bool) -> SectionModel;
    fn settings_act(&mut self, action: SettingsAction);
    /// Client `asker`'s places to press now, over its window of `app_id`.
    fn app_hits(&mut self, asker: u64, app_id: String, hits: Vec<nova_ipc::ShellHit>);
}

pub(crate) struct Settings;

impl<S: SettingsPort> Handler<S> for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::SettingsModel { .. } | Request::SettingsAction { .. } | Request::AppHits { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match req {
            Request::SettingsModel { section, watch } => match SectionId::by_key(&section) {
                Some(id) => Answer::Now(Message::SettingsModel { model: Box::new(state.settings_model(asker.id, id, watch)) }),
                None => {
                    let keys: Vec<&str> = SectionId::ALL.iter().map(|s| s.key()).collect();
                    Answer::error(format!("no settings section {section}: {}", keys.join(", ")))
                }
            },
            Request::SettingsAction { action } => {
                state.settings_act(action);
                Answer::Now(Message::Ok)
            }
            Request::AppHits { app_id, hits } => {
                state.app_hits(asker.id, app_id, hits);
                Answer::Now(Message::Ok)
            }
            _ => Answer::error("not a request of Settings"),
        }
    }
}

impl SettingsPort for NovaState {
    fn settings_model(&mut self, asker: u64, section: SectionId, watch: bool) -> SectionModel {
        let before = self.ipc_watched(asker);
        let now = watch.then_some(section);
        if before != now {
            // The watch first: what a section starts when it shows looks
            // at who shows it (`NovaState::settings_shows`).
            self.ipc_watch_settings(asker, now);
            if let Some(old) = before {
                crate::settings_page::app_left(self, old);
            }
            if let Some(new) = now {
                crate::settings_page::app_shown(self, new);
            }
            self.settings_pages();
        }
        let model = self.settings_model_of(section);
        self.ipc_watch_told(asker, &model);
        model
    }

    fn settings_act(&mut self, action: SettingsAction) {
        self.settings_action(action);
    }

    fn app_hits(&mut self, asker: u64, app_id: String, hits: Vec<nova_ipc::ShellHit>) {
        self.ipc_app_hits_told(asker, app_id, hits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;
    use nova_ipc::{SettingKey, SectionModel};

    #[derive(Default)]
    struct Fake {
        watched: Vec<(u64, SectionId, bool)>,
        acts: Vec<SettingsAction>,
    }

    impl SettingsPort for Fake {
        fn settings_model(&mut self, asker: u64, section: SectionId, watch: bool) -> SectionModel {
            self.watched.push((asker, section, watch));
            nova_settings::MouseModel::default().into()
        }
        fn settings_act(&mut self, action: SettingsAction) {
            self.acts.push(action);
        }
        fn app_hits(&mut self, _: u64, _: String, _: Vec<nova_ipc::ShellHit>) {}
    }

    #[test]
    fn a_section_by_its_key_is_watched_for_its_asker() {
        let (mut fake, asker) = (Fake::default(), Asker { id: 7, door: Door::Own });
        let answer = Settings.handle(&mut fake, asker, Request::SettingsModel { section: "desktop".into(), watch: true });
        assert!(matches!(answer, Answer::Now(Message::SettingsModel { .. })));
        assert_eq!(fake.watched, [(7, SectionId::Dock, true)], "an older key finds its section");
        let Answer::Now(Message::Error { message }) = Settings.handle(&mut fake, asker, Request::SettingsModel { section: "notifications".into(), watch: false }) else { panic!("a stranger") };
        assert!(message.contains("notifications") && message.contains("wifi"), "{message}");
        assert_eq!(fake.watched.len(), 1, "an unknown section changes no watch");
    }

    #[test]
    fn an_action_is_done_as_a_click() {
        let (mut fake, asker) = (Fake::default(), Asker { id: 1, door: Door::Own });
        let a = SettingsAction::Toggle(SettingKey::Dust);
        assert_eq!(Settings.handle(&mut fake, asker, Request::SettingsAction { action: a.clone() }), Answer::Now(Message::Ok));
        assert_eq!(fake.acts, [a]);
    }
}
