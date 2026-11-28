// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The app's line to the compositor ([`nova_app::comp_line`]) as Settings
//! hear it: the watched section's model, a refusal, the end of the line.

use nova_ipc::{Event, Message, Request, SectionModel};

/// What the compositor said.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The model of the section the app watches, asked for or changed.
    Model(Box<SectionModel>),
    /// A request was refused: why, in words.
    Refused(String),
    /// The connection ended: the compositor went away.
    Gone,
}

/// Where requests go: the socket, or a fake in tests.
pub trait Link {
    /// Send `req`; false when the line is down.
    fn send(&mut self, req: &Request) -> bool;
    /// What came back since the last look.
    fn heard(&mut self) -> Vec<Heard>;
}

/// No line at all: the socket could not be reached when the app started.
pub struct Down;

impl Link for Down {
    fn send(&mut self, _: &Request) -> bool {
        false
    }
    fn heard(&mut self) -> Vec<Heard> {
        Vec::new()
    }
}

/// The control socket of the compositor this app runs on.
pub struct Socket(nova_app::comp_line::CompLine);

impl Socket {
    /// Connect, with `wake` called whenever something comes back.
    pub fn connect(wake: nova_app::Waker) -> std::io::Result<Self> {
        nova_app::comp_line::CompLine::connect("settings-link", wake).map(Socket)
    }
}

/// What a message from the compositor means to the app; `None`: nothing
/// (an `ok`, another event).
fn heard_of(message: Message) -> Option<Heard> {
    match message {
        Message::SettingsModel { model } | Message::Event { event: Event::SettingsChanged { model } } => Some(Heard::Model(model)),
        Message::Error { message } => Some(Heard::Refused(message)),
        _ => None,
    }
}

impl Link for Socket {
    fn send(&mut self, req: &Request) -> bool {
        self.0.send(req)
    }

    fn heard(&mut self) -> Vec<Heard> {
        self.0
            .lines()
            .into_iter()
            .filter_map(|line| match line {
                nova_app::comp_line::Line::Message(m) => heard_of(m),
                nova_app::comp_line::Line::Gone => Some(Heard::Gone),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_and_refusals_are_heard_and_the_rest_is_not() {
        let model: SectionModel = nova_settings::MouseModel { natural_scroll: true, ..Default::default() }.into();
        assert_eq!(heard_of(Message::SettingsModel { model: Box::new(model.clone()) }), Some(Heard::Model(Box::new(model.clone()))));
        assert_eq!(heard_of(Message::Event { event: Event::SettingsChanged { model: Box::new(model.clone()) } }), Some(Heard::Model(Box::new(model))));
        assert_eq!(heard_of(Message::Error { message: "no".into() }), Some(Heard::Refused("no".into())));
        assert_eq!(heard_of(Message::Ok), None);
    }
}
