// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's banner at the top right, drawn by the client: the server
//! says what it says and when it came ([`NoticeModel`]); the client slides
//! it in on its own clock (`nova_shell_live::notice::Slide`) under its own
//! indicator of a key, as the compositor does. A click on it goes to the
//! server, whose banner rests in place.

use nova_anim::RectF;
use serde::{Deserialize, Serialize};

/// What happened, as the banner's first line says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeHead {
    Finished,
    Failed,
    Approval,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoticeModel {
    /// When the banner came, as the server numbers moments: a new one
    /// slides in, news joining the one that shows does not.
    pub came: u64,
    pub head: NoticeHead,
    /// The session's title; empty: a chat with no message yet.
    pub title: String,
    /// A task of the voice, not a chat.
    pub task: bool,
    pub text: String,
    /// Other sessions' news in the same banner.
    pub more: usize,
    /// It stands at the very top: a focused fullscreen window hid the bar.
    pub top: bool,
    /// The part of the screen the shell is laid out in (logical points of the screen).
    pub zone: RectF,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::local::{Draws, Model, Part};
    use crate::wire;

    #[test]
    fn a_banner_goes_as_its_model() {
        let model = Model::Notice(NoticeModel {
            came: 9,
            head: NoticeHead::Approval,
            title: "тесты NovaOS".into(),
            task: true,
            text: "$ sudo apt install ripgrep".into(),
            more: 2,
            top: false,
            zone: RectF::new(0.0, 32.0, 1280.0, 768.0),
        });
        assert_eq!(model.part(), Part::Notice);
        assert_eq!(wire::decode::<Model>(&wire::encode(&model).unwrap()).unwrap(), model);
        assert!(Draws::ALL.asks(Part::Notice) && !Draws::default().asks(Part::Notice));
    }
}
