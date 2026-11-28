// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The login screen's check: greetd's IPC (greetd-ipc(7)). A message is
//! its JSON's length as a native-endian `u32`, then the JSON.
//!
//! A login is `create_session` for the user, answers to greetd's
//! `auth_message`s (the hidden one gets the password) until `success`, then
//! `start_session` with the command line; greetd starts it on its VT once
//! the greeter has exited. Any error cancels the half-made session, so the
//! next attempt starts clean.

use crate::{Authenticate, Outcome, Secret, Verdict};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
};

/// greetd's frames are a few hundred bytes of JSON. A length beyond this is
/// a broken stream, not a message: the screen shows an error instead of
/// allocating what a corrupt length asks for, and the next attempt
/// reconnects.
const MAX_FRAME: u32 = 1 << 20;

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request<'a> {
    CreateSession { username: &'a str },
    PostAuthMessageResponse { response: Option<&'a str> },
    StartSession { cmd: Vec<String>, env: Vec<String> },
    CancelSession,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum AuthMessageType {
    Visible,
    Secret,
    Info,
    Error,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum ErrorType {
    AuthError,
    Error,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Success,
    Error { error_type: ErrorType, description: String },
    AuthMessage { auth_message_type: AuthMessageType, auth_message: String },
}

/// Writes one request. The password's JSON is wiped once it is out.
pub fn send(w: &mut impl Write, req: &Request) -> io::Result<()> {
    let mut body = serde_json::to_vec(req).map_err(io::Error::other)?;
    let len = u32::try_from(body.len()).map_err(io::Error::other)?;
    let out = w.write_all(&len.to_ne_bytes()).and_then(|()| w.write_all(&body)).and_then(|()| w.flush());
    crate::wipe(&mut body);
    out
}

/// Reads one response.
pub fn receive(r: &mut impl Read) -> io::Result<Response> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len);
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("greetd sent a frame of {len} bytes")));
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// One request, its response.
fn ask(s: &mut (impl Read + Write), req: &Request) -> io::Result<Response> {
    send(s, req)?;
    receive(s)
}

/// Logs `user` in with `password` over connection `s` (blocking: PAM's
/// delay after a wrong password runs inside greetd).
pub fn login(s: &mut (impl Read + Write), user: &str, password: &Secret) -> io::Result<Outcome> {
    let Ok(password) = std::str::from_utf8(password.expose()) else {
        // greetd's JSON carries text only.
        return Ok(Outcome::of(Verdict::Denied));
    };
    let mut said = Vec::new();
    let mut answered = false;
    let mut resp = ask(s, &Request::CreateSession { username: user })?;
    loop {
        resp = match resp {
            Response::Success => return Ok(Outcome { verdict: Verdict::Ok, said }),
            Response::Error { error_type, description } => {
                // The session is gone or half-made either way: cancelled, the next try starts clean.
                let _ = ask(s, &Request::CancelSession);
                let verdict = match error_type {
                    ErrorType::AuthError => Verdict::Denied,
                    ErrorType::Error => Verdict::Error(description),
                };
                return Ok(Outcome { verdict, said });
            }
            Response::AuthMessage { auth_message_type, auth_message } => match auth_message_type {
                AuthMessageType::Secret if !answered => {
                    answered = true;
                    ask(s, &Request::PostAuthMessageResponse { response: Some(password) })?
                }
                AuthMessageType::Visible => ask(s, &Request::PostAuthMessageResponse { response: Some(user) })?,
                AuthMessageType::Info | AuthMessageType::Error => {
                    if !auth_message.trim().is_empty() {
                        said.push(auth_message);
                    }
                    ask(s, &Request::PostAuthMessageResponse { response: None })?
                }
                // A second hidden question (a new password for an expired one):
                // the console's business, the screen says so.
                AuthMessageType::Secret => {
                    let _ = ask(s, &Request::CancelSession);
                    said.push(auth_message);
                    return Ok(Outcome { verdict: Verdict::Locked, said });
                }
            },
        };
    }
}

/// The login screen's [`Authenticate`]: greetd at `GREETD_SOCK`, connected
/// on the first check and again after a broken connection.
#[derive(Default)]
pub struct Greetd {
    stream: Option<UnixStream>,
    /// A check passed and no session was started from it (the screen let
    /// its answer go, Esc): greetd holds that session until it is cancelled.
    ready: bool,
}

impl Greetd {
    fn connect(&mut self) -> io::Result<&mut UnixStream> {
        if self.stream.is_none() {
            let path = std::env::var_os("GREETD_SOCK").ok_or_else(|| io::Error::other("GREETD_SOCK is not set: not started by greetd"))?;
            self.stream = Some(UnixStream::connect(path)?);
        }
        Ok(self.stream.as_mut().expect("connected above"))
    }
}

impl Authenticate for Greetd {
    fn check(&mut self, user: &str, password: Secret) -> Outcome {
        let leftover = std::mem::take(&mut self.ready);
        let out = self.connect().and_then(|s| {
            if leftover {
                ask(s, &Request::CancelSession)?;
            }
            login(s, user, &password)
        });
        match out {
            Ok(out) => {
                self.ready = out.verdict == Verdict::Ok;
                out
            }
            Err(err) => {
                self.stream = None;
                Outcome::error(format!("greetd: {err}"))
            }
        }
    }

