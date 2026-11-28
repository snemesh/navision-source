// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The prompter on the session bus: `org.gnome.keyring.SystemPrompter` at
//! `/org/gnome/keyring/Prompter`, the calls gnome-keyring makes turned into
//! [`Prompter`] steps, and the steps' answers sent back to the caller's
//! callback object (`org.gnome.keyring.internal.Prompter.Callback`), never
//! starting anything (`NO_AUTO_START`, as gcr does). The dialog is a
//! [`Dialog`]; its answers come back through [`Service::answer`] and
//! [`Service::dismiss`] from whatever thread it runs on.
//!
//! The name is taken with `ReplaceExisting | DoNotQueue` and without
//! `AllowReplacement`: a `gcr-prompter` that D-Bus starts later cannot
//! take it from us in the middle of a prompt (gnome-keyring#176; GNOME
//! Shell allows replacement and loses that race).

use super::{Callback, Changes, Out, Prompter, Props, Refused, Reply};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};
use zbus::{
    blocking::{fdo::DBusProxy, Connection},
    fdo,
    message::{Flags, Header, Message},
    object_server::ResponseDispatchNotifier,
    zvariant::{ObjectPath, OwnedValue, Value},
};
use zeroize::Zeroizing;

pub const NAME: &str = "org.gnome.keyring.SystemPrompter";
pub const PATH: &str = "/org/gnome/keyring/Prompter";
const CALLBACK: &str = "org.gnome.keyring.internal.Prompter.Callback";

/// The dialog, as the prompter drives it. Every call returns at once.
pub trait Dialog: Send {
    fn show(&mut self, id: u64, props: &Props);
    fn retry(&mut self, id: u64, message: &str);
    fn close(&mut self, id: u64);
}

struct Shared {
    prompter: Prompter,
    dialog: Box<dyn Dialog>,
    /// Callers whose leaving the bus is watched.
    watched: HashSet<String>,
}

/// Whether anything is asked: the process stays while it is.
#[derive(Default)]
struct Life {
    busy: Mutex<bool>,
    changed: Condvar,
}

/// The prompter's state and its connection, shared by the bus object, the
/// dialog's thread and the watchers of callers.
#[derive(Clone)]
pub struct Service {
    shared: Arc<Mutex<Shared>>,
    life: Arc<Life>,
    conn: Connection,
}

/// Why the prompter could not start.
#[derive(Debug)]
pub enum StartError {
    Bus(zbus::Error),
    /// Another prompter holds the name and does not give it up.
    Taken,
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Bus(e) => write!(f, "session bus: {e}"),
            StartError::Taken => write!(f, "another prompter owns {NAME} and does not give it up"),
        }
    }
}

impl Service {
    /// Serves the prompter object on `conn` and takes the name.
    pub fn start(conn: Connection, dialog: Box<dyn Dialog>) -> Result<Self, StartError> {
        let shared = Arc::new(Mutex::new(Shared { prompter: Prompter::default(), dialog, watched: HashSet::new() }));
        let service = Self { shared, life: Arc::default(), conn: conn.clone() };
        conn.object_server().at(PATH, Object(service.clone())).map_err(StartError::Bus)?;
        let flags = fdo::RequestNameFlags::ReplaceExisting | fdo::RequestNameFlags::DoNotQueue;
        match conn.request_name_with_flags(NAME, flags) {
            Ok(fdo::RequestNameReply::PrimaryOwner | fdo::RequestNameReply::AlreadyOwner) => Ok(service),
            Ok(_) | Err(zbus::Error::NameTaken) => Err(StartError::Taken),
            Err(e) => Err(StartError::Bus(e)),
        }
    }

    /// The user typed `secret` in dialog `id`.
    pub fn answer(&self, id: u64, secret: Zeroizing<String>) {
        let msgs = self.step(|p| Ok(p.answer(id, secret)));
        self.send_blocking(msgs);
    }

    /// The user cancelled dialog `id`, or it could not be shown.
    pub fn dismiss(&self, id: u64) {
        let msgs = self.step(|p| Ok(p.dismiss(id)));
        self.send_blocking(msgs);
    }

