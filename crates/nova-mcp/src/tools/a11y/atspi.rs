// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! AT-SPI2 as an [`AccessibleSource`]: the accessibility bus of the session
//! (`org.a11y.Bus.GetAddress` on the session bus, or `AT_SPI_BUS_ADDRESS`)
//! and plain method calls on it — `org.a11y.atspi.Accessible`, `Component`,
//! `Text` and `Value` to read, `Action`, `EditableText`, `Component` and
//! `Value` to act — each given up after [`CALL_TIMEOUT`].

use super::{
    act::{pick_action, Act},
    element::{Element, Rect, States},
    walk::{AccessibleSource, App},
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use zbus::{
    blocking::Connection,
    zvariant::{DynamicType, OwnedObjectPath, OwnedValue},
};

/// An app that hangs costs this per call, then its walk stops.
pub const CALL_TIMEOUT: Duration = Duration::from_millis(500);

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const TEXT: &str = "org.a11y.atspi.Text";
const VALUE: &str = "org.a11y.atspi.Value";
const APPLICATION: &str = "org.a11y.atspi.Application";
const ACTION: &str = "org.a11y.atspi.Action";
const EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// `ATSPI_COORD_TYPE_WINDOW`: relative to the toplevel.
const COORD_WINDOW: u32 = 1;
/// Characters of a text field read at most.
const TEXT_MAX: i32 = 200;

/// One element on the bus: the app's unique name and the object's path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Node {
    bus: Arc<str>,
    path: OwnedObjectPath,
}

/// A connection to the accessibility bus.
#[derive(Clone)]
pub struct Atspi {
    bus: Connection,
}

impl Atspi {
    /// The session's accessibility bus. Its socket gone or taken by
    /// another daemon (a test's private bus that borrowed the session's
    /// runtime folder, #679 — seen again 15.11, and every `ui_*` failed for
    /// a day): the session's bus service is restarted once and the bus
    /// reached again. Apps that were on the old bus come back when they restart.
    pub fn connect() -> Result<Self, String> {
        match Self::connect_on(None) {
            Err(why) if broken(&why) && std::env::var("AT_SPI_BUS_ADDRESS").map_or(true, |a| a.is_empty()) => {
                let restarted = std::process::Command::new("systemctl")
                    .args(["--user", "restart", "at-spi-dbus-bus.service"])
                    .stdin(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if !restarted {
                    return Err(why);
                }
                eprintln!("nova-mcp: the accessibility bus was unreachable ({why}); at-spi-dbus-bus restarted");
                Self::connect_on(None).map_err(|again| format!("{again} (after restarting at-spi-dbus-bus)"))
            }
            other => other,
        }
    }

    /// The accessibility bus of session bus `session` (`None`: this
    /// server's own, or `AT_SPI_BUS_ADDRESS`).
    pub fn connect_on(session: Option<&str>) -> Result<Self, String> {
        let address = match (session, std::env::var("AT_SPI_BUS_ADDRESS")) {
            (Some(session), _) => bus_address_on(session)?,
            (None, Ok(a)) if !a.is_empty() => a,
            _ => bus_address()?,
        };
        let bus = zbus::blocking::connection::Builder::address(address.as_str())
            .and_then(|b| b.method_timeout(CALL_TIMEOUT).build())
            .map_err(|e| unreachable(&address, &e.to_string()))?;
        Ok(Self { bus })
    }

    /// The bus still answers (a ping of its daemon).
    pub fn alive(&self) -> bool {
        self.bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus.Peer"), "Ping", &()).is_ok()
    }

    fn call<B, R>(&self, node: &Node, iface: &str, method: &str, body: &B) -> Result<R, String>
    where
        B: serde::Serialize + DynamicType,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let reply = self.bus.call_method(Some(&*node.bus), node.path.as_str(), Some(iface), method, body).map_err(|e| e.to_string())?;
        reply.body().deserialize::<R>().map_err(|e| e.to_string())
    }

    fn prop<T: TryFrom<OwnedValue>>(&self, node: &Node, iface: &str, name: &str) -> Option<T> {
        let v: OwnedValue = self.call(node, PROPERTIES, "Get", &(iface, name)).ok()?;
        T::try_from(v).ok()
    }

