// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What plays and the music bar (`crate::top_bar::media`): answered at once.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request};

/// What the media requests need of the compositor.
pub(crate) trait Players {
    fn media_request(&mut self, req: Request) -> Message;
}

pub(crate) struct Media;

impl<S: Players> Handler<S> for Media {
    fn name(&self) -> &'static str {
        "media"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Media | Request::MediaAction { .. } | Request::SetMusicBar { .. })
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        Answer::Now(state.media_request(req))
    }
}

impl Players for NovaState {
    fn media_request(&mut self, req: Request) -> Message {
        self.ipc_media(req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake;

    impl Players for Fake {
        fn media_request(&mut self, _: Request) -> Message {
            Message::Ok
        }
    }

    #[test]
    fn media_answers_at_once() {
        assert_eq!(Media.handle(&mut Fake, Asker { id: 1, door: Door::Own }, Request::Media), Answer::Now(Message::Ok));
    }
}
