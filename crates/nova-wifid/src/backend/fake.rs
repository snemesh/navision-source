// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Wi‑Fi that pretends (`nova-wifid --fake`): a few networks nearby, one
//! of them joined, and joins that take only the password `nova-pass`. For
//! trying the service and its clients without root or a radio.

use super::{check_password, unsupported, Backend, Fail, JoinRequest};
use nova_wifi::{Found, Refusal, Security};

/// The password every fake network takes.
pub const PASSWORD: &str = "nova-pass";

pub struct Fake {
    networks: Vec<Found>,
}

impl Fake {
    pub fn new() -> Self {
        let net = |ssid: &str, signal, security, known, connected| Found { ssid: ssid.into(), signal, security, known, saved: false, connected, away: false };
        Self {
            networks: vec![
                net("Nova Studio", 88, Security::Psk, true, true),
                net("Дом‑5G", 70, Security::Sae, false, false),
                net("Кафе", 45, Security::Open, false, false),
                net("Office", 60, Security::Eap, false, false),
            ],
        }
    }
}

impl Backend for Fake {
    fn scan(&mut self) -> Result<Vec<Found>, Fail> {
        Ok(self.networks.clone())
    }

    fn join(&mut self, req: &JoinRequest) -> Result<(), Fail> {
        let Some(n) = self.networks.iter().find(|n| n.ssid == req.ssid).cloned() else { return Err(Fail::plain(Refusal::NotFound)) };
        if !n.security.joinable() {
            return Err(unsupported(n.security));
        }
        if n.security.secure() && !(n.known && req.password.is_empty()) {
            check_password(n.security, &req.password)?;
            if req.password.as_str() != PASSWORD {
                return Err(Fail::plain(Refusal::WrongPassword));
            }
        }
        for m in &mut self.networks {
            m.connected = m.ssid == req.ssid;
            if m.connected && !m.known {
                m.known = true;
                m.saved = true;
            }
        }
        Ok(())
    }

    fn forget(&mut self, ssid: &str) -> Result<(), Fail> {
        let n = self.networks.iter_mut().find(|n| n.ssid == ssid && n.saved).ok_or_else(|| Fail::new(Refusal::NotFound, format!("NovaOS не сохраняла сеть «{ssid}»")))?;
        n.saved = false;
        n.known = false;
        n.connected = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

    fn join(f: &mut Fake, ssid: &str, password: &str) -> Result<(), Refusal> {
        f.join(&JoinRequest { ssid: ssid.into(), password: Zeroizing::new(password.into()), hidden: false }).map_err(|e| e.refusal)
    }

    #[test]
    fn the_fake_joins_with_its_password_and_forgets_what_it_saved() {
        let mut f = Fake::new();
        assert_eq!(join(&mut f, "Дом‑5G", "wrong-pass"), Err(Refusal::WrongPassword));
        assert_eq!(join(&mut f, "Office", PASSWORD), Err(Refusal::Unsupported));
        assert_eq!(join(&mut f, "Нигде", ""), Err(Refusal::NotFound));
        assert_eq!(join(&mut f, "Дом‑5G", PASSWORD), Ok(()));
        let now = f.scan().unwrap();
        assert!(now.iter().any(|n| n.ssid == "Дом‑5G" && n.connected && n.saved));
        assert_eq!(join(&mut f, "Nova Studio", ""), Ok(()), "a known network needs no password");
        assert!(f.forget("Nova Studio").is_err(), "NovaOS did not save it");
        assert!(f.forget("Дом‑5G").is_ok());
        assert_eq!(join(&mut f, "Кафе", ""), Ok(()));
    }
}
