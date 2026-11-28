// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's hands (`crate::agent::hands`): a gesture's reply comes once
//! it is done, a settle's once the screen is still.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request};

/// What the hands need of the compositor.
pub(crate) trait AgentHands {
    /// The reply now, `None` when it comes later.
    fn hands_request(&mut self, asker: Asker, req: Request) -> Option<Message>;
}

pub(crate) struct Hands;

impl<S: AgentHands> Handler<S> for Hands {
    fn name(&self) -> &'static str {
        "hands"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Gesture { .. } | Request::WaitSettled { .. } | Request::WaitWindowReady { .. } | Request::PointerPosition)
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        Answer::now_or_later(state.hands_request(asker, req))
    }
}

impl AgentHands for NovaState {
    fn hands_request(&mut self, asker: Asker, req: Request) -> Option<Message> {
        self.agent_request(asker.id, req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake;

    impl AgentHands for Fake {
        fn hands_request(&mut self, _: Asker, req: Request) -> Option<Message> {
            (req == Request::PointerPosition).then_some(Message::Ok)
        }
    }

    #[test]
    fn a_gesture_answers_once_done() {
        let asker = Asker { id: 1, door: Door::Agent };
        assert_eq!(Hands.handle(&mut Fake, asker, Request::PointerPosition), Answer::Now(Message::Ok));
        let settle = serde_json::from_str(r#"{"op":"wait_settled"}"#).unwrap();
        assert_eq!(Hands.handle(&mut Fake, asker, settle), Answer::Later);
    }
}
