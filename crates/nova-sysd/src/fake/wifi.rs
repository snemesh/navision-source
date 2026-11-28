// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Wi‑Fi as the fake service pretends it: a search that finds one more
//! network (WPA3 only), and joins that take a moment — the password
//! `12345678` opens every secure network, any other is wrong. A hidden
//! network named «hidden» answers too, with the same password.

use super::Fake;
use crate::source::Update;
use nova_system::{Change, JoinStep, Joining, KnownNetwork, Network, Part, Security};
use std::time::Duration;

/// The password the fake networks take.
pub const PASSWORD: &str = "12345678";

/// The hidden network that answers a join by name.
pub const HIDDEN: &str = "hidden";

/// The network only a search finds.
const FOUND: &str = "Кафе Север";

/// How long a pretended join takes, so frames can show it under way.
const JOIN: Duration = Duration::from_millis(1200);

impl Fake {
    /// Pretends `change` if it is Wi‑Fi's to pretend; `None` leaves it to the state.
    pub(super) fn pretend_wifi(&mut self, change: &Change) -> Option<Result<Option<Update>, String>> {
        if let Change::WifiScan(true) = change {
            let Part::Ready(w) = &mut self.state.wifi else { return None };
            if w.on && w.network(FOUND).is_none() {
                w.networks.push(Network { ssid: FOUND.into(), signal: 55, secure: true, security: Security::Sae, ..Default::default() });
            }
            return Some(Ok(Some(self.part())));
        }
        let Change::Join { ssid, password, hidden } = change else { return None };
        let Part::Ready(w) = &mut self.state.wifi else { return None };
        if *hidden && w.network(ssid).is_none() {
            let found = (ssid == HIDDEN).then(|| Network { ssid: HIDDEN.into(), signal: 50, secure: true, security: Security::Psk, ..Default::default() });
            match found {
                Some(n) => w.networks.push(n),
                None => {
                    w.joining = Some(Joining { ssid: ssid.clone(), step: JoinStep::Failed { reason: format!("Сеть «{ssid}» не найдена поблизости") } });
                    return Some(Err(nova_wifi::Refusal::NotFound.words().into()));
                }
            }
        }
        let net = w.network(ssid).cloned()?;
        w.joining = Some(Joining { ssid: ssid.clone(), step: JoinStep::Connecting });
        let told = Update::Wifi(self.state.wifi.clone());
        if let Some(tell) = &self.tell {
            tell.tell(told);
        }
        std::thread::sleep(JOIN);
        let Part::Ready(w) = &mut self.state.wifi else { return None };
        let typed = password.as_ref().map(|p| p.expose());
        let open = net.security == Security::Open || net.known;
        if !open && typed != Some(PASSWORD) {
            w.joining = Some(Joining { ssid: ssid.clone(), step: JoinStep::WrongPassword });
            return Some(Err(nova_wifi::Refusal::WrongPassword.words().into()));
        }
        w.joining = None;
        w.network = Some(ssid.clone());
        for n in &mut w.networks {
            n.connected = n.ssid == *ssid;
            if n.connected && !n.known {
                n.known = true;
                n.saved = true;
            }
        }
        w.networks.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
        if w.known.iter().all(|k| k.ssid != *ssid) {
            w.known.push(KnownNetwork { ssid: ssid.clone(), saved: true, nearby: true });
        }
        Some(Ok(Some(self.part())))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{sources, Shape};
    use crate::source::{Source, Update};
    use nova_system::{Change, Domain, JoinStep, Part, Passphrase, Wifi};

    fn wifi(source: &mut dyn Source) -> Wifi {
        match source.read() {
            Update::Wifi(Part::Ready(w)) => w,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_search_finds_one_more_network_and_ends() {
        let mut fake = sources(Shape::Laptop).into_iter().find(|s| s.domain() == Domain::Wifi).unwrap();
        fake.apply(Change::WifiScan(true)).unwrap();
        let w = wifi(fake.as_mut());
        assert!(!w.scanning && w.network("Кафе Север").is_some());
        fake.apply(Change::WifiScan(true)).unwrap();
        assert_eq!(wifi(fake.as_mut()).networks.len(), 4, "found once");
    }

    #[test]
    fn a_wrong_password_is_asked_again_and_the_right_one_joins() {
        let mut fake = sources(Shape::Laptop).into_iter().find(|s| s.domain() == Domain::Wifi).unwrap();
        let join = |p: &str| Change::Join { ssid: "Дом‑5G".into(), password: Some(Passphrase::new(p.into())), hidden: false };
        assert!(fake.apply(join("nope")).is_err());
        assert_eq!(wifi(fake.as_mut()).joining.unwrap().step, JoinStep::WrongPassword);
        fake.apply(join(super::PASSWORD)).unwrap();
        let w = wifi(fake.as_mut());
        assert_eq!((w.network.as_deref(), w.joining), (Some("Дом‑5G"), None));
        assert!(w.networks[0].connected && w.networks[0].saved, "the joined network is first and saved");
        assert!(w.known.iter().any(|k| k.ssid == "Дом‑5G" && k.saved));
        let hidden = |ssid: &str| Change::Join { ssid: ssid.into(), password: Some(Passphrase::new(super::PASSWORD.into())), hidden: true };
        assert!(fake.apply(hidden("Нет такой")).is_err());
        fake.apply(hidden(super::HIDDEN)).unwrap();
        assert_eq!(wifi(fake.as_mut()).network.as_deref(), Some(super::HIDDEN));
        fake.apply(Change::ForgetNetwork { ssid: "Дача".into() }).unwrap();
        assert!(wifi(fake.as_mut()).known.iter().all(|k| k.ssid != "Дача"), "a saved network out of range is forgotten");
    }
}