    fn start(&mut self, cmd: Vec<String>, env: Vec<String>) -> Result<(), String> {
        self.ready = false;
        let s = self.connect().map_err(|e| format!("greetd: {e}"))?;
        match ask(s, &Request::StartSession { cmd, env }).map_err(|e| format!("greetd: {e}"))? {
            Response::Success => Ok(()),
            Response::Error { description, .. } => Err(description),
            Response::AuthMessage { auth_message, .. } => Err(format!("greetd still asks: {auth_message}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn frames_are_a_native_length_and_json() {
        let mut out = Vec::new();
        send(&mut out, &Request::CreateSession { username: "me" }).unwrap();
        let json = br#"{"type":"create_session","username":"me"}"#;
        assert_eq!(&out[..4], &(json.len() as u32).to_ne_bytes());
        assert_eq!(&out[4..], json);
        let mut cur = io::Cursor::new([&(17u32).to_ne_bytes()[..], br#"{"type":"success"}"#].concat());
        // 17 bytes is one short of the JSON: a broken frame is an error, not a guess.
        assert!(receive(&mut cur).is_err());
        let msg = br#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#;
        let mut cur = io::Cursor::new([&(msg.len() as u32).to_ne_bytes()[..], msg].concat());
        assert_eq!(receive(&mut cur).unwrap(), Response::AuthMessage { auth_message_type: AuthMessageType::Secret, auth_message: "Password: ".into() });
        let mut huge = io::Cursor::new((MAX_FRAME + 1).to_ne_bytes().to_vec());
        assert!(receive(&mut huge).is_err());
    }

    /// A stand-in greetd on one end of a socket pair: asks for the
    /// password, passes `right`, then takes a start_session.
    fn fake_greetd(mut s: UnixStream, right: &'static str) -> thread::JoinHandle<Vec<String>> {
        thread::spawn(move || {
            let mut seen = Vec::new();
            let reply = |s: &mut UnixStream, json: &str| {
                s.write_all(&(json.len() as u32).to_ne_bytes()).unwrap();
                s.write_all(json.as_bytes()).unwrap();
            };
            loop {
                let mut len = [0u8; 4];
                if s.read_exact(&mut len).is_err() {
                    return seen;
                }
                let mut body = vec![0u8; u32::from_ne_bytes(len) as usize];
                s.read_exact(&mut body).unwrap();
                let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let kind = v["type"].as_str().unwrap().to_owned();
                seen.push(kind.clone());
                match kind.as_str() {
                    "create_session" => reply(&mut s, r#"{"type":"auth_message","auth_message_type":"info","auth_message":"Welcome"}"#),
                    "post_auth_message_response" if v["response"].is_null() => {
                        reply(&mut s, r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#)
                    }
                    "post_auth_message_response" if v["response"] == right => reply(&mut s, r#"{"type":"success"}"#),
                    "post_auth_message_response" => reply(&mut s, r#"{"type":"error","error_type":"auth_error","description":"pam_authenticate: AUTH_ERR"}"#),
                    "start_session" => {
                        assert_eq!(v["cmd"][0], "/usr/local/bin/novaos");
                        reply(&mut s, r#"{"type":"success"}"#)
                    }
                    _ => reply(&mut s, r#"{"type":"success"}"#),
                }
            }
        })
    }

    #[test]
    fn a_login_answers_the_hidden_question_with_the_password() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let greetd = fake_greetd(theirs, "hunter2");
        let mut g = Greetd { stream: Some(ours), ready: false };
        let wrong = g.check("me", Secret::from("nope".to_owned()));
        assert_eq!(wrong.verdict, Verdict::Denied);
        assert_eq!(wrong.said, vec!["Welcome"]);
        let right = g.check("me", Secret::from("hunter2".to_owned()));
        assert_eq!(right.verdict, Verdict::Ok);
        // The screen let that answer go (Esc): the next check cancels the session greetd holds.
        assert_eq!(g.check("me", Secret::from("hunter2".to_owned())).verdict, Verdict::Ok);
        g.start(vec!["/usr/local/bin/novaos".into()], vec!["NOVA_LOGIN=greeter".into()]).unwrap();
        drop(g);
        let seen = greetd.join().unwrap();
        assert_eq!(
            seen,
            [
                "create_session",
                "post_auth_message_response",
                "post_auth_message_response",
                "cancel_session",
                "create_session",
                "post_auth_message_response",
                "post_auth_message_response",
                "cancel_session",
                "create_session",
                "post_auth_message_response",
                "post_auth_message_response",
                "start_session"
            ],
            "a failed login is cancelled before the next"
        );
    }

    #[test]
    fn no_greetd_is_an_error() {
        let mut g = Greetd::default();
        std::env::remove_var("GREETD_SOCK");
        assert!(matches!(g.check("me", Secret::from("x".to_owned())).verdict, Verdict::Error(_)));
    }
}
