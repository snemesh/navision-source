// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service does with Wi‑Fi, behind a trait: search, join, forget.
//! The adapter for Ubuntu Server is netplan with its wpa_supplicant
//! ([`netplan`]); a NetworkManager adapter would be another [`Backend`].
//! [`fake`] pretends, for trying the service on a session bus.

pub mod fake;
pub mod netplan;

use nova_wifi::{Found, Refusal, Security};
use zeroize::Zeroizing;

/// Why something failed, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub refusal: Refusal,
    pub message: String,
}

impl Fail {
    pub fn new(refusal: Refusal, message: impl Into<String>) -> Self {
        Self { refusal, message: message.into() }
    }

    /// The refusal in its usual words.
    pub fn plain(refusal: Refusal) -> Self {
        Self::new(refusal, refusal.words())
    }
}

/// A network to join. The password is wiped when the request goes.
pub struct JoinRequest {
    pub ssid: String,
    /// Empty for an open network or one the computer knows.
    pub password: Zeroizing<String>,
    pub hidden: bool,
}

pub trait Backend: Send + 'static {
    /// Searches, and answers what is in range.
    fn scan(&mut self) -> Result<Vec<Found>, Fail>;

    /// Joins and waits for an address; a join that fails goes back to the
    /// network the computer was on.
    fn join(&mut self, req: &JoinRequest) -> Result<(), Fail>;

    /// Forgets a network NovaOS saved.
    fn forget(&mut self, ssid: &str) -> Result<(), Fail>;
}

/// A password a network of `security` can take: WPA wants 8 to 63
/// printable ASCII characters, or the 64 hex digits of the key itself.
pub fn check_password(security: Security, password: &str) -> Result<(), Fail> {
    if !security.secure() {
        return Ok(());
    }
    let hex_key = password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit());
    let ascii = (8..=63).contains(&password.len()) && password.bytes().all(|b| (0x20..0x7f).contains(&b));
    if password.is_empty() {
        Err(Fail::new(Refusal::WrongPassword, "Нужен пароль сети"))
    } else if hex_key || ascii {
        Ok(())
    } else {
        Err(Fail::new(Refusal::WrongPassword, "Пароль Wi‑Fi — от 8 до 63 латинских букв, цифр и знаков"))
    }
}

/// Why a network of `security` cannot be joined with a password.
pub fn unsupported(security: Security) -> Fail {
    let words = match security {
        Security::Eap => "Корпоративные сети (WPA Enterprise) NovaOS пока не подключает",
        Security::Wep => "Сети с устаревшей защитой WEP NovaOS не подключает",
        _ => "Такую защиту NovaOS пока не умеет",
    };
    Fail::new(Refusal::Unsupported, words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_wpa_takes() {
        assert!(check_password(Security::Psk, "correct horse").is_ok());
        assert!(check_password(Security::Sae, &"a".repeat(63)).is_ok());
        assert!(check_password(Security::Psk, &"0f".repeat(32)).is_ok(), "the key itself, in hex");
        assert!(check_password(Security::Open, "").is_ok());
        for bad in ["", "short", &"z".repeat(64), "пароль-кириллицей", "tab\there!"] {
            assert_eq!(check_password(Security::Psk, bad).unwrap_err().refusal, Refusal::WrongPassword, "{bad:?}");
        }
        assert_eq!(unsupported(Security::Eap).refusal, Refusal::Unsupported);
    }
}
