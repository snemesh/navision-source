// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! PAM, as little of it as a password check needs: `pam_start`,
//! `pam_authenticate`, `pam_acct_mgmt`, `pam_end` and a conversation that
//! answers the password prompt. The same calls as cosmic-greeter's locker
//! (`src/locker.rs`, through `pam-client`) and swaylock's `pam.c`.
//!
//! Linked to `libpam.so.0` by its file name, so building needs only the
//! library every Ubuntu has, not `libpam0g-dev`. Run it in the `nova-auth`
//! process, not in the compositor ([`crate::Helper`]).

use crate::{Outcome, Secret, Verdict};
use std::ffi::{c_char, c_int, c_void, CStr, CString};

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_PERM_DENIED: c_int = 6;
const PAM_AUTH_ERR: c_int = 7;
const PAM_CRED_INSUFFICIENT: c_int = 8;
const PAM_USER_UNKNOWN: c_int = 10;
const PAM_MAXTRIES: c_int = 11;
const PAM_NEW_AUTHTOK_REQD: c_int = 12;
const PAM_ACCT_EXPIRED: c_int = 13;
const PAM_CONV_ERR: c_int = 19;

const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type ConvFn = unsafe extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int;

#[repr(C)]
struct PamConv {
    conv: ConvFn,
    appdata_ptr: *mut c_void,
}

#[repr(C)]
struct PamHandle {
    _private: [u8; 0],
}

#[link(name = "libpam.so.0", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, pamh: *mut *mut PamHandle) -> c_int;
    fn pam_authenticate(pamh: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pamh: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_end(pamh: *mut PamHandle, status: c_int) -> c_int;
    fn pam_strerror(pamh: *mut PamHandle, errnum: c_int) -> *const c_char;
}

/// What the conversation knows and gathers.
struct Talk<'a> {
    user: &'a CStr,
    password: &'a [u8],
    /// The password went out once: a second hidden prompt (a new password
    /// for an expired one) is not ours to answer.
    answered: bool,
    said: Vec<String>,
}

/// Whether `password` is `user`'s by PAM service `service`.
pub fn check(service: &str, user: &str, password: &Secret) -> Outcome {
    let (Ok(service_c), Ok(user_c)) = (CString::new(service), CString::new(user)) else {
        return Outcome::error("a name holds a NUL byte");
    };
    if password.expose().contains(&0) {
        // PAM takes C strings: the part after a NUL would be cut off silently.
        return Outcome::of(Verdict::Denied);
    }
    let mut talk = Talk { user: &user_c, password: password.expose(), answered: false, said: Vec::new() };
    let conv = PamConv { conv: converse, appdata_ptr: (&mut talk as *mut Talk).cast() };
    let mut pamh: *mut PamHandle = std::ptr::null_mut();
    // SAFETY: the strings and `conv` outlive the handle, which ends below.
    let started = unsafe { pam_start(service_c.as_ptr(), user_c.as_ptr(), &conv, &mut pamh) };
    if started != PAM_SUCCESS || pamh.is_null() {
        return Outcome::error(format!("PAM service {service} did not start ({started})"));
    }
    // SAFETY: `pamh` is the live handle pam_start gave.
    let mut rc = unsafe { pam_authenticate(pamh, 0) };
    if rc == PAM_SUCCESS {
        // SAFETY: as above.
        rc = unsafe { pam_acct_mgmt(pamh, 0) };
    }
    let verdict = match rc {
        PAM_SUCCESS => Verdict::Ok,
        // The password was right and the session exists already; changing an
        // expired password is the console's (`passwd`), the screen says so.
        PAM_NEW_AUTHTOK_REQD => Verdict::Ok,
        PAM_AUTH_ERR | PAM_USER_UNKNOWN | PAM_CRED_INSUFFICIENT | PAM_CONV_ERR => Verdict::Denied,
        PAM_MAXTRIES | PAM_ACCT_EXPIRED | PAM_PERM_DENIED => Verdict::Locked,
        other => Verdict::Error(strerror(pamh, other)),
    };
    if rc == PAM_NEW_AUTHTOK_REQD {
        talk.said.push("Срок пароля истёк: смените его командой passwd".into());
    }
    // SAFETY: the handle ends here, once.
    unsafe { pam_end(pamh, rc) };
    Outcome { verdict, said: talk.said }
}

