// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The theme and the rules of «Программы» read again without a restart
//! (`crate::session::reload`): the reply comes once they are in use.

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::Request;

/// What a reload needs of the compositor.
pub(crate) trait ReadsAgain {
    /// Start reading for client `client`, who hears when it is done.
    fn read_again(&mut self, client: u64) -> Result<(), String>;
}

pub(crate) struct Reload;

impl<S: ReadsAgain> Handler<S> for Reload {
    fn name(&self) -> &'static str {
        "reload"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Reload)
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match req {
            Request::Reload => Answer::later(state.read_again(asker.id)),
            _ => Answer::error("not a request to read again"),
        }
    }
}

impl ReadsAgain for NovaState {
    fn read_again(&mut self, client: u64) -> Result<(), String> {
        self.reload(client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake(Result<(), String>, Vec<u64>);

    impl ReadsAgain for Fake {
        fn read_again(&mut self, client: u64) -> Result<(), String> {
            self.1.push(client);
            self.0.clone()
        }
    }

    #[test]
    fn the_reply_comes_once_it_is_read_or_at_once_when_it_cannot_start() {
        let mut fake = Fake(Ok(()), Vec::new());
        assert_eq!(Reload.handle(&mut fake, Asker { id: 4, door: Door::Agent }, Request::Reload), Answer::Later);
        assert_eq!(fake.1, [4], "the client to tell");
        let mut fake = Fake(Err("no thread".into()), Vec::new());
        assert!(matches!(Reload.handle(&mut fake, Asker { id: 4, door: Door::Agent }, Request::Reload), Answer::Now(nova_ipc::Message::Error { .. })));
    }
}
