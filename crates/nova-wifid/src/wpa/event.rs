// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wpa_supplicant's events, as an attached control socket gets them
//! (`<3>CTRL-EVENT-CONNECTED - …`), and how a join reads them: the network
//! it waits for connected, its password refused, or it is not in range.

use nova_wifi::Refusal;

/// What one event line says, of the parts a join cares about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Associated and the keys agreed, with network `id`.
    Connected { id: Option<u32> },
    /// wpa_supplicant stopped trying network `id` for a while, and why.
    TempDisabled { id: Option<u32>, reason: String },
    /// The 4-way handshake failed: the password is wrong, most likely.
    BadKey,
    /// A scan found no enabled network.
    NotFound,
    /// The access point turned the association or authentication down.
    Rejected,
    ScanResults,
    ScanFailed,
    /// Anything else.
    Other,
}

/// An event line, without its `<N>` level.
pub fn classify(line: &str) -> Event {
    let text = line.strip_prefix('<').and_then(|l| l.split_once('>')).map_or(line, |(_, rest)| rest);
    let word = text.split_whitespace().next().unwrap_or("");
    match word {
        "CTRL-EVENT-CONNECTED" => Event::Connected { id: field(text, "[id=").or_else(|| field(text, "id=")) },
        "CTRL-EVENT-SSID-TEMP-DISABLED" => Event::TempDisabled { id: field(text, "id="), reason: value(text, "reason=").unwrap_or_default() },
        "CTRL-EVENT-NETWORK-NOT-FOUND" => Event::NotFound,
        "CTRL-EVENT-ASSOC-REJECT" | "CTRL-EVENT-AUTH-REJECT" => Event::Rejected,
        "CTRL-EVENT-SCAN-RESULTS" => Event::ScanResults,
        "CTRL-EVENT-SCAN-FAILED" => Event::ScanFailed,
        _ if text.contains("pre-shared key may be incorrect") => Event::BadKey,
        _ => Event::Other,
    }
}

/// The word after `key` in `text`.
fn value(text: &str, key: &str) -> Option<String> {
    let at = text.find(key)? + key.len();
    Some(text[at..].split(|c: char| c.is_whitespace() || c == ']').next().unwrap_or("").to_owned())
}

fn field(text: &str, key: &str) -> Option<u32> {
    value(text, key)?.parse().ok()
}

/// How a join reads the events while it waits for network `id`.
#[derive(Debug)]
pub struct Waiter {
    id: u32,
    not_found: u8,
    rejected: u8,
    disabled: u8,
}

/// Scans that find nothing before the network counts as out of range: the
/// first scan after selecting a network may miss a 5 GHz one.
const NOT_FOUND_AFTER: u8 = 2;
/// Refusals by the access point before giving up.
const REJECTED_AFTER: u8 = 3;

impl Waiter {
    pub fn new(id: u32) -> Self {
        Self { id, not_found: 0, rejected: 0, disabled: 0 }
    }

    /// `Some` once the events decide: connected (`Ok`) or not.
    pub fn feed(&mut self, event: &Event) -> Option<Result<(), Refusal>> {
        let ours = |id: &Option<u32>| id.is_none_or(|i| i == self.id);
        match event {
            Event::Connected { id } if ours(id) => Some(Ok(())),
            Event::BadKey => Some(Err(Refusal::WrongPassword)),
            Event::TempDisabled { id, reason } if ours(id) => {
                if reason == "WRONG_KEY" {
                    return Some(Err(Refusal::WrongPassword));
                }
                self.disabled += 1;
                (self.disabled >= 2).then_some(Err(Refusal::Failed))
            }
            Event::NotFound => {
                self.not_found += 1;
                (self.not_found >= NOT_FOUND_AFTER).then_some(Err(Refusal::NotFound))
            }
            Event::Rejected => {
                self.rejected += 1;
                (self.rejected >= REJECTED_AFTER).then_some(Err(Refusal::Failed))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_read_with_their_ids() {
        assert_eq!(classify("<3>CTRL-EVENT-CONNECTED - Connection to aa:bb:cc:dd:ee:ff completed [id=2 id_str=]"), Event::Connected { id: Some(2) });
        assert_eq!(
            classify("<3>CTRL-EVENT-SSID-TEMP-DISABLED id=4 ssid=\"Дом\" auth_failures=1 duration=10 reason=WRONG_KEY"),
            Event::TempDisabled { id: Some(4), reason: "WRONG_KEY".into() }
        );
        assert_eq!(classify("<3>WPA: 4-Way Handshake failed - pre-shared key may be incorrect"), Event::BadKey);
        assert_eq!(classify("<3>CTRL-EVENT-NETWORK-NOT-FOUND"), Event::NotFound);
        assert_eq!(classify("<3>CTRL-EVENT-ASSOC-REJECT bssid=aa status_code=16"), Event::Rejected);
        assert_eq!(classify("<3>CTRL-EVENT-SCAN-RESULTS "), Event::ScanResults);
        assert_eq!(classify("CTRL-EVENT-SCAN-FAILED ret=-16"), Event::ScanFailed);
        assert_eq!(classify("<2>CTRL-EVENT-BSS-ADDED 3 aa:bb"), Event::Other);
    }

    #[test]
    fn a_join_waits_for_its_own_network() {
        let mut w = Waiter::new(4);
        assert_eq!(w.feed(&Event::Connected { id: Some(0) }), None, "the old network coming back is not ours");
        assert_eq!(w.feed(&Event::Connected { id: Some(4) }), Some(Ok(())));
    }

    #[test]
    fn a_wrong_password_ends_the_wait_at_once() {
        let mut w = Waiter::new(4);
        assert_eq!(w.feed(&Event::TempDisabled { id: Some(4), reason: "WRONG_KEY".into() }), Some(Err(Refusal::WrongPassword)));
        assert_eq!(Waiter::new(1).feed(&Event::BadKey), Some(Err(Refusal::WrongPassword)));
        let mut other = Waiter::new(4);
        assert_eq!(other.feed(&Event::TempDisabled { id: Some(0), reason: "WRONG_KEY".into() }), None, "another network's trouble");
    }

    #[test]
    fn out_of_range_and_refusals_take_more_than_one_event() {
        let mut w = Waiter::new(1);
        assert_eq!(w.feed(&Event::NotFound), None);
        assert_eq!(w.feed(&Event::NotFound), Some(Err(Refusal::NotFound)));
        let mut r = Waiter::new(1);
        assert_eq!(r.feed(&Event::Rejected), None);
        assert_eq!(r.feed(&Event::Rejected), None);
        assert_eq!(r.feed(&Event::Rejected), Some(Err(Refusal::Failed)));
        let mut d = Waiter::new(1);
        assert_eq!(d.feed(&Event::TempDisabled { id: Some(1), reason: "CONN_FAILED".into() }), None);
        assert_eq!(d.feed(&Event::TempDisabled { id: Some(1), reason: "CONN_FAILED".into() }), Some(Err(Refusal::Failed)));
    }
}
