// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray as the service keeps it, free of D-Bus: icons by key, the
//! ids the compositor knows them by (from 1, never reused), what was last
//! told of each, open menus, and the compositor's requests routed to the
//! [`Source`]. Every change comes out as the [`Message`]s to send, and only
//! when something the compositor sees changed.

pub mod source;

use nova_tray::{wire::{Message, Request}, Item, Menu, Pixels};
pub use source::{Action, Decode, Look, MenuEvent, RawPixmap, Snapshot, Source};
use std::collections::{BTreeMap, HashMap};

/// Icons are this many pixels square until the compositor says otherwise.
pub const DEFAULT_ICON_PX: u32 = 36;
/// Sizes asked for are kept within this.
const MAX_ICON_PX: u32 = 512;

/// One icon.
struct Slot<K> {
    key: K,
    snapshot: Snapshot,
    /// The picture last decoded and what it was decoded from.
    picture: (Look, u32, Option<Pixels>),
    /// What the compositor was last told.
    told: Item,
    /// The menu while it is open: what was last sent of it.
    menu: Option<Menu>,
}

/// The icons of one [`Source`].
pub struct Tray<S: Source, D: Decode> {
    source: S,
    decode: D,
    icon_px: u32,
    /// What symbolic icons are drawn in.
    ink: Option<[u8; 3]>,
    next_id: u64,
    slots: BTreeMap<u64, Slot<S::Key>>,
    ids: HashMap<S::Key, u64>,
}

impl<S: Source, D: Decode> Tray<S, D> {
    pub fn new(source: S, decode: D) -> Self {
        Self { source, decode, icon_px: DEFAULT_ICON_PX, ink: None, next_id: 1, slots: BTreeMap::new(), ids: HashMap::new() }
    }

    pub fn source(&self) -> &S {
        &self.source
    }

