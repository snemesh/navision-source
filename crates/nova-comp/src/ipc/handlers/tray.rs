// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray's programs and their menus (`crate::top_bar::tray`): a menu's reply
//! comes once the program has told it.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request};

/// What the tray's requests need of the compositor.
pub(crate) trait Trays {
    /// The reply now, `None` when it comes later.
    fn tray_request(&mut self, asker: Asker, req: Request) -> Option<Message>;
}

pub(crate) struct Tray;

impl<S: Trays> Handler<S> for Tray {
    fn name(&self) -> &'static str {
        "tray"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Tray | Request::TrayAction { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        Answer::now_or_later(state.tray_request(asker, req))
    }
}

impl Trays for NovaState {
    fn tray_request(&mut self, asker: Asker, req: Request) -> Option<Message> {
        self.ipc_tray(asker.id, req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake;

    impl Trays for Fake {
        fn tray_request(&mut self, _: Asker, req: Request) -> Option<Message> {
            (req == Request::Tray).then_some(Message::Ok)
        }
    }

    #[test]
    fn a_menu_answers_once_the_program_told_it() {
        let asker = Asker { id: 1, door: Door::Own };
        assert_eq!(Tray.handle(&mut Fake, asker, Request::Tray), Answer::Now(Message::Ok));
        assert_eq!(Tray.handle(&mut Fake, asker, Request::TrayAction { id: 1, action: nova_ipc::TrayAct::ContextMenu }), Answer::Later);
    }
}