fn strerror(pamh: *mut PamHandle, rc: c_int) -> String {
    // SAFETY: pam_strerror returns a static string or NULL.
    let s = unsafe { pam_strerror(pamh, rc) };
    if s.is_null() {
        return format!("PAM error {rc}");
    }
    // SAFETY: a NUL-terminated string owned by libpam.
    unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
}

/// A copy of `bytes` PAM may free: it frees every answer with `free`.
fn c_dup(bytes: &[u8]) -> *mut c_char {
    // SAFETY: a fresh allocation of len+1 bytes, filled and NUL-terminated.
    unsafe {
        let p = libc::calloc(bytes.len() + 1, 1).cast::<u8>();
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        }
        p.cast()
    }
}

/// Frees answers made so far, wiping them first (one may be the password).
///
/// SAFETY: `resp` holds `n` answers made by [`converse`].
unsafe fn free_answers(resp: *mut PamResponse, n: usize) {
    for i in 0..n {
        let r = &mut *resp.add(i);
        if !r.resp.is_null() {
            let len = libc::strlen(r.resp);
            crate::secret::wipe(std::slice::from_raw_parts_mut(r.resp.cast::<u8>(), len));
            libc::free(r.resp.cast());
        }
    }
    libc::free(resp.cast());
}

/// PAM's questions: the hidden prompt gets the password, a visible one the
/// user's name, messages are kept for the screen.
unsafe extern "C" fn converse(n: c_int, msgs: *mut *const PamMessage, out: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if n <= 0 || msgs.is_null() || out.is_null() || data.is_null() {
        return PAM_CONV_ERR;
    }
    let n = n as usize;
    let talk = &mut *data.cast::<Talk>();
    let resp = libc::calloc(n, std::mem::size_of::<PamResponse>()).cast::<PamResponse>();
    if resp.is_null() {
        return PAM_BUF_ERR;
    }
    for i in 0..n {
        // Linux-PAM passes an array of pointers to messages.
        let m = &**msgs.add(i);
        let text = if m.msg.is_null() { String::new() } else { CStr::from_ptr(m.msg).to_string_lossy().into_owned() };
        let answer = match m.msg_style {
            PAM_PROMPT_ECHO_OFF if !talk.answered => {
                talk.answered = true;
                Some(c_dup(talk.password))
            }
            PAM_PROMPT_ECHO_ON => Some(c_dup(talk.user.to_bytes())),
            PAM_ERROR_MSG | PAM_TEXT_INFO => {
                if !text.trim().is_empty() {
                    talk.said.push(text);
                }
                None
            }
            _ => {
                free_answers(resp, i);
                return PAM_CONV_ERR;
            }
        };
        if let Some(p) = answer {
            if p.is_null() {
                free_answers(resp, i);
                return PAM_BUF_ERR;
            }
            (*resp.add(i)).resp = p;
        }
    }
    *out = resp;
    PAM_SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_service_is_an_error_not_a_pass() {
        // PAM falls back to `other`, which denies; either way: not Ok.
        let out = check("nova-auth-test-no-such-service", "nobody-here", &Secret::from("x".to_owned()));
        assert_ne!(out.verdict, Verdict::Ok);
    }

    #[test]
    fn a_nul_in_the_password_is_refused_before_pam() {
        let out = check("login", "root", &Secret::new(b"a\0b".to_vec()));
        assert_eq!(out.verdict, Verdict::Denied);
    }
}
