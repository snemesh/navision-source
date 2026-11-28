// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Compositor-side text-input-v3: the shell acts as the input method.

use crate::state::NovaState;
use smithay::reexports::{
    wayland_protocols::wp::text_input::zv3::server::{
        zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
        zwp_text_input_v3::{self, ZwpTextInputV3},
    },
    wayland_server::{
        backend::ClientId, protocol::wl_surface::WlSurface, Client, DataInit, Dispatch, DisplayHandle,
        GlobalDispatch, New, Resource,
    },
};
use std::time::{Duration, Instant};

/// After our `done`, the window gets this long to answer with its own `commit`
/// before the next `done` goes out anyway.
pub const GATE_TIMEOUT: Duration = Duration::from_millis(150);

pub use nova_voice_shell::SendOutcome;

/// What `plan_send` decided: targets with the serial for their `done`.
#[derive(Debug)]
pub enum Plan<K> {
    To(Vec<(K, u32)>),
    GateClosed,
    Nobody,
}

#[derive(Debug, Default)]
pub struct FocusChange<K> {
    pub leave: Vec<K>,
    pub enter: Vec<K>,
}

/// One event to send to a text-input object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    CommitString(String),
    /// Text (None when empty), cursor begin and end in bytes.
    Preedit(Option<String>, i32, i32),
    Done(u32),
}

/// Events for one delivery: committed text (if any), the preedit with the
/// cursor at its end, then `done`.
pub fn requests(commit: &str, preedit: &str, serial: u32) -> Vec<Request> {
    let mut out = Vec::with_capacity(3);
    if !commit.is_empty() {
        out.push(Request::CommitString(commit.to_owned()));
    }
    if preedit.is_empty() {
        out.push(Request::Preedit(None, 0, 0));
    } else {
        let len = preedit.len() as i32;
        out.push(Request::Preedit(Some(preedit.to_owned()), len, len));
    }
    out.push(Request::Done(serial));
    out
}

/// State of one text-input object.
#[derive(Debug)]
pub struct Instance {
    /// Number of `commit` requests: the serial for our `done`.
    commits: u32,
    /// Last `enable`/`disable` since the previous commit.
    pending: Option<bool>,
    enabled: bool,
    /// What the field is for ([`Registry::set_content`]), as of the last
    /// commit and as asked since.
    content: Content,
    pending_content: Option<Content>,
    /// When our last `done` went out, and whether the client committed since.
    last_done: Option<Instant>,
    committed_since_done: bool,
}

impl Instance {
    fn new() -> Self {
        Self { commits: 0, pending: None, enabled: false, content: Content::default(), pending_content: None, last_done: None, committed_since_done: false }
    }

    #[cfg(test)]
    pub fn serial(&self) -> u32 {
        self.commits
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The window may take our next `done`.
    pub fn gate_open(&self, now: Instant) -> bool {
        match self.last_done {
            None => true,
            Some(t) => self.committed_since_done || now.saturating_duration_since(t) >= GATE_TIMEOUT,
        }
    }
}

/// Text-input objects of all clients and the keyboard-focused client.
pub struct Registry<K, C> {
    items: Vec<(K, C, Instance)>,
    focus: Option<C>,
}

impl<K: Clone + PartialEq, C: Clone + PartialEq> Registry<K, C> {
    pub fn new() -> Self {
        Self { items: Vec::new(), focus: None }
    }

    /// Adds an object; true when its client has focus and it must get `enter` now.
    pub fn create(&mut self, key: K, client: C) -> bool {
        let focused = self.focus.as_ref() == Some(&client);
        self.items.push((key, client, Instance::new()));
        focused
    }

    pub fn destroy(&mut self, key: &K) {
        self.items.retain(|(k, _, _)| k != key);
    }

    fn get_mut(&mut self, key: &K) -> Option<(&C, &mut Instance)> {
        self.items.iter_mut().find(|(k, _, _)| k == key).map(|(_, c, i)| (&*c, i))
    }

