// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Подключения» in the window: Telegram's presses (start, the step's
//! answer from its fields, the other way in, cancel, disconnect,
//! my.telegram.org in the browser), Enter in its fields, and what each
//! control is to a screen reader or an agent. A secret typed in a field is
//! handed to tg and taken out of the field at once.

use super::super::BrainWindow;
use super::plugins::open_url;
use crate::ui::kit::connect::ConnectAction;
use crate::words::kit::connect as w;
use nova_app::access::{Role, Spec};
use nova_brain::kit::connect::protocol::{Answer, Step, Way};
use nova_brain::kit::form::Field;
use nova_brain::BrainApp;

/// Where Telegram gives an app its key (api_id and api_hash).
const SITE: &str = "https://my.telegram.org/apps";

impl BrainWindow {
    pub(super) fn kit_connect(&mut self, a: &ConnectAction) {
        let app = &mut self.app;
        match a {
            ConnectAction::Start => app.connect_start(),
            ConnectAction::Next => next(app),
            ConnectAction::Use(way) => {
                app.projects.kit.form.focus_on(match way {
                    Way::Phone => Some(Field::TgPhone),
                    Way::Manual => Some(Field::TgApiId),
                    Way::Qr => None,
                });
                app.connect_answer(Answer::Use(*way));
            }
            ConnectAction::Close => {
                forget(app);
                app.connect_close();
            }
            ConnectAction::Again => {
                forget(app);
                app.projects.kit.connect.close();
                app.connect_start();
            }
            ConnectAction::Disconnect => app.connect_disconnect(),
            ConnectAction::Site => open_url(app, SITE),
            ConnectAction::Browser => {
                // Only the address the program gave for its own server's sign-in, and only https.
                let url = match app.projects.kit.connect.sheet.as_ref().and_then(|s| s.step.as_ref()) {
                    Some(Step::SignIn { url, .. }) if url.starts_with("https://") => Some(url.clone()),
                    _ => None,
                };
                if let Some(url) = url {
                    open_url(app, &url);
                }
            }
        }
    }

    /// Enter in a field of the steps: the step's answer.
    pub(super) fn kit_connect_enter(&mut self, field: Field) -> bool {
        match field {
            // From the api_id on to the api_hash.
            Field::TgApiId => self.app.projects.kit.form.focus_on(Some(Field::TgApiHash)),
            Field::TgApiHash | Field::TgPhone | Field::TgCode | Field::TgPassword => next(&mut self.app),
            _ => return false,
        }
        true
    }
}

/// The step's answer from its fields; secrets leave the fields as they go.
fn next(app: &mut BrainApp) {
    let step = app.projects.kit.connect.sheet.as_ref().and_then(|s| s.step.clone());
    let form = &mut app.projects.kit.form;
    let answer = match step {
        Some(Step::AppKeys) => Answer::AppKeys { api_id: form.text(Field::TgApiId).to_string(), api_hash: form.take(Field::TgApiHash) },
        Some(Step::Phone) => Answer::Phone(form.text(Field::TgPhone).to_string()),
        Some(Step::Code { .. }) => Answer::Code(form.take(Field::TgCode)),
        Some(Step::Password { .. }) => Answer::Password(form.take(Field::TgPassword)),
        _ => return,
    };
    let next_field = match &answer {
        Answer::Phone(_) => Some(Field::TgCode),
        Answer::Code(_) => Some(Field::TgPassword),
        _ => None,
    };
    form.focus_on(next_field);
    app.connect_answer(answer);
}

/// What was typed for connecting, gone when the steps close.
fn forget(app: &mut BrainApp) {
    let form = &mut app.projects.kit.form;
    for f in [Field::TgApiId, Field::TgApiHash, Field::TgPhone, Field::TgCode, Field::TgPassword] {
        form.clear(f);
    }
    if form.focus().is_some_and(|f| matches!(f, Field::TgApiId | Field::TgApiHash | Field::TgPhone | Field::TgCode | Field::TgPassword)) {
        form.focus_on(None);
    }
}

pub(super) fn spec(app: &BrainApp, a: &ConnectAction) -> Spec {
    let armed = app.projects.kit.connect.armed;
    match a {
        ConnectAction::Start => Spec::called(Role::Button, w::connect()),
        ConnectAction::Next => Spec::named(Role::Button, w::next()),
        ConnectAction::Use(Way::Phone) => Spec::named(Role::Button, w::by_phone()),
        ConnectAction::Use(Way::Qr) => Spec::named(Role::Button, w::by_qr()),
        ConnectAction::Use(Way::Manual) => Spec::named(Role::Button, w::by_hand()),
        ConnectAction::Browser => Spec::named(Role::Button, w::open_again()),
        ConnectAction::Close => Spec::named(Role::Button, w::cancel()),
        ConnectAction::Again => Spec::named(Role::Button, w::again()),
        ConnectAction::Disconnect if armed => Spec::named(Role::Button, w::really_disconnect()),
        ConnectAction::Disconnect => Spec::named(Role::Button, w::disconnect()),
        ConnectAction::Site => Spec::named(Role::Link, w::open_site()),
    }
}
