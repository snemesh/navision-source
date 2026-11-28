// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::exchange::Exchange;

fn cb(name: &str) -> Callback {
    Callback { name: name.into(), path: "/org/gnome/keyring/Prompt/p1".into() }
}

fn secret(s: &str) -> Zeroizing<String> {
    Zeroizing::new(s.to_string())
}

fn unlock() -> Changes {
    Changes::all(Props { title: "Unlock Keyring".into(), description: "An application wants access to the keyring “Login”".into(), ..Props::default() })
}

/// Begins for `to`; returns the prompter's public half.
fn begun(p: &mut Prompter, to: &Callback) -> String {
    match &p.begin(to.clone()).unwrap()[..] {
        [Out::Ready { reply: Reply::None, exchange, to: t }] if t == to => exchange.clone(),
        other => panic!("{other:?}"),
    }
}

fn shown_id(out: &[Out]) -> u64 {
    match out {
        [Out::Show { id, .. }] => *id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_password_goes_back_sealed_and_stop_closes_the_dialog() {
    let mut p = Prompter::default();
    let to = cb(":1.5");
    let theirs_public = begun(&mut p, &to);
    let mut caller = Exchange::new().unwrap();
    caller.receive(&theirs_public).unwrap();
    let id = shown_id(&p.perform(&to, "password", unlock(), &caller.begin()).unwrap());
    let out = p.answer(id, secret("pw"));
    assert!(matches!(&out[..], [Out::Ready { reply: Reply::Yes { strength: 1 }, exchange, .. }] if exchange.contains("secret=")), "{out:?}");
    let out = p.stop(&to).unwrap();
    assert_eq!(out, vec![Out::Close { id }, Out::Done { to }]);
    assert!(p.idle());
}

#[test]
fn a_wrong_password_keeps_the_dialog_and_says_the_daemons_warning() {
    let mut p = Prompter::default();
    let to = cb(":1.5");
    begun(&mut p, &to);
    let caller = Exchange::new().unwrap();
    let id = shown_id(&p.perform(&to, "password", unlock(), &caller.begin()).unwrap());
    p.answer(id, secret("wrong"));
    let warning = "The unlock password was incorrect".to_string();
    let out = p.perform(&to, "password", Changes::all(Props { warning: warning.clone(), ..Props::default() }), &caller.begin()).unwrap();
    assert_eq!(out, vec![Out::Retry { id, message: warning }]);
}

#[test]
fn a_cancel_says_no_and_the_next_request_shows_the_dialog_again() {
    let mut p = Prompter::default();
    let to = cb(":1.5");
    begun(&mut p, &to);
    let caller = Exchange::new().unwrap();
    let id = shown_id(&p.perform(&to, "password", unlock(), &caller.begin()).unwrap());
    let out = p.dismiss(id);
    assert!(matches!(&out[..], [Out::Close { id: i }, Out::Ready { reply: Reply::No, exchange, .. }] if *i == id && !exchange.contains("secret=")), "{out:?}");
    p.stop(&to).unwrap();
    // The daemon's next request is a new prompt, and the dialog comes back.
    begun(&mut p, &to);
    let next = shown_id(&p.perform(&to, "password", unlock(), &caller.begin()).unwrap());
    assert_ne!(next, id);
}

#[test]
fn prompts_take_turns_and_a_vanished_caller_lets_the_next_one_in() {
    let mut p = Prompter::default();
    let (a, b) = (cb(":1.5"), cb(":1.9"));
    begun(&mut p, &a);
    assert_eq!(p.begin(b.clone()).unwrap(), vec![], "b waits");
    let caller = Exchange::new().unwrap();
    let id = shown_id(&p.perform(&a, "password", unlock(), &caller.begin()).unwrap());
    assert_eq!(p.perform(&b, "password", unlock(), &caller.begin()), Err(Refused::NotBegun));
    let out = p.vanished(":1.5").unwrap();
    assert!(matches!(&out[..], [Out::Close { id: i }, Out::Ready { to, reply: Reply::None, .. }] if *i == id && *to == b), "{out:?}");
}

#[test]
fn a_new_password_is_asked_twice() {
    let mut p = Prompter::default();
    let to = cb(":1.5");
    begun(&mut p, &to);
    let caller = Exchange::new().unwrap();
    let new = Changes::all(Props { password_new: true, ..Props::default() });
    let id = shown_id(&p.perform(&to, "password", new, &caller.begin()).unwrap());
    assert_eq!(p.answer(id, secret("one")), vec![Out::Retry { id, message: "Повторите пароль".into() }]);
    assert_eq!(p.answer(id, secret("two")), vec![Out::Retry { id, message: "Пароли не совпадают".into() }]);
    assert_eq!(p.answer(id, secret("one")), vec![Out::Retry { id, message: "Повторите пароль".into() }]);
    assert!(matches!(&p.answer(id, secret("one"))[..], [Out::Ready { reply: Reply::Yes { strength: 1 }, .. }]));
}

#[test]
fn a_confirm_is_answered_no_without_a_dialog() {
    let mut p = Prompter::default();
    let to = cb(":1.5");
    begun(&mut p, &to);
    let caller = Exchange::new().unwrap();
    let out = p.perform(&to, "confirm", Changes::default(), &caller.begin()).unwrap();
    assert!(matches!(&out[..], [Out::Ready { reply: Reply::No, .. }]), "{out:?}");
}

#[test]
fn bad_calls_are_refused() {
    let mut p = Prompter::default();
    let to = cb(":1.5");
    let caller = Exchange::new().unwrap();
    assert_eq!(p.perform(&to, "password", unlock(), &caller.begin()), Err(Refused::NotBegun));
    begun(&mut p, &to);
    assert_eq!(p.perform(&to, "dance", unlock(), &caller.begin()), Err(Refused::BadType));
    assert_eq!(p.perform(&to, "password", unlock(), "nonsense"), Err(Refused::BadExchange));
    p.perform(&to, "password", unlock(), &caller.begin()).unwrap();
    assert_eq!(p.perform(&to, "password", unlock(), &caller.begin()), Err(Refused::Busy));
    // An answer for a dialog that is not asking is dropped.
    assert_eq!(p.answer(99, secret("x")), vec![]);
}