    pub fn enable(&mut self, key: &K) -> bool {
        // Enabling resets the content type (the protocol says so).
        if let Some((_, inst)) = self.get_mut(key) {
            inst.pending_content = Some(Content::default());
        }
        self.set_pending(key, true)
    }

    /// The field's content type, applied on the next commit ([`content`]).
    pub fn set_content(&mut self, key: &K, content: Content) {
        if let Some((_, inst)) = self.get_mut(key) {
            inst.pending_content = Some(content);
        }
    }

    pub fn disable(&mut self, key: &K) -> bool {
        self.set_pending(key, false)
    }

    fn set_pending(&mut self, key: &K, on: bool) -> bool {
        match self.get_mut(key) {
            Some((_, inst)) => {
                inst.pending = Some(on);
                true
            }
            None => {
                tracing::warn!(enable = on, "text-input request for an unknown object");
                false
            }
        }
    }

    /// Counts the commit and applies a pending enable/disable. Enabling only
    /// takes effect for the focused client (the protocol allows it after `enter`).
    pub fn commit(&mut self, key: &K) -> Option<u32> {
        let focus = self.focus.clone();
        let Some((client, inst)) = self.get_mut(key) else {
            tracing::warn!("text-input commit for an unknown object");
            return None;
        };
        inst.commits = inst.commits.wrapping_add(1);
        if inst.last_done.is_some() {
            inst.committed_since_done = true;
        }
        if let Some(on) = inst.pending.take() {
            inst.enabled = on && focus.as_ref() == Some(client);
        }
        if let Some(content) = inst.pending_content.take() {
            inst.content = content;
        }
        Some(inst.commits)
    }

    pub fn instance(&self, key: &K) -> Option<&Instance> {
        self.items.iter().find(|(k, _, _)| k == key).map(|(_, _, i)| i)
    }

    /// Moves keyboard focus: objects of the old client leave (and are
    /// disabled), objects of the new one enter. Same client: no change.
    pub fn focus_changed(&mut self, client: Option<C>) -> FocusChange<K> {
        let mut change = FocusChange { leave: Vec::new(), enter: Vec::new() };
        if client == self.focus {
            return change;
        }
        for (k, c, inst) in &mut self.items {
            if self.focus.as_ref() == Some(c) {
                inst.enabled = false;
                inst.pending = None;
                change.leave.push(k.clone());
            } else if client.as_ref() == Some(c) {
                change.enter.push(k.clone());
            }
        }
        self.focus = client;
        change
    }

    pub fn enabled_for(&self, client: &C) -> bool {
        self.focus.as_ref() == Some(client) && self.items.iter().any(|(_, c, i)| c == client && i.enabled)
    }

    /// The focused `client` has an enabled field that is not for words.
    pub fn wordless_for(&self, client: &C) -> bool {
        self.focus.as_ref() == Some(client) && self.items.iter().any(|(_, c, i)| c == client && i.enabled && i.content.wordless)
    }

    /// The focused `client` has an enabled field that is a terminal (a
    /// terminal drawn inside an app: Помощник's «Терминал»).
    pub fn terminal_for(&self, client: &C) -> bool {
        self.focus.as_ref() == Some(client) && self.items.iter().any(|(_, c, i)| c == client && i.enabled && i.content.terminal)
    }

