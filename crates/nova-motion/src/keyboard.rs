// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keyboard gestures: typing text with human rhythm and typos, and key combos.

use crate::layout::neighbours;
use crate::timeline::Timeline;
use crate::{Action, Profile, Rng, Step};

const MODIFIERS: [&str; 4] = ["ctrl", "shift", "alt", "super"];

/// Type `text` key by key. Faster inside words, slower after spaces and
/// punctuation; with `typo_rate` > 0 a neighbouring key is sometimes hit first
/// and erased with Backspace. `\n` is Enter and `\t` is Tab.
pub fn type_text(text: &str, p: &Profile, rng: &mut Rng) -> Vec<Step> {
    let mut tl = Timeline::new(p.instant);
    let mut prev: Option<char> = None;
    for c in text.chars() {
        if let Some(prev) = prev {
            tl.wait(gap(prev, c, p, rng));
        }
        let near = neighbours(c);
        if !p.instant && !near.is_empty() && rng.chance(p.typo_rate) {
            let wrong = near[(rng.unit() * near.len() as f64) as usize % near.len()];
            tap(
                &mut tl,
                Action::Char(wrong, true),
                Action::Char(wrong, false),
                p,
                rng,
            );
            tl.wait(rng.range(150.0, 400.0) * p.speed);
            let bs = |down| Action::Key("backspace".into(), down);
            tap(&mut tl, bs(true), bs(false), p, rng);
            tl.wait(p.key_ms * rng.range(0.8, 1.4));
        }
        let (down, up) = match c {
            '\n' => (
                Action::Key("enter".into(), true),
                Action::Key("enter".into(), false),
            ),
            '\t' => (
                Action::Key("tab".into(), true),
                Action::Key("tab".into(), false),
            ),
            c => (Action::Char(c, true), Action::Char(c, false)),
        };
        tap(&mut tl, down, up, p, rng);
        prev = Some(c);
    }
    tl.finish()
}

/// Press a combo like `ctrl+shift+t`: keys go down in the given order and come
/// up in reverse. Names are lower-cased and common aliases normalised.
pub fn press_keys(combo: &str, p: &Profile, rng: &mut Rng) -> Vec<Step> {
    let mut keys: Vec<String> = combo
        .split('+')
        .map(key_name)
        .filter(|k| !k.is_empty())
        .collect();
    // Modifiers first, as fingers do, keeping the order they were written in.
    keys.sort_by_key(|k| !MODIFIERS.contains(&k.as_str()));
    let mut tl = Timeline::new(p.instant);
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            tl.wait(rng.range(25.0, 70.0) * p.speed);
        }
        tl.push(Action::Key(k.clone(), true));
    }
    if !keys.is_empty() {
        tl.wait(rng.within(p.key_hold_ms));
    }
    for (i, k) in keys.iter().rev().enumerate() {
        if i > 0 {
            tl.wait(rng.range(15.0, 50.0) * p.speed);
        }
        tl.push(Action::Key(k.clone(), false));
    }
    tl.finish()
}

fn key_name(raw: &str) -> String {
    let k = raw.trim().to_lowercase();
    match k.as_str() {
        "control" | "ctl" => "ctrl",
        "cmd" | "command" | "meta" | "win" | "super" | "logo" => "super",
        "option" | "opt" => "alt",
        "esc" => "escape",
        "return" => "enter",
        "del" => "delete",
        "bksp" => "backspace",
        "space" | "spacebar" => "space",
        _ => return k,
    }
    .to_string()
}

fn tap(tl: &mut Timeline, down: Action, up: Action, p: &Profile, rng: &mut Rng) {
    tl.push(down);
    tl.wait(rng.within(p.key_hold_ms));
    tl.push(up);
}

