// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What polkit asks the agent for (`BeginAuthentication`), as plain data,
//! and whose password answers it.

use std::collections::BTreeMap;

/// Who may answer: polkitd lists the identities whose password it takes
/// (the user themselves, or the administrators).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    User(u32),
    Group(u32),
    /// A kind polkit may add later; never chosen.
    Other(String),
}

/// One `BeginAuthentication` call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    pub action_id: String,
    /// polkit's own text for the action, already in the agent's locale.
    pub message: String,
    pub icon_name: String,
    /// What the mechanism said about the action (`device`, `drive`, the
    /// subject's pid as `polkit.subject-pid`, the message template as
    /// `polkit.message`).
    pub details: BTreeMap<String, String>,
    /// polkitd's key for this request: the helper hands it back.
    pub cookie: String,
    pub identities: Vec<Identity>,
}

impl Request {
    pub fn detail(&self, key: &str) -> Option<&str> {
        self.details.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }
}

/// The user whose password the dialog asks for: the one running the agent
/// when polkit takes their password (they are an administrator), else the
/// first user polkit lists. Groups are never chosen: polkitd lists their
/// members as users of their own. There is no picker: the dialog names
/// the user («Пароль пользователя root»), so it is never a guess.
pub fn choose(identities: &[Identity], me: u32) -> Option<u32> {
    let users = || identities.iter().filter_map(|i| if let Identity::User(uid) = i { Some(*uid) } else { None });
    users().find(|&uid| uid == me).or_else(|| users().next())
}

/// The login name of `uid`.
pub fn user_name(uid: u32) -> Option<String> {
    let mut buf = vec![0u8; 4096];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut out: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getpwuid_r writes into `pwd` and `buf`, which outlive the call;
    // `out` points at `pwd` on success.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr().cast(), buf.len(), &mut out) };
    if rc != 0 || out.is_null() || pwd.pw_name.is_null() {
        return None;
    }
    // SAFETY: pw_name points into `buf`, NUL-terminated by getpwuid_r.
    let name = unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) };
    name.to_str().ok().map(str::to_owned)
}

/// The uid this process runs as.
pub fn my_uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_own_user_goes_first() {
        let ids = [Identity::Group(27), Identity::User(1001), Identity::User(1000)];
        assert_eq!(choose(&ids, 1000), Some(1000));
        assert_eq!(choose(&ids, 1002), Some(1001), "else the first user listed");
        assert_eq!(choose(&[Identity::Group(27), Identity::Other("x".into())], 1000), None);
    }

    #[test]
    fn root_has_a_name() {
        assert_eq!(user_name(0).as_deref(), Some("root"));
    }

    #[test]
    fn empty_details_count_as_missing() {
        let mut r = Request::default();
        r.details.insert("device".into(), String::new());
        r.details.insert("drive".into(), "Samsung".into());
        assert_eq!(r.detail("device"), None);
        assert_eq!(r.detail("drive"), Some("Samsung"));
    }
}
