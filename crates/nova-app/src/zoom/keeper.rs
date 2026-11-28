// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keeping a key's zoom in the settings file: the compositor is asked to
//! (`SettingsAction::Zoom` on the control socket) on a [`Worker`] of the
//! window's, which runs only while there is a zoom to send and takes only
//! the latest ([`Order::Latest`]): held ⌘+ sends one request after
//! another, never an older step after a newer one, and never a pile.

use crate::{worker::{Order, Worker}, Waker};
use std::path::PathBuf;

/// What came back for a zoom: whether the compositor kept it.
pub(crate) type Answer = (f64, bool);

/// The window's sender of zooms.
pub(crate) struct Keeper(Worker<f64, Answer>);

impl Keeper {
    /// The sender for `app_id`; answers wake the window through `wake`.
    /// `legacy` is the old zoom file whose line goes once the compositor
    /// kept a zoom ([`super::legacy`]).
    pub(crate) fn new(app_id: &'static str, legacy: PathBuf, wake: Waker) -> Keeper {
        Keeper(Worker::new("nova-app-zoom", Order::Latest, wake, move |zoom| {
            let kept = send(app_id, zoom);
            if kept {
                super::legacy::forget(&legacy, app_id);
            }
            (zoom, kept)
        }))
    }

    /// Keep `zoom`, after the request that is out, if any.
    pub(crate) fn keep(&self, zoom: f64) {
        self.0.push(zoom);
    }

    /// Answers that came since last asked.
    pub(crate) fn answers(&self) -> Vec<Answer> {
        self.0.answers()
    }
}

/// One request: whether the compositor took it. The socket's own ack is
/// what is waited for (`nova_ipc::Client`); a refusal is said in the log.
fn send(app_id: &str, zoom: f64) -> bool {
    let action = nova_ipc::SettingsAction::Zoom(app_id.to_owned(), zoom);
    let request = nova_ipc::Request::SettingsAction { action };
    let kept = nova_ipc::Client::connect().map_err(|e| e.to_string()).and_then(|mut c| c.act(&request).map_err(|e| e.to_string()));
    if let Err(err) = &kept {
        tracing::warn!(%err, app_id, zoom, "zoom: not kept in the settings");
    }
    kept.is_ok()
}
