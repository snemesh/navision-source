// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.kde.StatusNotifierWatcher` object on the bus. Calls only pass
//! what was asked to the host thread and return: they run on zbus's own
//! thread, which must never wait for the bus it serves. The list of items
//! is the host's, shared for reading.

use crate::event::Event;
use std::sync::{mpsc::Sender, Arc, Mutex};
use zbus::{message::Header, object_server::SignalEmitter};

pub const PATH: &str = "/StatusNotifierWatcher";
pub const NAME: &str = "org.kde.StatusNotifierWatcher";
pub const INTERFACE: &str = "org.kde.StatusNotifierWatcher";

pub struct WatcherObject {
    events: Sender<Event>,
    /// `RegisteredStatusNotifierItems`, kept by the host.
    services: Arc<Mutex<Vec<String>>>,
}

impl WatcherObject {
    pub fn new(events: Sender<Event>, services: Arc<Mutex<Vec<String>>>) -> Self {
        Self { events, services }
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl WatcherObject {
    fn register_status_notifier_item(&self, service: String, #[zbus(header)] hdr: Header<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let _ = self.events.send(Event::Register { sender, service });
    }

    fn register_status_notifier_host(&self, service: String) {
        tracing::debug!(service, "a tray host registered");
        let _ = self.events.send(Event::HostRegistered);
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.services.lock().map(|s| s.clone()).unwrap_or_default()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    // Emitted by the host through the connection; declared for introspection.
    #[zbus(signal)]
    async fn status_notifier_item_registered(emitter: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(emitter: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_unregistered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn calls_reach_the_host_and_the_list_is_shared() {
        let (tx, rx) = mpsc::channel();
        let services = Arc::new(Mutex::new(vec![":1.5/StatusNotifierItem".to_owned()]));
        let object = WatcherObject::new(tx, services.clone());
        assert_eq!(object.registered_status_notifier_items(), [":1.5/StatusNotifierItem"]);
        services.lock().unwrap().clear();
        assert!(object.registered_status_notifier_items().is_empty());
        assert!(object.is_status_notifier_host_registered());
        assert_eq!(object.protocol_version(), 0);
        object.register_status_notifier_host("org.kde.StatusNotifierHost-1".into());
        assert_eq!(rx.try_recv().unwrap(), Event::HostRegistered);
    }
}
