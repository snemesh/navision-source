// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshotter as the user has it: its panel and the share picker
//! opened, a capture asked of the user, «Разметка» on a picture, and the
//! clipboard filled with a picture or text.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, PickMode, Request, ShotKind};

/// What the screenshotter's requests need of the compositor.
pub(crate) trait Screenshots {
    fn open_panel(&mut self, kind: ShotKind);
    /// The share picker; the reply comes when the user picks a screen or a window.
    fn share(&mut self, asker: Asker) -> Result<(), String>;
    /// The reply comes once the user captured something, and it is saved.
    fn ask_user(&mut self, asker: Asker, mode: PickMode, hint: Option<String>, max_size: Option<u32>) -> Result<(), String>;
    /// The reply comes once the file is read and on the clipboard.
    fn copy_image(&mut self, asker: Asker, path: &str, text: Option<String>, file: bool) -> Result<(), String>;
    fn copy_text(&mut self, text: String);
    /// «Разметка» on the picture at `path`.
    fn open_editor(&mut self, asker: Asker, path: &str, ai_arrows: &[[f32; 4]]) -> Answer;
}

pub(crate) struct Screenshotter;

impl<S: Screenshots> Handler<S> for Screenshotter {
    fn name(&self) -> &'static str {
        "screenshotter"
    }

    fn takes(&self, req: &Request) -> bool {
        use Request as R;
        matches!(req, R::Shot { .. } | R::Pick | R::PickShot { .. } | R::CopyImage { .. } | R::CopyText { .. } | R::OpenShot { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match req {
            Request::Shot { kind } => {
                state.open_panel(kind);
                Answer::Now(Message::Ok)
            }
            Request::Pick => Answer::later(state.share(asker)),
            Request::PickShot { mode, hint, max_size } => Answer::later(state.ask_user(asker, mode, hint, max_size)),
            Request::CopyImage { path, text, file } => Answer::later(state.copy_image(asker, &path, text, file)),
            Request::CopyText { text } => {
                state.copy_text(text);
                Answer::Now(Message::Ok)
            }
            Request::OpenShot { path, ai_arrows } => state.open_editor(asker, &path, &ai_arrows),
            _ => Answer::error("not a request of the screenshotter"),
        }
    }
}

impl Screenshots for NovaState {
    fn open_panel(&mut self, kind: ShotKind) {
        match kind {
            ShotKind::Screen => self.shot_screens(),
            ShotKind::Area => self.shot_open(nova_shell_ui::ShotKind::Quick),
            ShotKind::Panel => self.shot_open(nova_shell_ui::ShotKind::Panel),
            ShotKind::Text => self.shot_open_text(),
        }
    }

    fn share(&mut self, asker: Asker) -> Result<(), String> {
        self.shot_share(asker.id)
    }

    fn ask_user(&mut self, asker: Asker, mode: PickMode, hint: Option<String>, max_size: Option<u32>) -> Result<(), String> {
        self.shot_ask(asker.id, mode, hint, max_size)
    }

    fn copy_image(&mut self, asker: Asker, path: &str, text: Option<String>, file: bool) -> Result<(), String> {
        self.shot_copy_file(asker.id, path, text, file)
    }

    fn copy_text(&mut self, text: String) {
        let clip = crate::handlers::Clip::Text(text);
        smithay::wayland::selection::data_device::set_data_device_selection(&self.dh, &self.seat, clip.mime_types(), std::sync::Arc::new(clip));
    }

    fn open_editor(&mut self, asker: Asker, path: &str, ai_arrows: &[[f32; 4]]) -> Answer {
        self.ipc_open_shot(asker.id, std::path::Path::new(path), ai_arrows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    #[derive(Default)]
    struct Fake {
        clipboard: Vec<String>,
    }

    impl Screenshots for Fake {
        fn open_panel(&mut self, _: ShotKind) {}
        fn share(&mut self, _: Asker) -> Result<(), String> {
            Err("no screens".into())
        }
        fn ask_user(&mut self, _: Asker, _: PickMode, _: Option<String>, _: Option<u32>) -> Result<(), String> {
            Ok(())
        }
        fn copy_image(&mut self, _: Asker, _: &str, _: Option<String>, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn copy_text(&mut self, text: String) {
            self.clipboard.push(text);
        }
        fn open_editor(&mut self, _: Asker, _: &str, _: &[[f32; 4]]) -> Answer {
            Answer::Later
        }
    }

    #[test]
    fn what_waits_for_the_user_answers_later() {
        let (mut fake, asker) = (Fake::default(), Asker { id: 1, door: Door::Own });
        assert_eq!(Screenshotter.handle(&mut fake, asker, Request::PickShot { mode: PickMode::default(), hint: None, max_size: None }), Answer::Later);
        assert_eq!(Screenshotter.handle(&mut fake, asker, Request::Pick), Answer::error("no screens"), "a refusal is the reply now");
        assert_eq!(Screenshotter.handle(&mut fake, asker, Request::CopyText { text: "hi".into() }), Answer::Now(Message::Ok));
        assert_eq!(fake.clipboard, ["hi"]);
    }
}
