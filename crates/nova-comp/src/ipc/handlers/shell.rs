// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's own panels as the user opens them: Settings on a section,
//! the control centre and its switches («Не беспокоить», night light),
//! the command bar.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{CommandKey, ControlKey, FocusMode, Message, Request};

/// What the shell's requests need of the compositor.
pub(crate) trait Panels {
    fn open_settings(&mut self, section: Option<&str>) -> Result<(), String>;
    fn control(&mut self, open: Option<bool>, key: Option<ControlKey>);
    fn command_bar(&mut self, open: Option<bool>, text: Option<String>, key: Option<CommandKey>) -> Message;
    fn set_focus(&mut self, mode: Option<FocusMode>);
    fn set_night(&mut self, on: bool);
}

pub(crate) struct Shell;

impl<S: Panels> Handler<S> for Shell {
    fn name(&self) -> &'static str {
        "shell"
    }

    fn takes(&self, req: &Request) -> bool {
        use Request as R;
        matches!(req, R::OpenSettings { .. } | R::Control { .. } | R::CommandBar { .. } | R::SetFocus { .. } | R::SetNight { .. })
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        match req {
            Request::OpenSettings { section } => Answer::done(state.open_settings(section.as_deref())),
            Request::Control { open, key } => {
                state.control(open, key);
                Answer::Now(Message::Ok)
            }
            Request::CommandBar { open, text, key } => Answer::Now(state.command_bar(open, text, key)),
            Request::SetFocus { on, mode } => {
                state.set_focus(on.then(|| mode.unwrap_or_default()));
                Answer::Now(Message::Ok)
            }
            Request::SetNight { on } => {
                state.set_night(on);
                Answer::Now(Message::Ok)
            }
            _ => Answer::error("not a request of the shell"),
        }
    }
}

impl Panels for NovaState {
    fn open_settings(&mut self, section: Option<&str>) -> Result<(), String> {
        self.open_settings_named(section)
    }

    fn control(&mut self, open: Option<bool>, key: Option<ControlKey>) {
        self.ipc_control(open, key);
    }

    fn command_bar(&mut self, open: Option<bool>, text: Option<String>, key: Option<CommandKey>) -> Message {
        self.ipc_command_bar(open, text, key)
    }

    fn set_focus(&mut self, mode: Option<FocusMode>) {
        NovaState::set_focus(self, mode);
    }

    fn set_night(&mut self, on: bool) {
        NovaState::set_night(self, on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    #[derive(Default)]
    struct Fake {
        focus: Option<Option<FocusMode>>,
    }

    impl Panels for Fake {
        fn open_settings(&mut self, section: Option<&str>) -> Result<(), String> {
            section.map_or(Ok(()), |s| Err(format!("no section {s}")))
        }
        fn control(&mut self, _: Option<bool>, _: Option<ControlKey>) {}
        fn command_bar(&mut self, _: Option<bool>, _: Option<String>, _: Option<CommandKey>) -> Message {
            Message::Ok
        }
        fn set_focus(&mut self, mode: Option<FocusMode>) {
            self.focus = Some(mode);
        }
        fn set_night(&mut self, _: bool) {}
    }

    #[test]
    fn focus_on_without_a_mode_is_the_default_one() {
        let (mut fake, asker) = (Fake::default(), Asker { id: 1, door: Door::Own });
        assert_eq!(Shell.handle(&mut fake, asker, Request::SetFocus { on: true, mode: None }), Answer::Now(Message::Ok));
        assert_eq!(fake.focus, Some(Some(FocusMode::default())));
        Shell.handle(&mut fake, asker, Request::SetFocus { on: false, mode: Some(FocusMode::default()) });
        assert_eq!(fake.focus, Some(None), "off is off whatever the mode");
        assert_eq!(Shell.handle(&mut fake, asker, Request::OpenSettings { section: Some("x".into()) }), Answer::error("no section x"));
    }
}
