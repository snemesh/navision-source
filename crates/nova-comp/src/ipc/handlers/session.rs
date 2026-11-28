// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS itself restarted as the power menu does (`crate::agent::pending_restart`):
//! now, once no agent works, called off, or only asked about; and the
//! session locked with NovaOS's own lock screen (`crate::lock`).

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{Message, Request, RestartAct};

/// What a restart needs of the compositor.
pub(crate) trait Restarts {
    fn restart(&mut self, act: RestartAct) -> Message;
    fn lock(&mut self) -> Message;
}

pub(crate) struct Session;

impl<S: Restarts> Handler<S> for Session {
    fn name(&self) -> &'static str {
        "session"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Restart { .. } | Request::Lock)
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        match req {
            Request::Restart { act } => Answer::Now(state.restart(act)),
            Request::Lock => Answer::Now(state.lock()),
            _ => Answer::error("not a request about the session"),
        }
    }
}

impl Restarts for NovaState {
    fn restart(&mut self, act: RestartAct) -> Message {
        self.ipc_restart(act)
    }

    fn lock(&mut self) -> Message {
        self.lock_own();
        if self.lock.hides_desktop() {
            Message::Ok
        } else {
            Message::Error { message: "not locked: nova-auth is not next to the compositor, nothing could unlock".into() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake(Vec<RestartAct>);

    impl Restarts for Fake {
        fn restart(&mut self, act: RestartAct) -> Message {
            self.0.push(act);
            Message::Ok
        }

        fn lock(&mut self) -> Message {
            Message::Ok
        }
    }

    #[test]
    fn a_restart_is_answered_at_once() {
        let mut fake = Fake(Vec::new());
        assert_eq!(Session.handle(&mut fake, Asker { id: 1, door: Door::Agent }, Request::Restart { act: RestartAct::WhenIdle }), Answer::Now(Message::Ok));
        assert_eq!(fake.0, [RestartAct::WhenIdle]);
        assert_eq!(Session.handle(&mut fake, Asker { id: 1, door: Door::Agent }, Request::Lock), Answer::Now(Message::Ok));
    }
}
