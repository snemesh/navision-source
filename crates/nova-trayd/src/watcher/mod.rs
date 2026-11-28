// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The StatusNotifierWatcher's book of items: which program registered
//! which object, what string it goes by in `RegisteredStatusNotifierItems`,
//! and who leaves with a program. Pure; the bus object is in [`object`].

pub mod object;

use zbus::{names::BusName, zvariant::ObjectPath};

/// Where an item lives: its program's unique bus name and its object.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemKey {
    pub owner: String,
    pub path: String,
}

/// Where a registration points, before the bus name is resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// A well-known or unique bus name.
    pub name: String,
    pub path: String,
    /// How the watcher lists it.
    pub service: String,
}

/// The object of an item registered by bus name alone.
pub const ITEM_PATH: &str = "/StatusNotifierItem";

/// Reads `RegisterStatusNotifierItem`'s argument: a bus name (the object is
/// [`ITEM_PATH`]), an object path of the caller `sender` (libappindicator
/// does this), or `busname/path`. `None` when it is none of these.
pub fn parse_service(service: &str, sender: &str) -> Option<Target> {
    let (name, path) = match service.find('/') {
        Some(0) => (sender, service),
        Some(slash) => (&service[..slash], &service[slash..]),
        None => (service, ITEM_PATH),
    };
    if name.is_empty() || BusName::try_from(name).is_err() || ObjectPath::try_from(path).is_err() {
        return None;
    }
    Some(Target { name: name.to_owned(), path: path.to_owned(), service: format!("{name}{path}") })
}

/// The items registered, in order.
#[derive(Debug, Default)]
pub struct Registry {
    entries: Vec<(ItemKey, String)>,
}

impl Registry {
    /// Adds the item; false when it was there already (a program that
    /// registers twice is still one item).
    pub fn register(&mut self, key: ItemKey, service: String) -> bool {
        if self.contains(&key) {
            return false;
        }
        self.entries.push((key, service));
        true
    }

    pub fn contains(&self, key: &ItemKey) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    /// Whether `owner` has any item here.
    pub fn has_owner(&self, owner: &str) -> bool {
        self.entries.iter().any(|(k, _)| k.owner == owner)
    }

    /// `owner` left the bus: its items, gone from the book.
    pub fn owner_left(&mut self, owner: &str) -> Vec<(ItemKey, String)> {
        let (gone, kept) = std::mem::take(&mut self.entries).into_iter().partition(|(k, _)| k.owner == owner);
        self.entries = kept;
        gone
    }

    /// The item listed as `service` taken out.
    pub fn remove_service(&mut self, service: &str) -> Option<(ItemKey, String)> {
        let at = self.entries.iter().position(|(_, s)| s == service)?;
        Some(self.entries.remove(at))
    }

    /// `RegisteredStatusNotifierItems`.
    pub fn services(&self) -> Vec<String> {
        self.entries.iter().map(|(_, s)| s.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(owner: &str, path: &str) -> ItemKey {
        ItemKey { owner: owner.into(), path: path.into() }
    }

    #[test]
    fn services_in_every_shape() {
        let t = parse_service("org.kde.StatusNotifierItem-123-1", ":1.9").unwrap();
        assert_eq!((t.name.as_str(), t.path.as_str()), ("org.kde.StatusNotifierItem-123-1", ITEM_PATH));
        assert_eq!(t.service, "org.kde.StatusNotifierItem-123-1/StatusNotifierItem");
        let t = parse_service(":1.42", ":1.9").unwrap();
        assert_eq!((t.name.as_str(), t.path.as_str()), (":1.42", ITEM_PATH));
        let t = parse_service("/org/ayatana/NotificationItem/telegram", ":1.9").unwrap();
        assert_eq!((t.name.as_str(), t.path.as_str()), (":1.9", "/org/ayatana/NotificationItem/telegram"), "a path is the caller's");
        assert_eq!(t.service, ":1.9/org/ayatana/NotificationItem/telegram");
        let t = parse_service(":1.5/org/ayatana/NotificationItem/x", ":1.9").unwrap();
        assert_eq!((t.name.as_str(), t.path.as_str()), (":1.5", "/org/ayatana/NotificationItem/x"));
        assert_eq!(parse_service("", ":1.9"), None);
        assert_eq!(parse_service("/bad//path", ":1.9"), None);
        assert_eq!(parse_service("not a name", ":1.9"), None);
        assert_eq!(parse_service("/path", ""), None, "a path with no caller leads nowhere");
    }

    #[test]
    fn the_book_dedupes_and_forgets_who_leaves() {
        let mut book = Registry::default();
        assert!(book.register(key(":1.5", ITEM_PATH), "org.kde.StatusNotifierItem-5-1/StatusNotifierItem".into()));
        assert!(!book.register(key(":1.5", ITEM_PATH), ":1.5/StatusNotifierItem".into()), "the same object again is no new item");
        assert!(book.register(key(":1.5", "/second"), ":1.5/second".into()));
        assert!(book.register(key(":1.7", ITEM_PATH), ":1.7/StatusNotifierItem".into()));
        assert_eq!(book.services(), ["org.kde.StatusNotifierItem-5-1/StatusNotifierItem", ":1.5/second", ":1.7/StatusNotifierItem"]);
        let gone = book.owner_left(":1.5");
        assert_eq!(gone.iter().map(|(k, _)| k.path.as_str()).collect::<Vec<_>>(), [ITEM_PATH, "/second"]);
        assert!(!book.has_owner(":1.5") && book.has_owner(":1.7"));
        assert!(book.owner_left(":1.5").is_empty());
        assert_eq!(book.remove_service(":1.7/StatusNotifierItem").map(|(k, _)| k), Some(key(":1.7", ITEM_PATH)));
        assert!(book.services().is_empty());
    }
}
