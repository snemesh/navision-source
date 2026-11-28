// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system as `nova-sysd` reads and changes it: the reply comes once it
//! has read every part, or made the change.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request, SystemChange};

/// What the system's requests need of the compositor.
pub(crate) trait SystemService {
    /// The state now, `None` when it comes once read.
    fn system(&mut self, asker: Asker) -> Option<Message>;
    /// The reply now, `None` when it comes once the change is made.
    fn set_system(&mut self, asker: Asker, change: SystemChange) -> Option<Message>;
}

pub(crate) struct System;

impl<S: SystemService> Handler<S> for System {
    fn name(&self) -> &'static str {
        "system"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::System | Request::SetSystem { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match req {
            Request::System => Answer::now_or_later(state.system(asker)),
            Request::SetSystem { change } => Answer::now_or_later(state.set_system(asker, change)),
            _ => Answer::error("not a system request"),
        }
    }
}

impl SystemService for NovaState {
    fn system(&mut self, asker: Asker) -> Option<Message> {
        self.ipc_system(asker.id)
    }

    fn set_system(&mut self, asker: Asker, change: SystemChange) -> Option<Message> {
        self.ipc_set_system(asker.id, change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake;

    impl SystemService for Fake {
        fn system(&mut self, _: Asker) -> Option<Message> {
            None
        }
        fn set_system(&mut self, _: Asker, _: SystemChange) -> Option<Message> {
            Some(Message::Ok)
        }
    }

    #[test]
    fn the_state_comes_once_read() {
        let asker = Asker { id: 1, door: Door::Own };
        assert_eq!(System.handle(&mut Fake, asker, Request::System), Answer::Later);
        assert_eq!(System.handle(&mut Fake, asker, Request::SetSystem { change: SystemChange::ToggleMute }), Answer::Now(Message::Ok));
    }
}
