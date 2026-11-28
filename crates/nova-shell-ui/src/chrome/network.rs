// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Wi‑Fi network as a row of the top bar's popover, the control centre's
//! sheet and Settings → Wi‑Fi: the words under its name (connected,
//! joining, the password was wrong, known, how it lets devices in), what a
//! click on it does, and its signal bars. Every list says the same.

use super::*;
use nova_system::{JoinStep, Network, Wifi};

/// The join under way or failed for `n`, if any.
fn join_step<'a>(w: &'a Wifi, n: &Network) -> Option<&'a JoinStep> {
    w.joining.as_ref().filter(|j| j.ssid == n.ssid).map(|j| &j.step)
}

/// What the row says under the network's name.
pub(super) fn network_sub(w: &Wifi, n: &Network) -> String {
    match join_step(w, n) {
        Some(JoinStep::Connecting) => "Подключение…".into(),
        Some(JoinStep::WrongPassword) => "Неверный пароль".into(),
        Some(JoinStep::Failed { reason }) => reason.clone(),
        None if n.connected => "Подключено".into(),
        None if n.known => "Сохранённая сеть".into(),
        None if !n.secure => "Открытая сеть".into(),
        None => n.security.label().into(),
    }
}

/// A click joins it, unless it is the network the computer is on or joining.
pub(super) fn network_action(w: &Wifi, n: &Network) -> Action {
    if n.connected || join_step(w, n) == Some(&JoinStep::Connecting) {
        Action::Noop
    } else {
        Action::JoinNetwork(n.ssid.clone())
    }
}

/// `.sig`: four bars of 3 px, rising, the first `lit` of them in the second ink.
pub(super) fn signal(c: &mut Ctx, id: &str, right: f32, cy: f32, lit: u8) -> f32 {
    let ink = c.text2();
    let x0 = right - 4.0 * 3.0 - 3.0 * 2.0;
    for (i, h) in [4.0, 7.0, 10.0, 14.0].into_iter().enumerate() {
        let color = if (i as u8) < lit { ink } else { ink.with_alpha(0.3) };
        c.plate(format!("{id}-sig-{i}"), RectF::new(x0 + i as f32 * 5.0, cy + 7.0 - h, 3.0, h), PlateStyle::fill(1.0, color, color));
    }
    x0
}

/// Bars lit, of four, for a strength of 0 to 100.
pub(super) fn bars(strength: u8) -> u8 {
    strength.div_ceil(25).clamp(1, 4)
}

/// The row a search under way adds under the networks.
pub(super) const SEARCHING: &str = "Поиск сетей…";

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::{Joining, Security};

    #[test]
    fn a_row_tells_how_its_network_is_and_joins_unless_on_it() {
        let net = |ssid: &str, secure, known, connected, security| Network { ssid: ssid.into(), secure, known, connected, security, ..Default::default() };
        let mut w = Wifi {
            on: true,
            networks: vec![
                net("Nova", true, true, true, Security::Psk),
                net("Дом", true, true, false, Security::Psk),
                net("Гость", false, false, false, Security::Open),
                net("Офис", true, false, false, Security::Eap),
                net("Кафе", true, false, false, Security::Sae),
            ],
            ..Default::default()
        };
        let subs: Vec<String> = w.networks.iter().map(|n| network_sub(&w, n)).collect();
        assert_eq!(subs, ["Подключено", "Сохранённая сеть", "Открытая сеть", "Корпоративная сеть", "Защищённая сеть"]);
        assert_eq!(network_action(&w, &w.networks[0]), Action::Noop);
        assert_eq!(network_action(&w, &w.networks[4]), Action::JoinNetwork("Кафе".into()));
        w.joining = Some(Joining { ssid: "Кафе".into(), step: JoinStep::Connecting });
        assert_eq!((network_sub(&w, &w.networks[4]).as_str(), network_action(&w, &w.networks[4])), ("Подключение…", Action::Noop));
        w.joining = Some(Joining { ssid: "Кафе".into(), step: JoinStep::WrongPassword });
        assert_eq!(network_sub(&w, &w.networks[4]), "Неверный пароль");
        assert_eq!([bars(0), bars(30), bars(88), bars(100)], [1, 2, 4, 4]);
        assert_eq!(network_action(&w, &w.networks[4]), Action::JoinNetwork("Кафе".into()), "a wrong password can be tried again");
    }
}
