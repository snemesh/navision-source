// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A cloud session's page in the transcript's place: a card with its cloud,
//! title, folder and how long ago it was started, whether it runs or
//! still starts, what the cloud is to it, and «Открыть на claude.ai»,
//! «Забрать сюда», «Убрать из списка»; under it what was said from here,
//! each with whether it went. The composer under the page tells it more.
//! Nothing here moves: the page draws when what it shows changes.

use super::CloudAction;
use crate::ui::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::cloud::{Sent, State, Task};
use nova_brain::words::cloud as w;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};
use nova_theme::Color;

/// The sky of the cloud's circle, as the spark's violet is the Помощник's.
pub(crate) const SKY: (u32, u32) = (0x8CC8FF, 0x4A8FE8);
const ORB: f32 = 40.0;
const NOTE: f32 = 26.0;
/// A message from here: at most this many lines of it.
const SAID_LINES: usize = 3;

/// The page of `t` in `view`; `now`: Unix ms.
pub(in crate::ui) fn page(b: &mut B, t: &Task, view: RectF, now: i64, m: &mut dyn Measure) {
    b.hit(view, BrainAction::Transcript);
    let w = (view.w - 2.0 * g::PAD).min(g::MAX_TEXT);
    let x = view.x + (view.w - w) / 2.0;
    let mut y = view.y + 20.0;
    let ss = b.ts(12.5, 400, b.text2());
    let about = nova_paint::wrap::ranges(w::about(), w - 32.0, &ss, m);
    let linked = t.session.is_some();
    // Not linked yet: a line under the buttons says where the link shows.
    let note = if t.state() == State::Starting { NOTE } else { 0.0 };
    let card_h = 16.0 + ORB + 12.0 + about.len() as f32 * 18.0 + 14.0 + Size::M.height() + note + 16.0;
    let card = RectF::new(x, y, w, card_h);
    b.frost("cloud-card", card, 16.0);
    let orb = RectF::new(x + 16.0, y + 16.0, ORB, ORB);
    b.gradient("cloud-orb", orb, SKY);
    b.icon(RectF::new(orb.x + 10.0, orb.y + 10.0, 20.0, 20.0), Icon::Cloud, Color::WHITE);
    // Whether it runs: a soft pill at the card's right.
    let tone = match t.state() {
        State::Running => b.theme.accent.success,
        State::Starting => b.theme.accent.warning,
        State::Failed => b.theme.accent.danger,
    };
    let word = t.said_state();
    let ps = b.ts(11.5, 600, tone);
    let pw = m.text_width(word, &ps) + 20.0;
    let pill = RectF::new(card.x + card.w - 16.0 - pw, orb.y + 2.0, pw, 22.0);
    let soft = tone.with_alpha(if b.dark { 0.18 } else { 0.12 });
    b.plate("cloud-state", pill, PlateStyle::fill(11.0, soft, soft));
    b.line(pill.x + 10.0, pill.y, pill.h, word, ps);
    let tx = orb.x + ORB + 12.0;
    let room = pill.x - 10.0 - tx;
    let ts = b.ts(16.0, 600, b.text1());
    b.line(tx, orb.y - 1.0, 22.0, m.ellipsize(&t.title, room, &ts), ts);
    let ago = crate::ui::sidebar::history::ago(now - t.started);
    let from = format!("{} · {} · {ago}", w::from_folder(&nova_paths::xdg::tilde(&t.folder)), w::site());
    let qs = b.ts(12.5, 400, b.p.text_tertiary);
    b.line(tx, orb.y + 21.0, 18.0, m.ellipsize(&from, room, &qs), qs);
    y = orb.y + ORB + 12.0;
    for r in about {
        b.line(x + 16.0, y, 18.0, w::about()[r].trim(), ss);
        y += 18.0;
    }
    y += 14.0;
    let key = t.key;
    let web = Button::new(w::open_web(), Size::M).icon(Icon::Globe).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(!linked);
    let mut bx = x + 16.0;
    bx += b.button("cloud-web", bx, y, web, BrainAction::Cloud(CloudAction::Web(key)), m) + 8.0;
    let take = Button::new(w::take_here(), Size::M).icon(Icon::Download).disabled(!linked);
    b.button("cloud-take", bx, y, take, BrainAction::Cloud(CloudAction::Teleport(key)), m);
    let forget = Button::new(w::forget(), Size::M).icon(Icon::Trash);
    let fw = forget.width(m);
    b.button("cloud-forget", card.x + card.w - 16.0 - fw, y, forget, BrainAction::Cloud(CloudAction::Forget(key)), m);
    if t.state() == State::Starting {
        let ns = b.ts(12.0, 400, b.p.text_tertiary);
        b.line(x + 18.0, y + Size::M.height() + 6.0, NOTE - 6.0, m.ellipsize(w::no_link(), w - 36.0, &ns), ns);
    }
    y = card.y + card.h + 22.0;
    said(b, t, RectF::new(x, y, w, view.y + view.h - y - 12.0), now, m);
}