    pub fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }

    /// The id the compositor knows `key` by.
    #[cfg(test)]
    pub fn id(&self, key: &S::Key) -> Option<u64> {
        self.ids.get(key).copied()
    }

    /// Reads `key` again: a new icon is told whole, a known one only when
    /// something of it changed. An icon that cannot be read is left as it was.
    pub fn refresh(&mut self, key: &S::Key) -> Vec<Message> {
        let known = self.ids.get(key).copied();
        if known.is_none() {
            // Changes are watched before the first read, so none slips between.
            self.source.watch(key, true);
        }
        let snapshot = match self.source.read(key) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                tracing::warn!(?key, %err, "cannot read a tray icon");
                if known.is_none() {
                    self.source.watch(key, false);
                }
                return Vec::new();
            }
        };
        let px = self.icon_px;
        let id = known.unwrap_or_else(|| {
            let id = self.next_id;
            self.next_id += 1;
            self.ids.insert(key.clone(), id);
            id
        });
        let previous = self.slots.remove(&id);
        let (picture, told, menu) = match previous {
            Some(slot) => (slot.picture, Some(slot.told), slot.menu),
            None => ((Look::default(), 0, None), None, None),
        };
        let picture = self.picture(&snapshot, px, picture);
        let item = item(id, &snapshot, picture.2.clone());
        let message = (told.as_ref() != Some(&item)).then(|| Message::Item { item: item.clone() });
        self.slots.insert(id, Slot { key: key.clone(), snapshot, picture, told: item, menu });
        message.into_iter().collect()
    }

    /// The icon left.
    pub fn remove(&mut self, key: &S::Key) -> Vec<Message> {
        let Some(id) = self.ids.remove(key) else { return Vec::new() };
        if let Some(slot) = self.slots.remove(&id) {
            if slot.menu.is_some() {
                self.source.watch_menu(key, false);
            }
        }
        self.source.watch(key, false);
        vec![Message::Gone { id }]
    }

    /// The program changed the menu of `key`: sent again if it is open and
    /// looks different now.
    pub fn menu_changed(&mut self, key: &S::Key) -> Vec<Message> {
        match self.ids.get(key).copied() {
            Some(id) => self.refetch(id),
            None => Vec::new(),
        }
    }

    /// Does what the compositor asks.
    pub fn request(&mut self, request: Request) -> Vec<Message> {
        match request {
            Request::Configure { icon_px, ink } => self.configure(icon_px, ink),
            Request::Activate { id, x, y } => self.act(id, Action::Activate { x, y }),
            Request::SecondaryActivate { id, x, y } => self.act(id, Action::Secondary { x, y }),
            Request::Scroll { id, delta, orientation } => self.act(id, Action::Scroll { delta, orientation }),
            Request::ContextMenu { id, x, y } => self.act(id, Action::ContextMenu { x, y }),
            Request::OpenMenu { id } => self.open_menu(id),
            Request::OpenSubmenu { id, item } => {
                let Some(key) = self.key(id) else { return Vec::new() };
                // Many programs fill a submenu only now; failing that is no error.
                if let Err(err) = self.source.about_to_show(&key, item) {
                    tracing::debug!(?key, item, %err, "AboutToShow failed");
                }
                self.event(&key, item, MenuEvent::Opened);
                self.refetch(id)
            }
            Request::MenuClicked { id, item } => {
                if let Some(key) = self.key(id) {
                    self.event(&key, item, MenuEvent::Clicked);
                }
                Vec::new()
            }
            Request::ProvideToken { id, token } => {
                let Some(key) = self.key(id) else { return Vec::new() };
                // Most programs have no such method: they ask for focus by themselves.
                if let Err(err) = self.source.provide_token(&key, &token) {
                    tracing::debug!(?key, %err, "ProvideXdgActivationToken failed");
                }
                Vec::new()
            }
            Request::CloseMenu { id } => {
                let Some(key) = self.key(id) else { return Vec::new() };
                self.event(&key, 0, MenuEvent::Closed);
                if self.slots.get_mut(&id).and_then(|s| s.menu.take()).is_some() {
                    self.source.watch_menu(&key, false);
                }
                Vec::new()
            }
        }
    }

    fn key(&self, id: u64) -> Option<S::Key> {
        self.slots.get(&id).map(|s| s.key.clone())
    }

    /// Every icon is decoded again in the new size, symbolic ones in the
    /// new ink, and told again if it looks different.
    fn configure(&mut self, icon_px: u32, ink: Option<[u8; 3]>) -> Vec<Message> {
        let px = icon_px.clamp(1, MAX_ICON_PX);
        let inked = ink != self.ink;
        if px == self.icon_px && !inked {
            return Vec::new();
        }
        self.icon_px = px;
        self.ink = ink;
        self.decode.set_ink(ink);
        let ids: Vec<u64> = self.slots.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            let Some(mut slot) = self.slots.remove(&id) else { continue };
            let old = std::mem::take(&mut slot.picture);
            let old = if inked && old.0.symbolic() { Default::default() } else { old };
            slot.picture = self.picture(&slot.snapshot, px, old);
            let item = item(id, &slot.snapshot, slot.picture.2.clone());
            if item != slot.told {
                slot.told = item;
                out.push(Message::Item { item: slot.told.clone() });
            }
            self.slots.insert(id, slot);
        }
        out
    }

    /// The picture of `snapshot`, decoded again only when what it is
    /// drawn from or its size changed.
    fn picture(&mut self, snapshot: &Snapshot, px: u32, old: (Look, u32, Option<Pixels>)) -> (Look, u32, Option<Pixels>) {
        let look = snapshot.look();
        if old.0 == *look && old.1 == px {
            return old;
        }
        let pixels = if look.is_empty() { None } else { self.decode.decode(look, px) };
        (look.clone(), px, pixels)
    }

    fn act(&mut self, id: u64, action: Action) -> Vec<Message> {
        if let Some(key) = self.key(id) {
            if let Err(err) = self.source.act(&key, action) {
                tracing::info!(?key, ?action, %err, "the tray icon refused");
            }
        }
        Vec::new()
    }

    fn event(&mut self, key: &S::Key, item: i32, event: MenuEvent) {
        if let Err(err) = self.source.menu_event(key, item, event) {
            tracing::info!(?key, item, ?event, %err, "a menu event failed");
        }
    }

    fn open_menu(&mut self, id: u64) -> Vec<Message> {
        let failed = |error: &str| vec![Message::MenuFailed { id, error: error.into() }];
        let Some(slot) = self.slots.get(&id) else { return failed("no such icon") };
        if !slot.snapshot.menu {
            return failed("the icon has no menu");
        }
        let key = slot.key.clone();
        if let Err(err) = self.source.about_to_show(&key, 0) {
            tracing::debug!(?key, %err, "AboutToShow failed");
        }
        self.event(&key, 0, MenuEvent::Opened);
        match self.source.layout(&key) {
            Ok(menu) => {
                let slot = self.slots.get_mut(&id).expect("the slot was there a moment ago");
                if slot.menu.replace(menu.clone()).is_none() {
                    self.source.watch_menu(&key, true);
                }
                vec![Message::Menu { id, menu }]
            }
            Err(err) => {
                tracing::info!(?key, %err, "cannot read a tray menu");
                failed(&err)
            }
        }
    }

    /// The open menu of `id` read again, sent when it changed.
    fn refetch(&mut self, id: u64) -> Vec<Message> {
        let Some(key) = self.slots.get(&id).filter(|s| s.menu.is_some()).map(|s| s.key.clone()) else { return Vec::new() };
        let menu = match self.source.layout(&key) {
            Ok(menu) => menu,
            Err(err) => {
                tracing::info!(?key, %err, "cannot read a tray menu again");
                return Vec::new();
            }
        };
        let Some(slot) = self.slots.get_mut(&id) else { return Vec::new() };
        if slot.menu.as_ref() == Some(&menu) {
            return Vec::new();
        }
        slot.menu = Some(menu.clone());
        vec![Message::Menu { id, menu }]
    }
}