    /// Sleeps while prompts go on; returns once nothing has been asked for
    /// `idle` on end. Then gives the name back, so the next prompt starts
    /// a new prompter, and returns `true` if the process may go — `false`
    /// when a prompt slipped in before the name was released (it is served
    /// to its end, and the wait begins again).
    pub fn wait_idle(&self, idle: Duration) -> bool {
        let mut busy = self.life.busy.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            while *busy {
                busy = self.life.changed.wait(busy).unwrap_or_else(|e| e.into_inner());
            }
            // `idle` is the caller's: how long the process stays with nothing
            // asked (nova-keyring-prompter's IDLE says why). A prompt that
            // comes meanwhile ends the wait; nothing is cut off by it.
            let (b, timeout) = self.life.changed.wait_timeout_while(busy, idle, |b| !*b).unwrap_or_else(|e| e.into_inner());
            busy = b;
            if timeout.timed_out() {
                break;
            }
        }
        drop(busy);
        if let Err(e) = self.conn.release_name(NAME) {
            tracing::warn!(%e, "keyring prompter: could not give the name back");
        }
        let idle_now = self.lock().prompter.idle();
        idle_now
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `f` on the prompter, shows what it asks of the dialog, and
    /// returns the messages for callers.
    fn step(&self, f: impl FnOnce(&mut Prompter) -> std::io::Result<Vec<Out>>) -> Vec<Message> {
        let mut s = self.lock();
        let outs = match f(&mut s.prompter) {
            Ok(outs) => outs,
            Err(e) => {
                tracing::warn!(%e, "keyring prompter: no randomness for the exchange");
                Vec::new()
            }
        };
        let mut msgs = Vec::new();
        for out in outs {
            match out {
                Out::Show { id, props } => s.dialog.show(id, &props),
                Out::Retry { id, message } => s.dialog.retry(id, &message),
                Out::Close { id } => s.dialog.close(id),
                Out::Ready { to, reply, exchange } => {
                    let mut props: HashMap<&str, Value> = HashMap::new();
                    if let Reply::Yes { strength } = reply {
                        // gcr wraps each property's value in one more variant.
                        props.insert("password-strength", Value::Value(Box::new(Value::I32(strength))));
                    }
                    msgs.extend(callback(&to, "PromptReady", &(reply.word(), props, exchange.as_str())));
                }
                Out::Done { to } => msgs.extend(callback(&to, "PromptDone", &())),
            }
        }
        let busy = !s.prompter.idle();
        drop(s);
        *self.life.busy.lock().unwrap_or_else(|e| e.into_inner()) = busy;
        self.life.changed.notify_all();
        msgs
    }

    fn send_blocking(&self, msgs: Vec<Message>) {
        for m in msgs {
            if let Err(e) = self.conn.send(&m) {
                tracing::warn!(%e, "keyring prompter: the caller did not get the answer");
            }
        }
    }

    /// Ends `name`'s prompts when it leaves the bus: a thread that sleeps on
    /// the bus's word about that one name, and ends with it.
    fn watch(&self, name: &str) {
        if !self.lock().watched.insert(name.to_owned()) {
            return;
        }
        let (me, name) = (self.clone(), name.to_owned());
        // Subscribed on the thread: a blocking call made from a method of the
        // bus object would wait on the executor that runs that method.
        let spawned = std::thread::Builder::new().name("prompter-watch".into()).spawn(move || {
            let changes = DBusProxy::new(&me.conn).and_then(|bus| bus.receive_name_owner_changed_with_args(&[(0, name.as_str())]));
            let changes = match changes {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(%e, %name, "keyring prompter: cannot watch the caller");
                    me.lock().watched.remove(&name);
                    return;
                }
            };
            // Gone before the subscription took: no signal will come.
            let present = DBusProxy::new(&me.conn).ok().and_then(|bus| bus.name_has_owner(name.as_str().try_into().ok()?).ok()).unwrap_or(true);
            for signal in changes.take_while(|_| present) {
                let gone = signal.args().is_ok_and(|a| a.new_owner().is_none());
                if gone {
                    break;
                }
            }
            me.lock().watched.remove(&name);
            let msgs = me.step(|p| p.vanished(&name));
            me.send_blocking(msgs);
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "keyring prompter: no thread to watch the caller");
        }
    }
}

