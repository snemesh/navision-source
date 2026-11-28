// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The StatusNotifierItem programs on the session bus as a [`Source`] of
//! tray icons: properties read with `GetAll` ([`props`]), clicks as the
//! item's methods, menus over `com.canonical.dbusmenu`, changes followed
//! through match rules added while they are wanted ([`bus`], [`signals`]).

pub mod bus;
pub mod props;
pub mod signals;

use crate::{
    tray::{Action, MenuEvent, Snapshot, Source},
    dbusmenu,
    watcher::ItemKey,
};
use bus::Bus;
use nova_tray::Menu;
use std::{collections::HashMap, time::{SystemTime, UNIX_EPOCH}};
use zbus::zvariant::{OwnedValue, Value};

const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

pub struct Sni {
    pub bus: Bus,
    /// The menu object of each item that has one, as last read.
    menus: HashMap<ItemKey, String>,
}

impl Sni {
    pub fn new(bus: Bus) -> Self {
        Self { bus, menus: HashMap::new() }
    }

    /// The item whose menu lives at `path` of `owner`.
    pub fn menu_owner(&self, owner: &str, path: &str) -> Option<ItemKey> {
        self.menus.iter().find(|(k, p)| k.owner == owner && *p == path).map(|(k, _)| k.clone())
    }

    fn menu_path(&self, key: &ItemKey) -> Result<&str, String> {
        self.menus.get(key).map(String::as_str).ok_or_else(|| "the icon has no menu".into())
    }

    fn call_menu<B>(&self, key: &ItemKey, method: &str, body: &B) -> Result<zbus::message::Message, String>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.bus.call(&key.owner, self.menu_path(key)?, MENU, method, body)
    }
}

impl Source for Sni {
    type Key = ItemKey;

    fn read(&mut self, key: &ItemKey) -> Result<Snapshot, String> {
        let reply = self.bus.call(&key.owner, &key.path, PROPERTIES, "GetAll", &(ITEM,))?;
        let all: HashMap<String, OwnedValue> = reply.body().deserialize().map_err(|e| e.to_string())?;
        let (mut snapshot, menu) = props::snapshot(&all);
        snapshot.pid = self.bus.pid(&key.owner).ok();
        if menu.is_empty() {
            self.menus.remove(key);
        } else {
            self.menus.insert(key.clone(), menu);
        }
        Ok(snapshot)
    }

    fn watch(&mut self, key: &ItemKey, on: bool) {
        let rule = bus::item_rule(&key.owner, &key.path);
        if on {
            self.bus.add_match(&rule);
        } else {
            self.bus.remove_match(&rule);
            self.menus.remove(key);
        }
    }

    fn act(&mut self, key: &ItemKey, action: Action) -> Result<(), String> {
        let call = |method: &str, x: i32, y: i32| self.bus.call(&key.owner, &key.path, ITEM, method, &(x, y)).map(drop);
        match action {
            Action::Activate { x, y } => call("Activate", x, y),
            Action::Secondary { x, y } => call("SecondaryActivate", x, y),
            Action::ContextMenu { x, y } => call("ContextMenu", x, y),
            Action::Scroll { delta, orientation } => self.bus.call(&key.owner, &key.path, ITEM, "Scroll", &(delta, orientation.sni())).map(drop),
        }
    }

    fn provide_token(&mut self, key: &ItemKey, token: &str) -> Result<(), String> {
        self.bus.call(&key.owner, &key.path, ITEM, "ProvideXdgActivationToken", &(token,)).map(drop)
    }

    fn about_to_show(&mut self, key: &ItemKey, item: i32) -> Result<(), String> {
        self.call_menu(key, "AboutToShow", &(item,)).map(drop)
    }

    fn menu_event(&mut self, key: &ItemKey, item: i32, event: MenuEvent) -> Result<(), String> {
        self.call_menu(key, "Event", &(item, event.name(), Value::I32(0), timestamp())).map(drop)
    }

    fn layout(&mut self, key: &ItemKey) -> Result<Menu, String> {
        let reply = self.call_menu(key, "GetLayout", &(0i32, -1i32, Vec::<String>::new()))?;
        let layout: dbusmenu::Layout = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(dbusmenu::menu(&layout))
    }

    fn watch_menu(&mut self, key: &ItemKey, on: bool) {
        let Ok(path) = self.menu_path(key) else { return };
        let rule = bus::menu_rule(&key.owner, path);
        if on {
            self.bus.add_match(&rule);
        } else {
            self.bus.remove_match(&rule);
        }
    }
}

/// dbusmenu's event time: milliseconds, wrapping.
fn timestamp() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u32).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_move() {
        let a = timestamp();
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert_ne!(a, timestamp());
    }
}
