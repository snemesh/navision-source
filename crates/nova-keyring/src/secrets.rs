// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Secret Service (`org.freedesktop.secrets`, gnome-keyring in NovaOS)
//! as NovaOS's services ask it: is a key there, locked away, or missing —
//! three answers a reader of a key must tell apart, so the user hears «отоприте
//! связку ключей» and not «добавьте ключ» when the key is only locked.
//! Asking never unlocks and never shows a dialog: `SearchItems` reports
//! locked items without opening them (the attributes of a locked keyring
//! are stored hashed, its secrets encrypted).
//!
//! Also what `nova-keyring adopt` needs to fold one keyring into another:
//! the collections, their items and secrets (in a `plain` session: the
//! secret crosses the user's own bus, as with `secret-tool`), and the
//! `default` alias.

use std::collections::HashMap;
use zbus::{
    blocking::Connection,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};
use zeroize::Zeroizing;

const BUS: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROPS: &str = "org.freedesktop.DBus.Properties";

/// Where a key stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// In an unlocked keyring: reading it asks nothing.
    Unlocked,
    /// Only in a locked keyring: reading it asks for the keyring's password.
    Locked,
    /// Nowhere.
    Missing,
}

/// The keyring did not answer (no session bus, no Secret Service, an error).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the keyring did not answer: {}", self.0)
    }
}

fn gone(e: impl std::fmt::Display) -> Unreachable {
    Unreachable(e.to_string())
}

/// The session's Secret Service.
pub struct Secrets {
    conn: Connection,
}

/// A keyring (collection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub path: OwnedObjectPath,
    pub label: String,
    pub locked: bool,
}

/// One stored secret, read whole.
pub struct Entry {
    pub label: String,
    pub attributes: HashMap<String, String>,
    pub modified: u64,
    pub secret: Zeroizing<Vec<u8>>,
    pub content_type: String,
}

impl Secrets {
    pub fn session() -> Result<Self, Unreachable> {
        Connection::session().map(|conn| Self { conn }).map_err(gone)
    }

