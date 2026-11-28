// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The servers the person added, in their order: a name and how to reach
//! the machine by SSH. Nothing secret is kept: the login is SSH's own (the
//! agent, `~/.ssh`), and the ticket of a session lives only in memory.
//! Where the list is kept is a [`Store`]; the app's is a file.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    /// What the list calls it.
    pub name: String,
    /// `user@host`, or a `Host` of `~/.ssh/config`.
    pub ssh: String,
    /// SSH's port; 22 unless the person said otherwise.
    #[serde(default = "ssh_port")]
    pub port: u16,
}

fn ssh_port() -> u16 {
    22
}

/// Why an address cannot be a server's.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum BadAddress {
    #[error("Адрес пустой")]
    Empty,
    #[error("В адресе не может быть пробелов")]
    Spaces,
    #[error("Адрес не может начинаться с «-»")]
    Dash,
}

impl Server {
    /// A server at `ssh`, named after its host when `name` is empty.
    pub fn new(name: &str, ssh: &str, port: u16) -> Result<Self, BadAddress> {
        let ssh = ssh.trim();
        if ssh.is_empty() {
            return Err(BadAddress::Empty);
        }
        if ssh.chars().any(char::is_whitespace) {
            return Err(BadAddress::Spaces);
        }
        // `ssh` would read it as an option, not a host.
        if ssh.starts_with('-') {
            return Err(BadAddress::Dash);
        }
        let host = ssh.rsplit_once('@').map_or(ssh, |(_, host)| host);
        let name = match name.trim() {
            "" => host.to_owned(),
            name => name.to_owned(),
        };
        Ok(Self { name, ssh: ssh.to_owned(), port })
    }

    /// The host part of the address, which QUIC connects to as well.
    pub fn host(&self) -> &str {
        self.ssh.rsplit_once('@').map_or(&self.ssh, |(_, host)| host)
    }
}

/// Where the list is kept.
pub trait Store {
    /// The list as last saved; `None` before the first save.
    fn load(&self) -> io::Result<Option<String>>;
    fn save(&self, json: &str) -> io::Result<()>;
    /// Keep what is there where no save reaches it: the list could not be
    /// read, and the next save would replace it. Where it went, for the log.
    fn keep_aside(&self) -> io::Result<String>;
}

/// A file, replaced whole on every save so a crash never leaves half a list.
pub struct FileStore(pub PathBuf);