    fn pid(&self, bus: &str) -> Option<u32> {
        let reply = self.bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &(bus,)).ok()?;
        reply.body().deserialize::<u32>().ok()
    }

    /// What a text field holds or where a slider stands; never a password.
    fn value(&self, node: &Node, role: &str, states: States, ifaces: &[String]) -> Option<String> {
        if role == "password text" {
            return None;
        }
        let has = |i: &str| ifaces.iter().any(|x| x == i);
        if has(VALUE) && matches!(role, "slider" | "scroll bar" | "spin button" | "progress bar" | "level bar" | "dial") {
            let v: f64 = self.prop(node, VALUE, "CurrentValue")?;
            return Some(format!("{}", (v * 100.0).round() / 100.0));
        }
        if has(TEXT) && (states.has(States::EDITABLE) || matches!(role, "entry" | "spin button")) {
            let count: i32 = self.prop(node, TEXT, "CharacterCount").unwrap_or(0);
            if count <= 0 {
                return Some(String::new());
            }
            let text: String = self.call(node, TEXT, "GetText", &(0i32, count.min(TEXT_MAX))).ok()?;
            return Some(if count > TEXT_MAX { format!("{text}…") } else { text });
        }
        None
    }
}

/// The accessibility bus's address, from its launcher on the session bus.
fn bus_address() -> Result<String, String> {
    let session = Connection::session().map_err(|e| format!("no session bus: {e}"))?;
    launcher_address(&session)
}

/// The same on session bus `address`: a window's app of another session
/// («Стол агента», [`super::session`]).
fn bus_address_on(address: &str) -> Result<String, String> {
    let session = zbus::blocking::connection::Builder::address(address)
        .and_then(|b| b.build())
        .map_err(|e| format!("no session bus at {address}: {e}"))?;
    launcher_address(&session)
}

fn launcher_address(session: &Connection) -> Result<String, String> {
    let reply = session
        .call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &())
        .map_err(|e| format!("no accessibility bus (org.a11y.Bus, at-spi2-core): {e}"))?;
    reply.body().deserialize::<String>().map_err(|e| e.to_string())
}

/// Why the accessibility bus could not be reached, with what to do when the
/// cause is known. A GUID mismatch (or a socket gone) means another bus took
/// the path `org.a11y.Bus` still names: a private session bus without its
/// own `XDG_RUNTIME_DIR` started a second launcher there (#679).
fn unreachable(address: &str, err: &str) -> String {
    let mut text = format!("cannot reach the accessibility bus at {address}: {err}");
    let taken = err.contains("GUID mismatch");
    if taken || (address.contains("/at-spi/") && err.contains("No such file")) {
        text.push_str(if taken {
            ". Another D-Bus daemon answers on the accessibility bus's socket"
        } else {
            ". The accessibility bus's socket is gone"
        });
        text.push_str(
            " — most likely a test or script with a private session bus but the session's XDG_RUNTIME_DIR \
             started its own at-spi-bus-launcher there. See who listens: `ss -xlp | grep at-spi`; stop that \
             process and restart the real bus: `systemctl --user restart at-spi-dbus-bus` (apps reconnect \
             when they restart).",
        );
    }
    text
}

/// The session's bus is broken in a way restarting its service mends: its
/// socket gone, or another daemon on it ([`unreachable()`]).
fn broken(why: &str) -> bool {
    why.contains("socket is gone") || why.contains("Another D-Bus daemon answers")
}

/// Real bounds: GTK puts an element that is not laid out at `i32::MIN`, 1×1.
fn placed(x: i32, y: i32, w: i32, h: i32) -> bool {
    x != i32::MIN && y != i32::MIN && w > 0 && h > 0
}

fn node((bus, path): (String, OwnedObjectPath)) -> Node {
    Node { bus: bus.into(), path }
}

impl AccessibleSource for Atspi {
    type Node = Node;

    fn apps(&self) -> Result<Vec<App<Node>>, String> {
        let root = Node { bus: REGISTRY.into(), path: OwnedObjectPath::try_from(ROOT).map_err(|e| e.to_string())? };
        let apps: Vec<(String, OwnedObjectPath)> = self.call(&root, ACCESSIBLE, "GetChildren", &())?;
        Ok(apps.into_iter().map(node).map(|root| App { pid: self.pid(&root.bus), root }).collect())
    }

    fn toolkit(&self, root: &Node) -> Option<String> {
        self.prop(root, APPLICATION, "ToolkitName")
    }