fn item(id: u64, s: &Snapshot, icon: Option<Pixels>) -> Item {
    Item {
        id,
        app: s.app.clone(),
        title: s.title.clone(),
        tooltip: s.tooltip.clone(),
        status: s.status,
        category: s.category.clone(),
        icon,
        menu: s.menu,
        only_menu: s.only_menu,
        pid: s.pid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_tray::{wire::Orientation, MenuItem, Status};
    use std::{cell::RefCell, rc::Rc};

    /// A source of icons kept in memory; logs what is asked of it.
    #[derive(Default, Clone)]
    struct Fake(Rc<RefCell<FakeState>>);

    #[derive(Default)]
    struct FakeState {
        icons: HashMap<&'static str, Snapshot>,
        menus: HashMap<&'static str, Menu>,
        log: Vec<String>,
    }

    impl Fake {
        fn set(&self, key: &'static str, snap: Snapshot) {
            self.0.borrow_mut().icons.insert(key, snap);
        }
        fn log(&self) -> Vec<String> {
            std::mem::take(&mut self.0.borrow_mut().log)
        }
    }

    impl Source for Fake {
        type Key = &'static str;
        fn read(&mut self, key: &Self::Key) -> Result<Snapshot, String> {
            self.0.borrow().icons.get(key).cloned().ok_or_else(|| "gone".into())
        }
        fn watch(&mut self, key: &Self::Key, on: bool) {
            self.0.borrow_mut().log.push(format!("watch {key} {on}"));
        }
        fn act(&mut self, key: &Self::Key, action: Action) -> Result<(), String> {
            self.0.borrow_mut().log.push(format!("{key} {action:?}"));
            Ok(())
        }
        fn provide_token(&mut self, key: &Self::Key, token: &str) -> Result<(), String> {
            self.0.borrow_mut().log.push(format!("{key} token {token}"));
            Ok(())
        }
        fn about_to_show(&mut self, key: &Self::Key, item: i32) -> Result<(), String> {
            self.0.borrow_mut().log.push(format!("{key} about_to_show {item}"));
            Err("not supported".into())
        }
        fn menu_event(&mut self, key: &Self::Key, item: i32, event: MenuEvent) -> Result<(), String> {
            self.0.borrow_mut().log.push(format!("{key} event {item} {}", event.name()));
            Ok(())
        }
        fn layout(&mut self, key: &Self::Key) -> Result<Menu, String> {
            self.0.borrow().menus.get(key).cloned().ok_or_else(|| "no layout".into())
        }
        fn watch_menu(&mut self, key: &Self::Key, on: bool) {
            self.0.borrow_mut().log.push(format!("watch_menu {key} {on}"));
        }
    }

    /// Paints a picture of the look's name length, so tests see which look won.
    struct Painter(Rc<RefCell<usize>>);

    impl Decode for Painter {
        fn decode(&mut self, look: &Look, px: u32) -> Option<Pixels> {
            *self.0.borrow_mut() += 1;
            let shade = if look.name.is_empty() { 7 } else { look.name.len() as u8 };
            Pixels::new(px, vec![shade; (px * px * 4) as usize])
        }
    }

    fn snap(title: &str) -> Snapshot {
        Snapshot { title: title.into(), icon: Look { name: "icon".into(), ..Default::default() }, menu: true, ..Default::default() }
    }

    fn tray() -> (Tray<Fake, Painter>, Fake, Rc<RefCell<usize>>) {
        let fake = Fake::default();
        let decodes = Rc::new(RefCell::new(0));
        (Tray::new(fake.clone(), Painter(decodes.clone())), fake, decodes)
    }

    fn items(messages: &[Message]) -> Vec<&Item> {
        messages.iter().filter_map(|m| match m { Message::Item { item } => Some(item), _ => None }).collect()
    }

    #[test]
    fn icons_get_ids_and_changes_are_told_once() {
        let (mut tray, fake, decodes) = tray();
        fake.set("a", snap("A"));
        fake.set("b", snap("B"));
        let first = tray.refresh(&"a");
        assert_eq!(items(&first)[0].id, 1);
        assert_eq!(items(&first)[0].icon.as_ref().unwrap().size, DEFAULT_ICON_PX);
        assert_eq!(items(&tray.refresh(&"b"))[0].id, 2);
        assert!(tray.refresh(&"a").is_empty(), "nothing changed: nothing told");
        assert_eq!(*decodes.borrow(), 2, "an unchanged look is not decoded again");
        fake.set("a", snap("A2"));
        let changed = tray.refresh(&"a");
        assert_eq!((items(&changed)[0].id, items(&changed)[0].title.as_str()), (1, "A2"));
        assert_eq!(*decodes.borrow(), 2, "a new title keeps the picture");
        assert_eq!(fake.log(), ["watch a true", "watch b true"]);
        assert_eq!(tray.remove(&"a"), [Message::Gone { id: 1 }]);
        assert!(tray.remove(&"a").is_empty());
        assert_eq!(items(&tray.refresh(&"a"))[0].id, 3, "ids are never reused");
    }

    #[test]
    fn an_icon_that_cannot_be_read_is_not_kept() {
        let (mut tray, fake, _) = tray();
        assert!(tray.refresh(&"nobody").is_empty());
        assert_eq!(fake.log(), ["watch nobody true", "watch nobody false"]);
        assert_eq!(tray.id(&"nobody"), None);
        fake.set("a", snap("A"));
        tray.refresh(&"a");
        fake.0.borrow_mut().icons.clear();
        assert!(tray.refresh(&"a").is_empty(), "a failed read keeps the old icon");
        assert_eq!(tray.id(&"a"), Some(1));
    }

    #[test]
    fn attention_swaps_the_picture() {
        let (mut tray, fake, _) = tray();
        let mut s = snap("A");
        s.attention.name = "attention-icon".into();
        fake.set("a", s.clone());
        let before = items(&tray.refresh(&"a"))[0].icon.clone().unwrap();
        s.status = Status::NeedsAttention;
        fake.set("a", s.clone());
        let messages = tray.refresh(&"a");
        let after = items(&messages)[0];
        assert_eq!(after.status, Status::NeedsAttention);
        assert_ne!(after.icon.as_ref().unwrap(), &before);
        s.status = Status::Passive;
        fake.set("a", s);
        let messages = tray.refresh(&"a");
        assert_eq!(items(&messages)[0].icon.as_ref().unwrap(), &before);
        assert_eq!(items(&messages)[0].status, Status::Passive);
    }

    #[test]
    fn a_new_size_redraws_everything() {
        let (mut tray, fake, decodes) = tray();
        fake.set("a", snap("A"));
        fake.set("b", Snapshot { title: "no picture".into(), ..Default::default() });
        tray.refresh(&"a");
        tray.refresh(&"b");
        let told = tray.request(Request::Configure { icon_px: 48, ink: None });
        assert_eq!(items(&told).len(), 1, "every icon that looks different is told again");
        assert_eq!(items(&told)[0].icon.as_ref().unwrap().size, 48);
        assert_eq!(*decodes.borrow(), 2);
        assert!(tray.request(Request::Configure { icon_px: 48, ink: None }).is_empty());
    }

    #[test]
    fn clicks_go_to_the_source() {
        let (mut tray, fake, _) = tray();
        fake.set("a", snap("A"));
        tray.refresh(&"a");
        fake.log();
        tray.request(Request::ProvideToken { id: 1, token: "t1".into() });
        tray.request(Request::Activate { id: 1, x: 5, y: 6 });
        tray.request(Request::Scroll { id: 1, delta: -2, orientation: Orientation::Horizontal });
        tray.request(Request::ContextMenu { id: 9, x: 0, y: 0 });
        tray.request(Request::ProvideToken { id: 9, token: "t2".into() });
        assert_eq!(fake.log(), ["a token t1", "a Activate { x: 5, y: 6 }", "a Scroll { delta: -2, orientation: Horizontal }"]);
    }

    fn line(id: i32, label: &str) -> MenuItem {
        MenuItem { id, label: label.into(), enabled: true, ..Default::default() }
    }

    #[test]
    fn menus_open_follow_changes_and_close() {
        let (mut tray, fake, _) = tray();
        fake.set("a", snap("A"));
        fake.set("plain", Snapshot { menu: false, ..snap("P") });
        tray.refresh(&"a");
        tray.refresh(&"plain");
        assert!(matches!(&tray.request(Request::OpenMenu { id: 2 })[..], [Message::MenuFailed { id: 2, .. }]));
        assert!(matches!(&tray.request(Request::OpenMenu { id: 1 })[..], [Message::MenuFailed { id: 1, .. }]), "no layout yet");
        fake.log();
        let menu = Menu { revision: 1, items: vec![line(1, "Открыть")] };
        fake.0.borrow_mut().menus.insert("a", menu.clone());
        assert_eq!(tray.request(Request::OpenMenu { id: 1 }), [Message::Menu { id: 1, menu: menu.clone() }]);
        assert_eq!(fake.log(), ["a about_to_show 0", "a event 0 opened", "watch_menu a true"]);
        assert!(tray.menu_changed(&"a").is_empty(), "the same layout is not sent again");
        let grown = Menu { revision: 2, items: vec![line(1, "Открыть"), line(2, "Выход")] };
        fake.0.borrow_mut().menus.insert("a", grown.clone());
        assert_eq!(tray.menu_changed(&"a"), [Message::Menu { id: 1, menu: grown }]);
        assert!(tray.request(Request::MenuClicked { id: 1, item: 2 }).is_empty());
        tray.request(Request::OpenSubmenu { id: 1, item: 4 });
        tray.request(Request::CloseMenu { id: 1 });
        assert_eq!(fake.log(), ["a event 2 clicked", "a about_to_show 4", "a event 4 opened", "a event 0 closed", "watch_menu a false"]);
        fake.0.borrow_mut().menus.insert("a", menu);
        assert!(tray.menu_changed(&"a").is_empty(), "a closed menu is not followed");
    }

    #[test]
    fn an_icon_leaving_with_its_menu_open_stops_following_it() {
        let (mut tray, fake, _) = tray();
        fake.set("a", snap("A"));
        fake.0.borrow_mut().menus.insert("a", Menu::default());
        tray.refresh(&"a");
        tray.request(Request::OpenMenu { id: 1 });
        fake.log();
        tray.remove(&"a");
        assert_eq!(fake.log(), ["watch_menu a false", "watch a false"]);
    }
}