impl Store for FileStore {
    fn load(&self) -> io::Result<Option<String>> {
        match std::fs::read_to_string(&self.0) {
            Ok(json) => Ok(Some(json)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn save(&self, json: &str) -> io::Result<()> {
        if let Some(dir) = self.0.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = self.0.with_extension("part");
        std::fs::write(&part, json)?;
        std::fs::rename(&part, &self.0)
    }

    /// Beside the file, named by the second it was set aside, so that an
    /// older one set aside stays too.
    fn keep_aside(&self) -> io::Result<String> {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let aside = self.0.with_extension(format!("unreadable-{secs}.json"));
        std::fs::rename(&self.0, &aside)?;
        Ok(aside.display().to_string())
    }
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Servers {
    pub list: Vec<Server>,
}

impl Servers {
    /// The list `store` holds. An unreadable one is an error, not an empty
    /// list, and is set aside ([`Store::keep_aside`]) first, so that a save
    /// of the list the person goes on with does not overwrite what they had.
    pub fn load(store: &dyn Store) -> io::Result<Self> {
        let read = match store.load() {
            Ok(None) => return Ok(Self::default()),
            Ok(Some(json)) => serde_json::from_str(&json).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(err) => Err(err),
        };
        read.inspect_err(|err| match store.keep_aside() {
            Ok(aside) => tracing::warn!(%err, %aside, "remote: the list of servers could not be read; kept aside"),
            Err(why) => tracing::warn!(%err, %why, "remote: the list of servers could not be read, nor kept aside"),
        })
    }

    pub fn save(&self, store: &dyn Store) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        store.save(&json)
    }

    /// Adds `server`, or replaces the one of the same name.
    pub fn put(&mut self, server: Server) {
        match self.list.iter_mut().find(|s| s.name == server.name) {
            Some(same) => *same = server,
            None => self.list.push(server),
        }
    }

    /// The server `old` changed into `server`, perhaps renamed: in its place
    /// in the list, and over another one that had the new name.
    pub fn replace(&mut self, old: &str, server: Server) {
        self.list.retain(|s| s.name == old || s.name != server.name);
        match self.list.iter_mut().find(|s| s.name == old) {
            Some(same) => *same = server,
            None => self.list.push(server),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.list.retain(|s| s.name != name);
    }

    pub fn get(&self, name: &str) -> Option<&Server> {
        self.list.iter().find(|s| s.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Memory(RefCell<Option<String>>, RefCell<Vec<String>>);

    impl Store for Memory {
        fn load(&self) -> io::Result<Option<String>> {
            Ok(self.0.borrow().clone())
        }
        fn save(&self, json: &str) -> io::Result<()> {
            *self.0.borrow_mut() = Some(json.to_owned());
            Ok(())
        }
        fn keep_aside(&self) -> io::Result<String> {
            self.1.borrow_mut().extend(self.0.borrow_mut().take());
            Ok("aside".into())
        }
    }

    #[test]
    fn an_address_names_its_server() {
        let s = Server::new("", " user@build-node ", 22).unwrap();
        assert_eq!((s.name.as_str(), s.ssh.as_str(), s.host()), ("build-node", "user@build-node", "build-node"));
        assert_eq!(Server::new("Сборка", "web-01", 2222).unwrap().host(), "web-01");
        assert_eq!(Server::new("", "  ", 22), Err(BadAddress::Empty));
        assert_eq!(Server::new("", "a b", 22), Err(BadAddress::Spaces));
        assert_eq!(Server::new("", "-oProxyCommand=x", 22), Err(BadAddress::Dash));
    }

    #[test]
    fn the_list_survives_a_save() {
        let store = Memory::default();
        assert_eq!(Servers::load(&store).unwrap(), Servers::default());
        let mut servers = Servers::default();
        servers.put(Server::new("", "user@build-node", 22).unwrap());
        servers.put(Server::new("web", "deploy@web-01", 22).unwrap());
        servers.put(Server::new("web", "deploy@web-02", 22).unwrap());
        servers.save(&store).unwrap();
        let back = Servers::load(&store).unwrap();
        assert_eq!(back, servers);
        assert_eq!(back.list.len(), 2);
        assert_eq!(back.get("web").unwrap().ssh, "deploy@web-02");
        servers.remove("web");
        assert!(servers.get("web").is_none());
    }

    #[test]
    fn an_unreadable_list_is_an_error_not_an_empty_one() {
        let store = Memory(RefCell::new(Some("{oops".into())), RefCell::default());
        assert!(Servers::load(&store).is_err());
        assert_eq!(*store.1.borrow(), ["{oops"], "set aside, out of the next save's way");
        let old: Servers = serde_json::from_str(r#"{"list":[{"name":"a","ssh":"a"}]}"#).unwrap();
        assert_eq!(old.list[0].port, 22);
    }

    #[test]
    fn a_file_store_replaces_the_whole_file() {
        let dir = std::env::temp_dir().join(format!("nova-remote-servers-{}", std::process::id()));
        let store = FileStore(dir.join("servers.json"));
        assert_eq!(store.load().unwrap(), None);
        store.save("one").unwrap();
        store.save("two").unwrap();
        assert_eq!(store.load().unwrap().as_deref(), Some("two"));
        assert!(!dir.join("servers.part").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_does_not_parse_is_kept_aside_from_the_next_save() {
        let dir = std::env::temp_dir().join(format!("nova-remote-servers-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = FileStore(dir.join("servers.json"));
        std::fs::write(&store.0, "{\"list\":[{\"name\":\"a\",\"ssh\":\"a\"},]}").unwrap();
        assert!(Servers::load(&store).is_err());
        Servers::default().save(&store).unwrap();
        let kept: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
        assert!(kept.iter().any(|s| s.contains("\"ssh\":\"a\"},]")), "the list as it was is kept: {kept:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
