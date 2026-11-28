// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ext-session-lock-v1: screen lockers lock and unlock the session
//! ([`crate::lock`] keeps what the lock hides and who holds it).

use crate::state::NovaState;
use smithay::{
    reexports::{
        wayland_protocols::ext::session_lock::v1::server::{
            ext_session_lock_manager_v1::ExtSessionLockManagerV1,
            ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
            ext_session_lock_v1::{self, ExtSessionLockV1},
        },
        wayland_server::{
            delegate_dispatch, delegate_global_dispatch, protocol::wl_output::WlOutput, Client, DataInit, Dispatch, DisplayHandle,
        },
    },
    wayland::session_lock::{
        ExtLockSurfaceUserData, LockSurface, SessionLockHandler, SessionLockManagerGlobalData, SessionLockManagerState,
        SessionLockState, SessionLocker,
    },
};

impl SessionLockHandler for NovaState {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.protocols.session_lock
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        self.lock_session(confirmation);
    }

    fn unlock(&mut self) {
        self.unlock_session();
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        self.add_lock_surface(surface, output);
    }
}

// Smithay's `delegate_session_lock!`, written out: the lock object's
// requests pass through NovaOS first, so that an unlock is known to come
// from the locker holding the lock. Smithay's `unlock` does not say who
// asked, and runs even for a locker that never got the lock.
delegate_global_dispatch!(NovaState: [ExtSessionLockManagerV1: SessionLockManagerGlobalData] => SessionLockManagerState);
delegate_dispatch!(NovaState: [ExtSessionLockManagerV1: ()] => SessionLockManagerState);
delegate_dispatch!(NovaState: [ExtSessionLockSurfaceV1: ExtLockSurfaceUserData] => SessionLockManagerState);

impl Dispatch<ExtSessionLockV1, SessionLockState> for NovaState {
    fn request(
        state: &mut Self,
        client: &Client,
        lock: &ExtSessionLockV1,
        request: ext_session_lock_v1::Request,
        data: &SessionLockState,
        dh: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let unlock = matches!(request, ext_session_lock_v1::Request::UnlockAndDestroy);
        let handle = |state: &mut Self| {
            <SessionLockManagerState as Dispatch<ExtSessionLockV1, SessionLockState, Self>>::request(state, client, lock, request, data, dh, data_init)
        };
        if unlock {
            state.unlock_request(lock, handle);
        } else {
            handle(state);
        }
    }
}