    fn call<B, R>(&self, path: &str, iface: &str, method: &str, body: &B) -> Result<R, Unreachable>
    where
        B: serde::ser::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let reply = self.conn.call_method(Some(BUS), path, Some(iface), method, body).map_err(gone)?;
        reply.body().deserialize::<R>().map_err(gone)
    }

    fn prop<T: TryFrom<OwnedValue>>(&self, path: &str, iface: &str, name: &str) -> Result<T, Unreachable> {
        let v: OwnedValue = self.call(path, PROPS, "Get", &(iface, name))?;
        T::try_from(v).map_err(|_| Unreachable(format!("{name} of {path} has an unexpected type")))
    }

    /// Where the item with `attributes` stands.
    pub fn find(&self, attributes: &[(&str, &str)]) -> Result<Found, Unreachable> {
        let query: HashMap<&str, &str> = attributes.iter().copied().collect();
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = self.call(ROOT, SERVICE, "SearchItems", &(query,))?;
        Ok(classify(unlocked.len(), locked.len()))
    }

    /// Returns once the item with `attributes` is no longer only in a
    /// locked keyring: it sleeps on the Secret Service's `CollectionChanged`
    /// (sent when a keyring is unlocked) and asks again on each, with no
    /// timer — a reader that found its key locked waits for the user to
    /// unlock it instead of keeping «no key». It waits as long as the keyring
    /// stays locked: the caller gives it a thread of its own.
    pub fn wait_unlocked(&self, attributes: &[(&str, &str)]) -> Result<Found, Unreachable> {
        use zbus::{blocking::MessageIterator, message::Type, MatchRule};
        // Subscribed before the first look: an unlock in between is seen.
        let rule = MatchRule::builder().msg_type(Type::Signal).sender(BUS).and_then(|r| r.interface(SERVICE)).and_then(|r| r.member("CollectionChanged")).map_err(gone)?.build();
        // Signals queue only while the look runs; one is enough to look again.
        let mut changes = MessageIterator::for_match_rule(rule, &self.conn, Some(8)).map_err(gone)?;
        loop {
            let found = self.find(attributes)?;
            if found != Found::Locked {
                return Ok(found);
            }
            match changes.next() {
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(gone(e)),
                None => return Err(Unreachable("the session bus closed".into())),
            }
        }
    }

    /// Every keyring of the session.
    pub fn collections(&self) -> Result<Vec<Collection>, Unreachable> {
        let paths: Vec<OwnedObjectPath> = self.prop(ROOT, SERVICE, "Collections")?;
        paths
            .into_iter()
            .map(|path| {
                let label = self.prop(&path, COLLECTION, "Label")?;
                let locked = self.prop(&path, COLLECTION, "Locked")?;
                Ok(Collection { path, label, locked })
            })
            .collect()
    }

    /// The keyring an alias (`default`) points at, if any.
    pub fn alias(&self, name: &str) -> Result<Option<OwnedObjectPath>, Unreachable> {
        let path: OwnedObjectPath = self.call(ROOT, SERVICE, "ReadAlias", &(name,))?;
        Ok(Some(path).filter(|p| p.as_str() != "/"))
    }

    pub(crate) fn set_alias(&self, name: &str, to: &ObjectPath<'_>) -> Result<(), Unreachable> {
        self.call::<_, ()>(ROOT, SERVICE, "SetAlias", &(name, to))
    }

    /// Every item of `collection` with its secret; the keyring must be unlocked.
    pub fn entries(&self, collection: &ObjectPath<'_>) -> Result<Vec<Entry>, Unreachable> {
        let session = self.plain_session()?;
        let items: Vec<OwnedObjectPath> = self.prop(collection, COLLECTION, "Items")?;
        let mut out = Vec::new();
        for item in items {
            let (_, _params, value, content_type): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) = self.call(&item, ITEM, "GetSecret", &(&session,))?;
            out.push(Entry {
                label: self.prop(&item, ITEM, "Label")?,
                attributes: self.prop(&item, ITEM, "Attributes")?,
                modified: self.prop(&item, ITEM, "Modified")?,
                secret: Zeroizing::new(value),
                content_type,
            });
        }
        Ok(out)
    }

    /// The modification time of the item with exactly `attributes` in
    /// `collection`, if there is one.
    pub(crate) fn modified_in(&self, collection: &ObjectPath<'_>, attributes: &HashMap<String, String>) -> Result<Option<u64>, Unreachable> {
        let found: Vec<OwnedObjectPath> = self.call(collection, COLLECTION, "SearchItems", &(attributes,))?;
        for item in found {
            let theirs: HashMap<String, String> = self.prop(&item, ITEM, "Attributes")?;
            if &theirs == attributes {
                return self.prop(&item, ITEM, "Modified").map(Some);
            }
        }
        Ok(None)
    }

    /// Stores `entry` in `collection`, replacing an item with the same attributes.
    pub fn store(&self, collection: &ObjectPath<'_>, entry: &Entry) -> Result<(), Unreachable> {
        let session = self.plain_session()?;
        let props: HashMap<&str, Value> = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(entry.label.as_str())),
            ("org.freedesktop.Secret.Item.Attributes", Value::from(entry.attributes.clone())),
        ]);
        let secret = (&session, Vec::<u8>::new(), entry.secret.as_slice(), entry.content_type.as_str());
        let (_item, prompt): (OwnedObjectPath, OwnedObjectPath) = self.call(collection, COLLECTION, "CreateItem", &(props, secret, true))?;
        if prompt.as_str() != "/" {
            return Err(Unreachable("the keyring asked for a prompt to store an item (is it locked?)".into()));
        }
        Ok(())
    }

    /// Deletes a keyring (its file goes too).
    pub fn delete(&self, collection: &ObjectPath<'_>) -> Result<(), Unreachable> {
        let prompt: OwnedObjectPath = self.call(collection, COLLECTION, "Delete", &())?;
        if prompt.as_str() != "/" {
            return Err(Unreachable("the keyring asked for a prompt to delete a collection".into()));
        }
        Ok(())
    }

    fn plain_session(&self) -> Result<OwnedObjectPath, Unreachable> {
        let (_, session): (OwnedValue, OwnedObjectPath) = self.call(ROOT, SERVICE, "OpenSession", &("plain", Value::from("")))?;
        Ok(session)
    }
}

/// A key found unlocked anywhere can be read without a dialog.
fn classify(unlocked: usize, locked: usize) -> Found {
    if unlocked > 0 {
        Found::Unlocked
    } else if locked > 0 {
        Found::Locked
    } else {
        Found::Missing
    }
}

/// [`Secrets::find`] in one call: connect, ask, say.
pub fn find(attributes: &[(&str, &str)]) -> Result<Found, Unreachable> {
    Secrets::session()?.find(attributes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unlocked_copy_wins_and_nothing_is_missing() {
        assert_eq!(classify(1, 1), Found::Unlocked);
        assert_eq!(classify(0, 2), Found::Locked);
        assert_eq!(classify(0, 0), Found::Missing);
    }
}
