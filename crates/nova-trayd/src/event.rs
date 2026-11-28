// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What wakes the host thread: a request of the compositor, a call to the
//! watcher object, a signal from the bus. Each comes from a thread of its
//! own through one channel, so the host sleeps until one arrives.

use nova_tray::wire::Request;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A line of the compositor.
    Request(Request),
    /// The compositor closed stdin: the service ends.
    InputClosed,
    /// `RegisterStatusNotifierItem(service)` from `sender`.
    Register { sender: String, service: String },
    /// Another host registered with this watcher.
    HostRegistered,
    /// `name` changed hands; `new_owner` empty when it went away.
    OwnerChanged { name: String, new_owner: String },
    /// A `org.kde.StatusNotifierItem` signal of the object `path` of `sender`.
    ItemChanged { sender: String, path: String },
    /// A dbusmenu at `path` of `sender` changed its layout or lines.
    MenuChanged { sender: String, path: String },
    /// The watcher of someone else listed an item (when this service is
    /// only a host).
    WatcherRegistered(String),
    WatcherUnregistered(String),
}