/// What was said from here, the latest last, as many as `r` holds (the
/// latest kept).
fn said(b: &mut B, t: &Task, r: RectF, now: i64, m: &mut dyn Measure) {
    if t.said.is_empty() || r.h < 60.0 {
        return;
    }
    let hs = b.ts(12.0, 600, b.p.text_tertiary);
    b.line(r.x + 2.0, r.y, 22.0, w::said(), hs);
    let st = b.ts(13.5, 400, b.text1());
    let lines: Vec<Vec<String>> = t
        .said
        .iter()
        .map(|s| {
            let text = s.text.trim();
            let mut out: Vec<String> = Vec::new();
            for l in text.lines() {
                out.extend(nova_paint::wrap::ranges(l, r.w - 120.0, &st, m).into_iter().map(|range| l[range].trim().to_string()));
            }
            if out.len() > SAID_LINES {
                out.truncate(SAID_LINES);
                if let Some(last) = out.last_mut() {
                    last.push('…');
                }
            }
            out
        })
        .collect();
    let height = |n: usize| 12.0 + n as f32 * 20.0 + 18.0 + 10.0;
    // The latest that fit under the caption.
    let mut room = r.h - 28.0;
    let mut first = t.said.len();
    while first > 0 && room >= height(lines[first - 1].len()) + 8.0 {
        first -= 1;
        room -= height(lines[first].len()) + 8.0;
    }
    let mut y = r.y + 28.0;
    for (s, text) in t.said[first..].iter().zip(&lines[first..]) {
        let h = height(text.len());
        let widest = text.iter().map(|l| m.text_width(l, &st)).fold(0.0, f32::max);
        let bw = (widest + 32.0).clamp(160.0, r.w - 80.0);
        // A message of the user's: a bubble at the right, as the chat's.
        let bubble = RectF::new(r.x + r.w - bw, y, bw, h);
        let fill = b.theme.accent.nova.with_alpha(if b.dark { 0.22 } else { 0.12 });
        b.plate("cloud-said", bubble, PlateStyle::fill(14.0, fill, fill));
        let mut ly = bubble.y + 10.0;
        for l in text {
            b.line(bubble.x + 16.0, ly, 20.0, m.ellipsize(l, bw - 32.0, &st), st);
            ly += 20.0;
        }
        let (word, ink) = match &s.sent {
            Sent::Sent => (w::sent().to_string(), b.p.text_tertiary),
            Sent::Sending => (w::sending().to_string(), b.p.text_tertiary),
            Sent::Failed(why) => (w::not_sent(why), b.theme.accent.danger),
        };
        let note = format!("{} · {word}", crate::ui::sidebar::history::ago(now - s.at));
        let ns = b.ts(11.5, 400, ink);
        b.line(bubble.x + 16.0, ly + 1.0, 16.0, m.ellipsize(&note, bw - 32.0, &ns), ns);
        y += h + 8.0;
    }
}
