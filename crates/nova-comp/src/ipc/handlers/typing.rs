// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A terminal session types out a program's output letter by letter, or
//! stopped (`term_typing`, from `nova-keeper`): the system's typing is
//! heard meanwhile (`crate::chrome::typing_out`).

use super::{Answer, Asker, Handler};
use nova_ipc::{Message, Request};

/// What the request needs of the compositor (`chrome/sounds.rs`).
pub(crate) trait TypingOut {
    fn term_typing(&mut self, session: u32, on: bool);
}

pub(crate) struct Typing;

impl<S: TypingOut> Handler<S> for Typing {
    fn name(&self) -> &'static str {
        "typing"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::TermTyping { .. })
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        match req {
            Request::TermTyping { session, on } => {
                state.term_typing(session, on);
                Answer::Now(Message::Ok)
            }
            _ => Answer::error("not a request of the system's typing"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    #[derive(Default)]
    struct Fake(Vec<(u32, bool)>);

    impl TypingOut for Fake {
        fn term_typing(&mut self, session: u32, on: bool) {
            self.0.push((session, on));
        }
    }

    #[test]
    fn a_session_says_it_types_and_stops() {
        let mut fake = Fake::default();
        let asker = Asker { id: 1, door: Door::Own };
        for on in [true, false] {
            assert_eq!(Typing.handle(&mut fake, asker, Request::TermTyping { session: 3, on }), Answer::Now(Message::Ok));
        }
        assert_eq!(fake.0, [(3, true), (3, false)]);
        let line: Request = serde_json::from_str(r#"{"op":"term_typing","session":3,"on":true}"#).unwrap();
        assert_eq!(line, Request::TermTyping { session: 3, on: true }, "nova-keeper's line");
    }
}