    /// Picks the enabled objects of the focused `client`. All their gates must
    /// be open; the gates of the returned targets close until the next commit.
    pub fn plan_send(&mut self, client: &C, now: Instant) -> Plan<K> {
        if self.focus.as_ref() != Some(client) {
            return Plan::Nobody;
        }
        let mut targets = self.items.iter_mut().filter(|(_, c, i)| c == client && i.enabled).peekable();
        if targets.peek().is_none() {
            return Plan::Nobody;
        }
        let targets: Vec<_> = targets.collect();
        if targets.iter().any(|(_, _, i)| !i.gate_open(now)) {
            return Plan::GateClosed;
        }
        Plan::To(
            targets
                .into_iter()
                .map(|(k, _, inst)| {
                    inst.last_done = Some(now);
                    inst.committed_since_done = false;
                    tracing::debug!(serial = inst.commits, "text-input done planned");
                    (k.clone(), inst.commits)
                })
                .collect(),
        )
    }
}

/// The compositor's text-input-v3 side: it plays the input method itself.
pub struct TextInputState {
    registry: Registry<ZwpTextInputV3, ClientId>,
    /// Surface that holds keyboard focus (the one `enter` named).
    focus: Option<WlSurface>,
}

impl TextInputState {
    /// Announces `zwp_text_input_manager_v3` version 1.
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<NovaState, ZwpTextInputManagerV3, _>(1, ());
        Self { registry: Registry::new(), focus: None }
    }

    /// Keyboard focus moved (also to None). Sends `leave` to the old surface's
    /// objects and `enter` to the new one's. Repeated calls are no-ops.
    pub fn focus_changed(&mut self, surface: Option<&WlSurface>) {
        if self.focus.as_ref() == surface {
            return;
        }
        let old = self.focus.take();
        let left = self.registry.focus_changed(None);
        if let Some(old) = old.as_ref().filter(|s| s.is_alive()) {
            for ti in &left.leave {
                ti.leave(old);
            }
        }
        let client = surface.and_then(|s| s.client()).map(|c| c.id());
        let entered = self.registry.focus_changed(client);
        if let Some(s) = surface {
            for ti in &entered.enter {
                ti.enter(s);
            }
        }
        if !left.leave.is_empty() || !entered.enter.is_empty() {
            tracing::debug!(leave = left.leave.len(), enter = entered.enter.len(), "text-input focus moved");
        }
        self.focus = surface.cloned();
    }

    /// The surface's client has an enabled text field under keyboard focus.
    pub fn enabled_on(&self, surface: &WlSurface) -> bool {
        surface.client().is_some_and(|c| self.registry.enabled_for(&c.id()))
    }

    /// The surface's client has a terminal under keyboard focus ([`Content::terminal`]).
    pub fn terminal_on(&self, surface: &WlSurface) -> bool {
        surface.client().is_some_and(|c| self.registry.terminal_for(&c.id()))
    }

    /// The field under keyboard focus is a password, a PIN, an address or
    /// the like ([`wordless`]).
    pub fn wordless_on(&self, surface: &WlSurface) -> bool {
        surface.client().is_some_and(|c| self.registry.wordless_for(&c.id()))
    }

    /// Delivers committed text and the preedit to the enabled objects of the
    /// focused `client`, through the per-window gate.
    pub fn send(&mut self, client: &ClientId, commit: &str, preedit: &str, now: Instant) -> SendOutcome {
        let targets = match self.registry.plan_send(client, now) {
            Plan::To(t) => t,
            Plan::GateClosed => return SendOutcome::GateClosed,
            Plan::Nobody => return SendOutcome::Nobody,
        };
        for (ti, serial) in targets {
            for req in requests(commit, preedit, serial) {
                match req {
                    Request::CommitString(s) => ti.commit_string(Some(s)),
                    Request::Preedit(s, begin, end) => ti.preedit_string(s, begin, end),
                    Request::Done(serial) => ti.done(serial),
                }
            }
            tracing::debug!(serial, commit_bytes = commit.len(), preedit_bytes = preedit.len(), "text-input sent");
        }
        SendOutcome::Sent
    }
}

/// What a field is for, as far as the compositor cares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Content {
    /// Not words ([`wordless`]): the layout switcher keeps away
    /// (`crate::keyboard::autolayout`).
    pub wordless: bool,
    /// A terminal (purpose `terminal`): ⌘ keys reach it as a terminal's
    /// (`crate::keyboard::mackeys`), Ctrl keeps its terminal meaning.
    pub terminal: bool,
}

