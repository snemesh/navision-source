// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The release gate (plan H2/H3): what serializes a release against the registry feed. `guard::release` reads the
//! registry once and hands out a `Release` naming the view's revision at that reading; every effect of the admitted
//! intent — the consumer's call and each send of its answer or stream — goes through `Gate::send`, which holds the
//! view's lock while it checks the token AND runs the effect. The feed applies its events under the same lock, so an
//! event that cuts the binding either lands before the effect (the token no longer holds: refused) or after it is
//! done (the cut then ends what follows). There is no window between the check and the effect.
//!
//! The effect must not block: a send is a nonblocking write (`MSG_DONTWAIT`, as `Permit::write` in
//! `phone/authority.rs`); on EAGAIN the caller waits for readiness OUTSIDE the gate and asks it again with the same
//! token, which is checked again. A consumer that is the Hub is a message to its actor, not the work itself.
use super::{admission::Refusal, feed::View};
use nova_phone::app::Binding;
use std::sync::{Arc, Mutex};

/// Permission to take effect, valid until the view cuts its binding. Only `guard::release` makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release { binding: Binding, revision: u64 }

impl Release {
    pub(super) fn new(binding: Binding, revision: u64) -> Self { Self { binding, revision } }
    pub fn binding(&self) -> &Binding { &self.binding }
}

#[derive(Clone)]
pub(crate) struct Gate { view: Arc<Mutex<View>> }

impl Gate {
    pub fn new(view: Arc<Mutex<View>>) -> Self { Self { view } }

    /// Runs `effect` only if `release` still holds, under the lock the feed invalidates under.
    pub fn send<T>(&self, release: &Release, effect: impl FnOnce() -> T) -> Result<T, Refusal> {
        let view = self.view.lock().map_err(|_| Refusal::Stale)?;
        if !view.holds(&release.binding, release.revision) { return Err(Refusal::Stale); }
        let done = effect();
        drop(view);
        Ok(done)
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