/// `method` on caller `to`'s callback object, its reply not awaited and
/// nothing started for it.
fn callback<B>(to: &Callback, method: &str, body: &B) -> Option<Message>
where
    B: serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    let built = Message::method_call(to.path.as_str(), method)
        .and_then(|b| b.destination(to.name.as_str()))
        .and_then(|b| b.interface(CALLBACK))
        .and_then(|b| b.with_flags(Flags::NoAutoStart))
        .and_then(|b| b.with_flags(Flags::NoReplyExpected))
        .and_then(|b| b.build(body));
    built.inspect_err(|e| tracing::warn!(%e, method, "keyring prompter: cannot build the callback")).ok()
}

/// The object gnome-keyring calls.
struct Object(Service);

impl Object {
    fn caller(hdr: &Header<'_>, path: &ObjectPath<'_>) -> fdo::Result<Callback> {
        let name = hdr.sender().ok_or_else(|| fdo::Error::Failed("no sender".into()))?;
        Ok(Callback { name: name.to_string(), path: path.to_string() })
    }

    /// The reply to the method first, then `msgs`: gcr's caller takes a
    /// `PromptReady` only after its `BeginPrompting` returned (otherwise
    /// `prompt_method_ready: assertion 'pending'` and the prompt hangs).
    fn after_reply(conn: &zbus::Connection, msgs: Vec<Message>) -> ResponseDispatchNotifier<()> {
        let (reply, sent) = ResponseDispatchNotifier::new(());
        if !msgs.is_empty() {
            let c = conn.clone();
            conn.executor()
                .spawn(
                    async move {
                        sent.await;
                        for m in msgs {
                            if let Err(e) = c.send(&m).await {
                                tracing::warn!(%e, "keyring prompter: the caller did not get the answer");
                            }
                        }
                    },
                    "prompter-answer",
                )
                .detach();
        }
        reply
    }
}

#[zbus::interface(name = "org.gnome.keyring.internal.Prompter")]
impl Object {
    async fn begin_prompting(&self, callback: ObjectPath<'_>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> fdo::Result<ResponseDispatchNotifier<()>> {
        let to = Self::caller(&hdr, &callback)?;
        tracing::info!(caller = %to.name, "keyring prompter: a prompt begins");
        self.0.watch(&to.name);
        let msgs = self.0.step(|p| p.begin(to));
        Ok(Self::after_reply(conn, msgs))
    }

    async fn perform_prompt(
        &self,
        callback: ObjectPath<'_>,
        r#type: String,
        properties: HashMap<String, OwnedValue>,
        exchange: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<ResponseDispatchNotifier<()>> {
        let from = Self::caller(&hdr, &callback)?;
        let mut refused = None;
        let msgs = self.0.step(|p| match p.perform(&from, &r#type, Changes::from_bus(&properties), &exchange) {
            Ok(outs) => Ok(outs),
            Err(r) => {
                refused = Some(r);
                Ok(Vec::new())
            }
        });
        if let Some(r) = refused {
            return Err(match r {
                Refused::BadExchange | Refused::BadType => fdo::Error::InvalidArgs(r.text().into()),
                Refused::NotBegun | Refused::Busy => fdo::Error::Failed(r.text().into()),
            });
        }
        Ok(Self::after_reply(conn, msgs))
    }

    async fn stop_prompting(&self, callback: ObjectPath<'_>, #[zbus(header)] hdr: Header<'_>, #[zbus(connection)] conn: &zbus::Connection) -> fdo::Result<ResponseDispatchNotifier<()>> {
        let from = Self::caller(&hdr, &callback)?;
        let msgs = self.0.step(|p| p.stop(&from));
        Ok(Self::after_reply(conn, msgs))
    }
}