fn content(hint: Option<zwp_text_input_v3::ContentHint>, purpose: Option<zwp_text_input_v3::ContentPurpose>) -> Content {
    Content { wordless: wordless(hint, purpose), terminal: purpose == Some(zwp_text_input_v3::ContentPurpose::Terminal) }
}

/// A field whose text is not words: a secret (password, PIN, hidden or
/// sensitive text), a person's name, Latin only, or something with a
/// syntax of its own (an address, a number, a date). A terminal is for words: chats with agents are typed
/// there. Unknown values count as words.
fn wordless(hint: Option<zwp_text_input_v3::ContentHint>, purpose: Option<zwp_text_input_v3::ContentPurpose>) -> bool {
    use zwp_text_input_v3::{ContentHint as H, ContentPurpose as P};
    let secret = hint.is_some_and(|h| h.intersects(H::HiddenText | H::SensitiveData | H::Latin));
    secret
        || matches!(
            purpose,
            Some(P::Password | P::Pin | P::Name | P::Digits | P::Number | P::Phone | P::Url | P::Email | P::Date | P::Time | P::Datetime)
        )
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for NovaState {
    fn bind(
        _state: &mut Self,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<ZwpTextInputManagerV3>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for NovaState {
    fn request(
        state: &mut Self,
        client: &Client,
        _resource: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        _data: &(),
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        // Destroy: nothing to clean up for the manager.
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = request {
            let ti = data_init.init(id, ());
            let ts = state.protocols.text_input_mut();
            if ts.registry.create(ti.clone(), client.id()) {
                if let Some(s) = ts.focus.as_ref() {
                    ti.enter(s);
                }
            }
            tracing::debug!(client = ?client.id(), "text-input created");
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for NovaState {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let reg = &mut state.protocols.text_input_mut().registry;
        // Clients enable and disable their text field on every focus
        // change, so all of this is debug: at info it floods the log.
        match request {
            zwp_text_input_v3::Request::Enable => {
                if reg.enable(resource) {
                    tracing::debug!(client = ?client.id(), "text-input enable");
                }
            }
            zwp_text_input_v3::Request::Disable => {
                if reg.disable(resource) {
                    tracing::debug!(client = ?client.id(), "text-input disable");
                }
            }
            zwp_text_input_v3::Request::Commit => {
                let was = reg.instance(resource).map(|i| i.enabled());
                if let Some(serial) = reg.commit(resource) {
                    let now = reg.instance(resource).map(|i| i.enabled());
                    if was != now {
                        tracing::debug!(client = ?client.id(), serial, enabled = ?now, "text-input commit");
                    } else {
                        tracing::debug!(client = ?client.id(), serial, "text-input commit");
                    }
                }
            }
            zwp_text_input_v3::Request::SetContentType { hint, purpose } => {
                let (hint, purpose) = (hint.into_result().ok(), purpose.into_result().ok());
                reg.set_content(resource, content(hint, purpose));
            }
            // Surrounding text and cursor rectangle are not used.
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, client: ClientId, resource: &ZwpTextInputV3, _data: &()) {
        state.protocols.text_input_mut().registry.destroy(resource);
        tracing::debug!(?client, "text-input destroyed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const A: u32 = 1; // client A
    const B: u32 = 2; // client B

    fn ms(t0: Instant, n: u64) -> Instant {
        t0 + Duration::from_millis(n)
    }

    #[test]
    fn content_type_marks_wordless_fields_until_reenabled() {
        let mut r = focused_enabled();
        assert!(!r.wordless_for(&A));
        r.set_content(&10, Content { wordless: true, terminal: false });
        assert!(!r.wordless_for(&A), "double-buffered");
        r.commit(&10);
        assert!(r.wordless_for(&A));
        assert!(!r.wordless_for(&B));
        r.enable(&10);
        r.commit(&10);
        assert!(!r.wordless_for(&A), "enable resets the content type");
        use zwp_text_input_v3::{ContentHint as H, ContentPurpose as P};
        assert!(wordless(Some(H::SensitiveData), Some(P::Normal)));
        assert!(wordless(None, Some(P::Password)));
        assert!(!wordless(Some(H::Spellcheck), Some(P::Normal)));
        assert!(!wordless(None, None));
    }

    #[test]
    fn a_terminal_field_is_known_until_reenabled() {
        let mut r = focused_enabled();
        use zwp_text_input_v3::ContentPurpose as P;
        r.set_content(&10, content(None, Some(P::Terminal)));
        r.commit(&10);
        assert!(r.terminal_for(&A) && !r.wordless_for(&A), "a terminal is for words: agents are typed to there");
        assert!(!r.terminal_for(&B));
        r.disable(&10);
        r.commit(&10);
        assert!(!r.terminal_for(&A), "a disabled field is no terminal");
        r.enable(&10);
        r.commit(&10);
        assert!(!r.terminal_for(&A), "enable resets the content type");
    }

    /// Registry with client A focused and one enabled object `10` of client A.
    fn focused_enabled() -> Registry<u32, u32> {
        let mut r = Registry::new();
        r.focus_changed(Some(A));
        r.create(10, A);
        assert!(r.enable(&10));
        r.commit(&10);
        assert!(r.instance(&10).unwrap().enabled());
        r
    }

    fn targets(plan: Plan<u32>) -> Vec<(u32, u32)> {
        match plan {
            Plan::To(t) => t,
            Plan::GateClosed => panic!("expected targets, gate closed"),
            Plan::Nobody => panic!("expected targets, nobody"),
        }
    }

    #[test]
    fn serial_counts_every_commit() {
        let mut r: Registry<u32, u32> = Registry::new();
        r.focus_changed(Some(B));
        // Object of a client without focus: commits still count.
        r.create(10, A);
        assert_eq!(r.instance(&10).unwrap().serial(), 0);
        assert_eq!(r.commit(&10), Some(1));
        assert_eq!(r.commit(&10), Some(2)); // commit without any change
        r.focus_changed(Some(A));
        assert!(r.enable(&10));
        assert_eq!(r.commit(&10), Some(3));
        assert!(r.disable(&10));
        assert_eq!(r.commit(&10), Some(4));
        assert_eq!(r.commit(&10), Some(5)); // after disable
        // foot pattern on leave: disable + commit after focus moved away
        r.focus_changed(Some(B));
        r.disable(&10);
        assert_eq!(r.commit(&10), Some(6));
        assert_eq!(r.instance(&10).unwrap().serial(), 6);
    }

    #[test]
    fn done_carries_serial_at_send_time() {
        let t0 = Instant::now();
        let mut r = focused_enabled(); // serial 1
        assert_eq!(targets(r.plan_send(&A, t0)), vec![(10, 1)]);
        r.commit(&10); // client reacts to our done
        assert_eq!(targets(r.plan_send(&A, ms(t0, 1))), vec![(10, 2)]);
    }

    #[test]
    fn enable_applies_only_on_commit() {
        let mut r: Registry<u32, u32> = Registry::new();
        r.focus_changed(Some(A));
        r.create(10, A);
        assert!(r.enable(&10));
        assert!(!r.instance(&10).unwrap().enabled());
        assert!(!r.enabled_for(&A));
        r.commit(&10);
        assert!(r.instance(&10).unwrap().enabled());
        assert!(r.enabled_for(&A));
    }

    #[test]
    fn disable_applies_on_commit() {
        let mut r = focused_enabled();
        assert!(r.disable(&10));
        assert!(r.instance(&10).unwrap().enabled(), "disable without commit must not apply");
        r.commit(&10);
        assert!(!r.instance(&10).unwrap().enabled());
        assert!(!r.enabled_for(&A));
    }

    #[test]
    fn last_request_before_commit_wins() {
        let mut r: Registry<u32, u32> = Registry::new();
        r.focus_changed(Some(A));
        r.create(10, A);
        r.enable(&10);
        r.disable(&10);
        r.commit(&10);
        assert!(!r.instance(&10).unwrap().enabled());
        r.disable(&10);
        r.enable(&10);
        r.commit(&10);
        assert!(r.instance(&10).unwrap().enabled());
    }

    #[test]
    fn leave_resets_enabled() {
        let mut r = focused_enabled();
        let change = r.focus_changed(Some(B));
        assert_eq!(change.leave, vec![10]);
        assert!(!r.instance(&10).unwrap().enabled());
        assert!(!r.enabled_for(&A));
    }

    #[test]
    fn focus_change_leaves_old_client_and_enters_new() {
        let mut r: Registry<u32, u32> = Registry::new();
        r.create(10, A);
        r.create(11, A);
        r.create(20, B);
        let c = r.focus_changed(Some(A));
        assert!(c.leave.is_empty());
        assert_eq!(c.enter, vec![10, 11]);
        let c = r.focus_changed(Some(B));
        assert_eq!(c.leave, vec![10, 11]);
        assert_eq!(c.enter, vec![20]);
    }

    #[test]
    fn focus_to_none_leaves_everyone() {
        let mut r = focused_enabled();
        r.create(11, A);
        let c = r.focus_changed(None);
        assert_eq!(c.leave, vec![10, 11]);
        assert!(c.enter.is_empty());
        assert!(!r.instance(&10).unwrap().enabled());
        assert!(matches!(r.plan_send(&A, Instant::now()), Plan::Nobody));
    }

    #[test]
    fn new_instance_of_focused_client_enters_immediately() {
        let mut r: Registry<u32, u32> = Registry::new();
        r.focus_changed(Some(A));
        assert!(r.create(10, A));
        assert!(!r.create(20, B));
        let mut none: Registry<u32, u32> = Registry::new();
        assert!(!none.create(10, A));
    }

    #[test]
    fn send_picks_only_enabled_instances_of_focused_client() {
        let t0 = Instant::now();
        let mut r: Registry<u32, u32> = Registry::new();
        r.focus_changed(Some(A));
        r.create(10, A); // enabled
        r.create(11, A); // never enabled
        r.create(20, B); // enabled, but other client
        r.enable(&10);
        r.commit(&10);
        r.enable(&20);
        r.commit(&20);
        assert_eq!(targets(r.plan_send(&A, t0)), vec![(10, 1)]);

        // No enabled object for the client: nobody.
        let mut n: Registry<u32, u32> = Registry::new();
        n.focus_changed(Some(A));
        n.create(11, A);
        assert!(matches!(n.plan_send(&A, t0), Plan::Nobody));
        assert!(matches!(n.plan_send(&B, t0), Plan::Nobody));
    }

    #[test]
    fn destroyed_instance_is_never_a_target() {
        let mut r = focused_enabled();
        r.destroy(&10);
        assert!(r.instance(&10).is_none());
        assert!(!r.enabled_for(&A));
        assert!(matches!(r.plan_send(&A, Instant::now()), Plan::Nobody));
    }

    #[test]
    fn gate_blocks_second_done_until_client_commit() {
        let t0 = Instant::now();
        let mut r = focused_enabled();
        r.commit(&10); // a client commit BEFORE our done must not count
        targets(r.plan_send(&A, t0));
        assert!(!r.instance(&10).unwrap().gate_open(ms(t0, 1)));
        assert!(matches!(r.plan_send(&A, ms(t0, 1)), Plan::GateClosed));
        r.commit(&10);
        assert!(r.instance(&10).unwrap().gate_open(ms(t0, 2)));
        targets(r.plan_send(&A, ms(t0, 2)));
        // second cycle: closed again
        assert!(matches!(r.plan_send(&A, ms(t0, 3)), Plan::GateClosed));
        r.commit(&10);
        targets(r.plan_send(&A, ms(t0, 4)));
    }

    #[test]
    fn gate_opens_after_150ms_without_commit() {
        assert_eq!(GATE_TIMEOUT, Duration::from_millis(150));
        let t0 = Instant::now();
        let mut r = focused_enabled();
        targets(r.plan_send(&A, t0));
        assert!(!r.instance(&10).unwrap().gate_open(ms(t0, 149)));
        assert!(matches!(r.plan_send(&A, ms(t0, 149)), Plan::GateClosed));
        assert!(r.instance(&10).unwrap().gate_open(ms(t0, 150)));
        targets(r.plan_send(&A, ms(t0, 150)));
        // the timeout restarts from the latest done
        assert!(matches!(r.plan_send(&A, ms(t0, 299)), Plan::GateClosed));
        targets(r.plan_send(&A, ms(t0, 300)));
    }

    #[test]
    fn gates_are_per_window() {
        let t0 = Instant::now();
        let mut r: Registry<u32, u32> = Registry::new();
        r.create(10, A);
        r.create(20, B);
        r.focus_changed(Some(A));
        r.enable(&10);
        r.commit(&10);
        targets(r.plan_send(&A, t0)); // A's gate closed
        // B's commit does not open A
        r.commit(&20);
        assert!(!r.instance(&10).unwrap().gate_open(ms(t0, 1)));
        assert!(matches!(r.plan_send(&A, ms(t0, 1)), Plan::GateClosed));
        // A's closed gate does not block B
        r.focus_changed(Some(B));
        r.enable(&20);
        r.commit(&20);
        assert!(r.instance(&20).unwrap().gate_open(ms(t0, 2)));
        targets(r.plan_send(&B, ms(t0, 2)));
    }

    #[test]
    fn requests_skip_empty_commit_and_place_cursor_at_end() {
        // "привет" is 6 chars, 12 bytes: cursor in bytes.
        assert_eq!(
            requests("Да ", "привет", 7),
            vec![
                Request::CommitString("Да ".into()),
                Request::Preedit(Some("привет".into()), 12, 12),
                Request::Done(7),
            ]
        );
        assert_eq!(requests("", "", 3), vec![Request::Preedit(None, 0, 0), Request::Done(3)]);
        assert_eq!(
            requests("", "ab", 1),
            vec![Request::Preedit(Some("ab".into()), 2, 2), Request::Done(1)]
        );
    }

    #[test]
    fn send_outcome_has_three_cases() {
        let all = [SendOutcome::Sent, SendOutcome::GateClosed, SendOutcome::Nobody];
        assert_eq!(all.len(), 3);
        assert_ne!(SendOutcome::Sent, SendOutcome::GateClosed);
        assert_ne!(SendOutcome::GateClosed, SendOutcome::Nobody);
    }

    #[derive(Clone)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn capture_logs(f: impl FnOnce()) -> String {
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let out = buf.clone();
        let sub = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer(move || out.clone())
            .finish();
        tracing::subscriber::with_default(sub, || {
            // Other test threads may have cached "no interest" for these callsites.
            tracing::callsite::rebuild_interest_cache();
            f()
        });
        let bytes = buf.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn unknown_object_is_reported_and_warned() {
        let logs = capture_logs(|| {
            let mut r: Registry<u32, u32> = Registry::new();
            assert_eq!(r.commit(&99), None);
            assert!(!r.enable(&99));
            assert!(!r.disable(&99));
        });
        assert!(logs.contains("WARN"), "expected a warn for unknown object, got: {logs}");
    }

    #[test]
    fn logs_never_contain_text() {
        let logs = capture_logs(|| {
            let t0 = Instant::now();
            let mut r = focused_enabled();
            targets(r.plan_send(&A, t0));
            let _ = requests("секретный текст", "черновик", 2);
        });
        assert!(!logs.contains("секретный"));
        assert!(!logs.contains("черновик"));
    }
}
