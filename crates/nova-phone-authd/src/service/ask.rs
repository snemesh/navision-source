// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The person's answer about one object: polkit is asked about [`bus::ACTION`] for the caller, by its name on the
//! bus, with the whole question in the details — built here from the object the authority will sign, never from the
//! caller's words. The action is `auth_admin` and never kept (`session/eu.novaos.phone.policy`), so every pairing
//! opens NovaOS's protected window (`nova-polkit-agent`, decoder `nova_polkit::phone`), which refuses a question with
//! any field missing. A question may be taken back while its window is open ([`Ask::cancel`]).
use nova_phone_authd::Pending;
use nova_phone_feed::bus;
use std::collections::{BTreeMap, HashMap};
use zbus::{blocking::Connection, zvariant::Value};

/// The keys of the question's details, shared with the decoder of NovaOS's polkit agent.
mod detail {
    pub use nova_phone_feed::bus::question::*;
    /// polkit hands an agent only the message: the details are packed into it, as `nova-rootd` does.
    pub const PACKED: &str = "nova.details";
    pub const MESSAGE: &str = "polkit.message";
}

/// Asks the person. `Ok(false)`: they said no; `Err`: nobody could be asked (the caller treats it as «no»).
pub trait Ask: Send + Sync + 'static {
    fn ask(&self, sender: &str, details: &BTreeMap<&'static str, String>, cancel_id: &str) -> Result<bool, String>;
    fn cancel(&self, cancel_id: &str);
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
fn word(yes: bool) -> String { if yes { "yes" } else { "no" }.to_owned() }

/// Packs the details and points polkit's message at them.
fn packed(mut details: BTreeMap<&'static str, String>) -> BTreeMap<&'static str, String> {
    let json = serde_json::to_string(&details).unwrap_or_default();
    details.insert(detail::PACKED, json);
    details.insert(detail::MESSAGE, format!("{}$({})", detail::MESSAGE_PREFIX, detail::PACKED));
    details
}

/// The question about a pairing: everything the window shows, from the object the answer must name.
pub fn pairing(pending: &Pending) -> BTreeMap<&'static str, String> {
    packed(BTreeMap::from([
        (detail::KIND, "pair".to_owned()),
        (detail::PENDING, hex(&pending.digest())),
        (detail::CODE, format!("{:06}", pending.code)),
        (detail::DEVICE, pending.name.clone()),
        (detail::REPLACES, word(pending.replaces)),
        (detail::PROJECTS, serde_json::to_string(&pending.grants.projects).unwrap_or_default()),
        (detail::SAY, word(pending.grants.say)),
        (detail::DECIDE, word(pending.grants.decide)),
    ]))
}

/// The question about new working keys: their declaration's digest and generation.
pub fn declaration(digest: &[u8; 32], generation: u64) -> BTreeMap<&'static str, String> {
    packed(BTreeMap::from([
        (detail::KIND, "declare".to_owned()),
        (detail::PENDING, hex(digest)),
        (detail::GENERATION, generation.to_string()),
    ]))
}

/// `CheckAuthorizationFlags.AllowUserInteraction`.
const INTERACTIVE: u32 = 1;
const AUTHORITY: [&str; 3] = ["org.freedesktop.PolicyKit1", "/org/freedesktop/PolicyKit1/Authority", "org.freedesktop.PolicyKit1.Authority"];

/// polkit on the system bus; a call there waits as long as the person takes.
pub struct Polkit(pub Connection);

impl Ask for Polkit {
    fn ask(&self, sender: &str, details: &BTreeMap<&'static str, String>, cancel_id: &str) -> Result<bool, String> {
        // The subject is the caller's bus name: polkit finds the process from the bus, not from the caller's word
        // (a session subject aborts polkitd 127, see nova-rootd).
        let subject = ("system-bus-name", HashMap::from([("name", Value::from(sender))]));
        let details: HashMap<&str, &str> = details.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let [service, path, interface] = AUTHORITY;
        let reply = self.0.call_method(Some(service), path, Some(interface), "CheckAuthorization", &(subject, bus::ACTION, details, INTERACTIVE, cancel_id))
            .map_err(|e| format!("polkit did not answer: {e}"))?;
        let (authorized, _challenge, _details): (bool, bool, HashMap<String, String>) = reply.body().deserialize().map_err(|e| e.to_string())?;
        Ok(authorized)
    }

    fn cancel(&self, cancel_id: &str) {
        let [service, path, interface] = AUTHORITY;
        if let Err(err) = self.0.call_method(Some(service), path, Some(interface), "CancelCheckAuthorization", &(cancel_id,)) {
            tracing::debug!(%err, cancel_id, "the question was over already");
        }
    }
}

/// `--fake-allow` / `--fake-deny`: answers in place of a person, for trying the service on a bus of its own. Never
/// with the installed state (`main` refuses it there).
pub struct Fixed(pub bool);

impl Ask for Fixed {
    fn ask(&self, _sender: &str, _details: &BTreeMap<&'static str, String>, _cancel_id: &str) -> Result<bool, String> { Ok(self.0) }
    fn cancel(&self, _cancel_id: &str) {}
}

/// `--fake-hold`: a person who never answers. The question stays open until it is taken back, then the answer is
/// «no» — for checking on a bus of its own that a question ends when its caller leaves and that calls are bounded.
#[derive(Default)]
pub struct Held { taken_back: std::sync::Mutex<std::collections::BTreeSet<String>>, changed: std::sync::Condvar }

impl Ask for Held {
    fn ask(&self, _sender: &str, _details: &BTreeMap<&'static str, String>, cancel_id: &str) -> Result<bool, String> {
        let mut taken = self.taken_back.lock().unwrap_or_else(|e| e.into_inner());
        while !taken.contains(cancel_id) { taken = self.changed.wait(taken).unwrap_or_else(|e| e.into_inner()); }
        tracing::info!(cancel_id, "fake person: the question was taken back");
        Ok(false)
    }
    fn cancel(&self, cancel_id: &str) {
        self.taken_back.lock().unwrap_or_else(|e| e.into_inner()).insert(cancel_id.to_owned());
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_phone::trust::Grants;
    use nova_polkit::{phone, Request};

    fn pending() -> Pending {
        Pending {
            offer: [1; 32], transcript: [2; 32], code: 42_137, name: "iPhone Маши".into(), device: [3; 32], replaces: false, link: [4; 32],
            request: [5; 32], decision: None, grants: Grants { revision: 1, projects: vec!["alpha".into()], say: true, decide: false },
            declaration: [7; 32], state: 3, expires: 9,
        }
    }

    /// What polkitd hands the agent: the message with `$(nova.details)` filled in, and none of our details.
    fn as_polkit_passes(details: &BTreeMap<&'static str, String>) -> Request {
        let message = details[detail::MESSAGE].replace("$(nova.details)", &details[detail::PACKED]);
        let mut req = Request { action_id: bus::ACTION.into(), message, ..Request::default() };
        phone::unpack(&mut req);
        req
    }

    #[test]
    fn the_agent_shows_exactly_the_object_the_answer_names() {
        let req = as_polkit_passes(&pairing(&pending()));
        assert_eq!(phone::refusal(&req), None);
        assert_eq!(req.detail(detail::PENDING), Some(hex(&pending().digest()).as_str()));
        let shown = phone::describe(&req).command.unwrap().line;
        assert!(shown.starts_with("Код: 042 137\nУстройство: iPhone Маши\nПроекты: alpha"), "{shown}");
        let req = as_polkit_passes(&declaration(&[8; 32], 4));
        assert_eq!(phone::refusal(&req), None);
    }
}