/// Gap between releasing `prev` and pressing `next`, ms.
fn gap(prev: char, next: char, p: &Profile, rng: &mut Rng) -> f64 {
    let mut ms = p.key_ms * (1.0 + 0.35 * rng.gauss()).max(0.35);
    if prev.is_alphanumeric() && next.is_alphanumeric() {
        ms *= 0.8;
    }
    if prev.is_whitespace() {
        ms += p.word_pause_ms * rng.range(0.5, 1.5);
    }
    if ".,!?;:".contains(prev) {
        ms += p.punct_pause_ms * rng.range(0.5, 1.5);
    }
    if next.is_uppercase() {
        ms += 0.3 * p.key_ms;
    }
    ms
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Replay steps into the text they produce, checking every key goes down then up.
    fn replay(steps: &[Step]) -> String {
        let mut out = String::new();
        let mut held: Option<Action> = None;
        for s in steps {
            match &s.action {
                Action::Char(c, true) => {
                    assert!(held.is_none(), "two keys down");
                    held = Some(Action::Char(*c, false));
                }
                Action::Key(k, true) => {
                    assert!(held.is_none(), "two keys down");
                    held = Some(Action::Key(k.clone(), false));
                }
                up => {
                    assert_eq!(held.take().as_ref(), Some(up), "unmatched release");
                    match up {
                        Action::Char(c, false) => out.push(*c),
                        Action::Key(k, false) if k == "backspace" => {
                            out.pop();
                        }
                        Action::Key(k, false) if k == "enter" => out.push('\n'),
                        Action::Key(k, false) if k == "tab" => out.push('\t'),
                        other => panic!("unexpected {other:?}"),
                    }
                }
            }
        }
        assert!(held.is_none(), "key left down");
        out
    }

    const TEXT: &str = "Hello, world! Привет, мир.\nSecond\tline 42";

    #[test]
    fn typing_reconstructs_text_with_and_without_typos() {
        for seed in 0..30 {
            let clean = type_text(TEXT, &Profile::normal(), &mut Rng::new(seed));
            assert_eq!(replay(&clean), TEXT);
            assert!(!clean
                .iter()
                .any(|s| s.action == Action::Key("backspace".into(), true)));
            let sloppy = type_text(
                TEXT,
                &Profile::normal().with_typos(0.2),
                &mut Rng::new(seed),
            );
            assert_eq!(replay(&sloppy), TEXT);
            for w in sloppy.windows(2) {
                assert!(w[1].at > w[0].at);
            }
        }
        let typos = type_text(TEXT, &Profile::normal().with_typos(0.5), &mut Rng::new(1));
        assert!(typos
            .iter()
            .any(|s| s.action == Action::Key("backspace".into(), true)));
    }

    #[test]
    fn rhythm_is_uneven_and_pauses_after_punctuation() {
        let steps = type_text(
            "abcdefghij. klmnopqrst",
            &Profile::normal(),
            &mut Rng::new(3),
        );
        let downs: Vec<f64> = steps
            .iter()
            .filter(|s| matches!(s.action, Action::Char(_, true)))
            .map(|s| s.at.as_secs_f64() * 1000.0)
            .collect();
        let gaps: Vec<f64> = downs.windows(2).map(|w| w[1] - w[0]).collect();
        let inside: f64 = gaps[..9].iter().sum::<f64>() / 9.0;
        assert!(
            gaps[10] > inside * 1.5,
            "after '.' {} vs {inside}",
            gaps[10]
        );
        assert!(
            gaps[..9].iter().any(|g| (g - gaps[0]).abs() > 5.0),
            "robotic rhythm"
        );
    }

    #[test]
    fn instant_typing_is_all_at_once() {
        let steps = type_text("ok", &Profile::instant().with_typos(1.0), &mut Rng::new(1));
        assert_eq!(replay(&steps), "ok");
        assert_eq!(steps.len(), 4);
        assert!(steps.iter().all(|s| s.at.is_zero()));
    }

    #[test]
    fn combo_down_in_order_up_in_reverse() {
        let steps = press_keys("Control+Shift+T", &Profile::normal(), &mut Rng::new(1));
        let k = |name: &str, down| Action::Key(name.into(), down);
        let actions: Vec<_> = steps.iter().map(|s| s.action.clone()).collect();
        assert_eq!(
            actions,
            [
                k("ctrl", true),
                k("shift", true),
                k("t", true),
                k("t", false),
                k("shift", false),
                k("ctrl", false)
            ]
        );
        for w in steps.windows(2) {
            assert!(w[1].at > w[0].at);
        }
        let tail = press_keys("t+super", &Profile::normal(), &mut Rng::new(1));
        assert_eq!(tail[0].action, k("super", true));
        assert!(press_keys(" ", &Profile::normal(), &mut Rng::new(1)).is_empty());
    }
}