    fn act(&self, n: &Node, act: &Act) -> Result<String, String> {
        let ifaces: Vec<String> = self.call(n, ACCESSIBLE, "GetInterfaces", &())?;
        let has = |i: &str| ifaces.iter().any(|x| x == i);
        let lacks = |what: &str| Err(format!("the app gives it no {what}"));
        let done = |ok: bool, what: String| if ok { Ok(what.clone()) } else { Err(format!("the app refused {what}")) };
        match act {
            Act::Press => {
                if !has(ACTION) {
                    return lacks("action to do (AT-SPI Action)");
                }
                let actions: Vec<(String, String, String)> = self.call(n, ACTION, "GetActions", &())?;
                let names: Vec<String> = actions.into_iter().map(|(name, _, _)| name).collect();
                let Some(i) = pick_action(&names) else { return lacks("action to do") };
                let ok: bool = self.call(n, ACTION, "DoAction", &(i as i32,))?;
                done(ok, format!("its action «{}»", names[i]))
            }
            Act::Focus => {
                if !has(COMPONENT) {
                    return lacks("place to focus (AT-SPI Component)");
                }
                done(self.call(n, COMPONENT, "GrabFocus", &())?, "focus".into())
            }
            Act::SetText(text) => {
                if !has(EDITABLE_TEXT) {
                    return lacks("text to set (AT-SPI EditableText)");
                }
                done(self.call(n, EDITABLE_TEXT, "SetTextContents", &(text.as_str(),))?, "its text set".into())
            }
            Act::SetValue(v) => {
                if !has(VALUE) {
                    return lacks("value to set (AT-SPI Value)");
                }
                let value = zbus::zvariant::Value::from(*v);
                self.bus.call_method(Some(&*n.bus), n.path.as_str(), Some(PROPERTIES), "Set", &(VALUE, "CurrentValue", value)).map_err(|e| e.to_string())?;
                Ok(format!("its value set to {v}"))
            }
        }
    }

    fn element(&self, n: &Node) -> Result<Element<Node>, String> {
        // The first call tells whether the app answers at all. AccessKit
        // (NovaOS's own apps) answers only the role's number.
        let role: String = match self.call(n, ACCESSIBLE, "GetRoleName", &()) {
            Ok(role) => role,
            Err(_) => super::roles::name(self.call::<_, u32>(n, ACCESSIBLE, "GetRole", &())?).to_owned(),
        };
        let mut props: HashMap<String, OwnedValue> = self.call(n, PROPERTIES, "GetAll", &(ACCESSIBLE,)).unwrap_or_default();
        let mut text = |key: &str| props.remove(key).and_then(|v| String::try_from(v).ok()).unwrap_or_default();
        let (name, description) = (text("Name"), text("Description"));
        let states = self.call::<_, Vec<u32>>(n, ACCESSIBLE, "GetState", &()).map(|w| States::from_words(&w)).unwrap_or_default();
        let ifaces: Vec<String> = self.call(n, ACCESSIBLE, "GetInterfaces", &()).unwrap_or_default();
        let children: Vec<(String, OwnedObjectPath)> = self.call(n, ACCESSIBLE, "GetChildren", &()).unwrap_or_default();
        let bounds = if ifaces.iter().any(|i| i == COMPONENT) {
            self.call::<_, (i32, i32, i32, i32)>(n, COMPONENT, "GetExtents", &(COORD_WINDOW,)).ok().filter(|&(x, y, w, h)| placed(x, y, w, h)).map(|(x, y, w, h)| Rect::new(x as f64, y as f64, w as f64, h as f64))
        } else {
            None
        };
        let value = self.value(n, &role, states, &ifaces);
        Ok(Element { role, name, description, states, value, bounds, children: children.into_iter().map(node).collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unplaced_elements_have_no_bounds() {
        assert!(placed(0, 0, 10, 10));
        assert!(!placed(i32::MIN, i32::MIN, 1, 1));
        assert!(!placed(5, 5, 0, 10));
    }

    #[test]
    fn a_taken_socket_says_what_to_do() {
        let addr = "unix:path=/run/user/1000/at-spi/bus_0,guid=766eb68f";
        let guid = unreachable(addr, "D-Bus handshake failed: Server GUID mismatch: expected 766eb68f, got f7b4fef0");
        assert!(guid.contains("Another D-Bus daemon") && guid.contains("ss -xlp | grep at-spi") && guid.contains("at-spi-dbus-bus"), "{guid}");
        let gone = unreachable(addr, "I/O error: No such file or directory (os error 2)");
        assert!(broken(&gone), "restarting the service mends it");
        assert!(gone.contains("socket is gone") && gone.contains("at-spi-dbus-bus"), "{gone}");
        let other = unreachable(addr, "Connection refused");
        assert!(!other.contains("at-spi-dbus-bus") && !broken(&other), "{other}");
        assert!(broken(&guid));
    }

    /// Against the live session: `cargo test -p nova-mcp -- --ignored atspi`.
    #[test]
    #[ignore = "needs the session's accessibility bus"]
    fn atspi_lists_apps_and_reads_their_roots() {
        let a = Atspi::connect().expect("the accessibility bus");
        let apps = a.apps().expect("the registry answers");
        for app in &apps {
            let el = a.element(&app.root);
            println!("pid {:?}: {:?}", app.pid, el.as_ref().map(|e| (&e.role, &e.name, e.children.len())));
            if let Ok(el) = el {
                assert_eq!(el.role, "application");
            }
        }
    }
}
