// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The virtual pointer and keyboard: the headless backend's test hooks,
//! which pass for the user's own devices (agents use gestures instead,
//! [`super::hands`]).

use super::{Answer, Asker, Handler};
use crate::state::NovaState;
use nova_ipc::{KeyStep, Message, Request};

/// What the virtual devices need of the compositor.
pub(crate) trait VirtualInput {
    /// The backend has them: virtual monitors and devices go together.
    fn has_virtual_input(&self) -> bool;
    fn pointer(&mut self, x: f64, y: f64, click: bool, hold: Option<bool>, right: bool);
    fn keyboard(&mut self, keys: &[KeyStep]);
}

pub(crate) struct Devices;

impl<S: VirtualInput> Handler<S> for Devices {
    fn name(&self) -> &'static str {
        "devices"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Pointer { .. } | Request::Keyboard { .. })
    }

    fn handle(&self, state: &mut S, _: Asker, req: Request) -> Answer {
        match req {
            Request::Pointer { .. } if !state.has_virtual_input() => Answer::error("only the headless backend has a virtual pointer"),
            Request::Pointer { x, y, click, hold, right } => {
                state.pointer(x, y, click, hold, right);
                Answer::Now(Message::Ok)
            }
            Request::Keyboard { .. } if !state.has_virtual_input() => Answer::error("only the headless backend has a virtual keyboard"),
            Request::Keyboard { keys } => {
                state.keyboard(&keys);
                Answer::Now(Message::Ok)
            }
            _ => Answer::error("not a request of the virtual devices"),
        }
    }
}

impl VirtualInput for NovaState {
    fn has_virtual_input(&self) -> bool {
        NovaState::has_virtual_input(self)
    }

    fn pointer(&mut self, x: f64, y: f64, click: bool, hold: Option<bool>, right: bool) {
        self.virtual_pointer((x, y).into(), click, hold, right);
    }

    fn keyboard(&mut self, keys: &[KeyStep]) {
        self.virtual_keyboard(keys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    #[derive(Default)]
    struct Fake {
        virtual_input: bool,
        moves: usize,
    }

    impl VirtualInput for Fake {
        fn has_virtual_input(&self) -> bool {
            self.virtual_input
        }
        fn pointer(&mut self, _: f64, _: f64, _: bool, _: Option<bool>, _: bool) {
            self.moves += 1;
        }
        fn keyboard(&mut self, _: &[KeyStep]) {}
    }

    #[test]
    fn only_a_backend_with_virtual_devices_moves_them() {
        let asker = Asker { id: 1, door: Door::Own };
        let at = || Request::Pointer { x: 1.0, y: 2.0, click: true, hold: None, right: false };
        let mut real = Fake::default();
        assert_eq!(Devices.handle(&mut real, asker, at()), Answer::error("only the headless backend has a virtual pointer"));
        let mut headless = Fake { virtual_input: true, ..Fake::default() };
        assert_eq!(Devices.handle(&mut headless, asker, at()), Answer::Now(Message::Ok));
        assert_eq!((real.moves, headless.moves), (0, 1));
    }
}
