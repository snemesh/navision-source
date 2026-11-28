// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! udisks2's D-Bus errors as typed [`OpError`]s.

use crate::op::OpError;
use zbus::DBusError;

/// The typed error for D-Bus error `name` with message `msg`; `unlocking`
/// when the call was an unlock or passphrase change, where a plain failure
/// most likely means a wrong passphrase.
pub fn map(name: &str, msg: &str, unlocking: bool) -> OpError {
    let msg = msg.to_string();
    let short = name.rsplit('.').next().unwrap_or(name);
    if name.starts_with("org.freedesktop.UDisks2.Error.") {
        return match short {
            "NotAuthorizedCanObtain" => OpError::NeedsAuthentication(msg),
            "NotAuthorizedDismissed" => OpError::Dismissed,
            "NotAuthorized" => OpError::NotAuthorized(msg),
            "DeviceBusy" => OpError::Busy(msg),
            "Cancelled" | "AlreadyCancelled" => OpError::Cancelled,
            "AlreadyMounted" => OpError::AlreadyMounted,
            "NotMounted" => OpError::NotMounted,
            "NotSupported" | "OptionNotPermitted" => OpError::NotSupported(msg),
            _ if unlocking && wrong_passphrase(&msg) => OpError::WrongPassphrase,
            _ if msg.contains("target is busy") || msg.contains("is busy") => OpError::Busy(msg),
            _ => OpError::Failed(msg),
        };
    }
    match name {
        "org.freedesktop.DBus.Error.ServiceUnknown" | "org.freedesktop.DBus.Error.NoReply" | "org.freedesktop.DBus.Error.Disconnected" | "org.freedesktop.DBus.Error.NameHasNoOwner" => {
            OpError::Unavailable(msg)
        }
        "org.freedesktop.DBus.Error.AccessDenied" | "org.freedesktop.DBus.Error.AuthFailed" => OpError::NotAuthorized(msg),
        "org.freedesktop.DBus.Error.UnknownObject" | "org.freedesktop.DBus.Error.UnknownMethod" | "org.freedesktop.DBus.Error.UnknownInterface" => {
            OpError::NotSupported(msg)
        }
        "org.freedesktop.DBus.Error.InvalidArgs" => OpError::Invalid(msg),
        _ => OpError::Failed(if msg.is_empty() { name.to_string() } else { msg }),
    }
}

/// cryptsetup's words for a passphrase that opens nothing.
fn wrong_passphrase(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("operation not permitted") || m.contains("no key available") || m.contains("incorrect passphrase") || m.contains("wrong passphrase")
}

/// Any zbus error as an [`OpError`].
pub fn from_zbus(err: zbus::Error, unlocking: bool) -> OpError {
    match err {
        zbus::Error::MethodError(name, msg, _) => map(name.as_str(), msg.as_deref().unwrap_or(""), unlocking),
        zbus::Error::FDO(e) => map(e.name().as_str(), e.description().unwrap_or(""), unlocking),
        zbus::Error::InputOutput(e) => OpError::Unavailable(e.to_string()),
        other => OpError::Failed(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: &str = "org.freedesktop.UDisks2.Error.";

    #[test]
    fn udisks_errors() {
        assert_eq!(map(&format!("{E}NotAuthorizedCanObtain"), "auth", false), OpError::NeedsAuthentication("auth".into()));
        assert_eq!(map(&format!("{E}NotAuthorizedDismissed"), "", false), OpError::Dismissed);
        assert_eq!(map(&format!("{E}NotAuthorized"), "no", false), OpError::NotAuthorized("no".into()));
        assert_eq!(map(&format!("{E}DeviceBusy"), "x", false), OpError::Busy("x".into()));
        assert_eq!(map(&format!("{E}AlreadyMounted"), "", false), OpError::AlreadyMounted);
        assert_eq!(map(&format!("{E}NotMounted"), "", false), OpError::NotMounted);
        assert_eq!(map(&format!("{E}Cancelled"), "", false), OpError::Cancelled);
        assert_eq!(map(&format!("{E}OptionNotPermitted"), "o", false), OpError::NotSupported("o".into()));
        let unmount = "Error unmounting /dev/sda1: target is busy";
        assert_eq!(map(&format!("{E}Failed"), unmount, false), OpError::Busy(unmount.into()));
    }

    #[test]
    fn wrong_passphrase_only_when_unlocking() {
        let msg = "Error unlocking /dev/sdc1: Failed to activate device: Operation not permitted";
        assert_eq!(map(&format!("{E}Failed"), msg, true), OpError::WrongPassphrase);
        assert_eq!(map(&format!("{E}Failed"), msg, false), OpError::Failed(msg.into()));
    }

    #[test]
    fn bus_errors() {
        assert!(matches!(map("org.freedesktop.DBus.Error.ServiceUnknown", "gone", false), OpError::Unavailable(_)));
        assert!(matches!(map("org.freedesktop.DBus.Error.UnknownObject", "", false), OpError::NotSupported(_)));
        assert_eq!(map("com.example.Odd", "", false), OpError::Failed("com.example.Odd".into()));
    }
}
