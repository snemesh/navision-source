// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The capsule in the composer's talk line (#1699, `docs/design/brain-heard`):
//! the user's own words where the line's help was — violet with the
//! microphone's bars while they are heard (the settled words in the text's
//! colour, the tail the engine may still change paler, the newest end kept
//! when they do not fit), green with a check once the phrase is said and
//! until the chat shows it (the agent's words end first), «+N» for more said
//! phrases still on the way. The phase's dot and word stay left of it. A
//! phrase taken for the speakers' echo shows grey with a speaker, not sent (#1115).

use super::B;
use crate::words::talk as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::talk::caption::Shown;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle, TextStyle};

const HEIGHT: f32 = 26.0;
const PAD: f32 = 10.0;
const GLYPH: f32 = 14.0;
/// Between the glyph and the words, and the capsule and «+N».
const GAP: f32 = 7.0;
/// The narrowest capsule worth drawing: less, and the line keeps its help.
const LEAST: f32 = 90.0;

/// The capsule in the room `x..x + w` of the line at `y`, `h` high, when
/// there are words to show and room for them: true when drawn.
pub(super) fn capsule(b: &mut B, app: &BrainApp, x: f32, y: f32, w: f32, h: f32, m: &mut dyn Measure) -> bool {
    let Some(shown) = app.talk.caption.shown() else { return false };
    let more = match shown {
        Shown::Hearing { waiting, .. } => waiting,
        Shown::Accepted { more, .. } => more,
        Shown::Echo { .. } => 0,
    };
    let badge = b.ts(11.5, 650, b.theme.accent.agent_from);
    let count = (more > 0).then(|| w::more_said(more));
    let badge_w = count.as_ref().map_or(0.0, |c| m.text_width(c, &badge) + 14.0 + GAP);
    let room = w - badge_w;
    if room < LEAST {
        return false;
    }
    let (ok, label) = match shown {
        Shown::Hearing { settled, tail, .. } => (false, w::heard_now(&format!("{settled}{tail}"))),
        Shown::Accepted { text, .. } => (true, w::heard_sent(text)),
        Shown::Echo { text } => (false, w::heard_echo(text)),
    };
    let echo = matches!(shown, Shown::Echo { .. });
    let accent = &b.theme.accent;
    let (ink, alpha) = if echo {
        (b.text2(), if b.dark { 0.14 } else { 0.08 })
    } else if ok { (accent.success, if b.dark { 0.14 } else { 0.11 }) } else { (accent.agent_from, if b.dark { 0.18 } else { 0.10 }) };
    let fill = ink.with_alpha(alpha);
    let ts = b.ts(13.5, 400, b.text1());
    let text_room = room - 2.0 * PAD - GLYPH - GAP;
    // As wide as its words, up to the room.
    let words_w = match shown {
        Shown::Hearing { settled, tail, .. } => m.text_width(&format!("{settled}{tail}"), &ts),
        Shown::Accepted { text, .. } => m.text_width(text, &ts),
        Shown::Echo { .. } => m.text_width(&label, &ts),
    };
    let cw = (2.0 * PAD + GLYPH + GAP + words_w.min(text_room)).min(room);
    let r = RectF::new(x, y + (h - HEIGHT) / 2.0, cw, HEIGHT);
    b.plate("talk-capsule", r, PlateStyle::fill(HEIGHT / 2.0, fill, fill));
    let glyph = RectF::new(r.x + PAD, r.y + (HEIGHT - GLYPH) / 2.0, GLYPH, GLYPH);
    if echo {
        b.icon(glyph, Icon::Volume, ink);
    } else if ok {
        b.icon(glyph, Icon::Check, ink);
    } else {
        super::talk::bars(b, glyph, app.talk.state.level, accent.success);
    }
    let tx = glyph.x + GLYPH + GAP;
    match shown {
        Shown::Hearing { settled, tail, .. } => {
            let pale = b.ts(13.5, 400, b.p.text_tertiary);
            words(b, (tx, r.y, text_room), settled, tail, (ts, pale), m);
        }
        Shown::Accepted { text, .. } => b.line(tx, r.y, HEIGHT, m.ellipsize(text, text_room, &ts), ts),
        Shown::Echo { .. } => {
            let grey = b.ts(13.5, 400, b.text2());
            b.line(tx, r.y, HEIGHT, m.ellipsize(&label, text_room, &grey), grey);
        }
    }
    b.tell(r, label);
    if let Some(count) = count {
        let bw = badge_w - GAP;
        let at = RectF::new(r.x + r.w + GAP, y + (h - 18.0) / 2.0, bw, 18.0);
        let soft = accent.agent_from.with_alpha(if b.dark { 0.18 } else { 0.12 });
        b.plate("talk-capsule-more", at, PlateStyle::fill(9.0, soft, soft));
        b.line(at.x + 7.0, at.y, at.h, count, badge);
    }
    true
}

/// `settled` then `tail` from `x` on the line at `y`, in `room`: when they do not fit, their
/// end is kept — the newest words are what tells the user they are heard.
fn words(b: &mut B, (x, y, room): (f32, f32, f32), settled: &str, tail: &str, (ts, pale): (TextStyle, TextStyle), m: &mut dyn Measure) {
    let tail_w = m.text_width(tail, &pale);
    if tail_w >= room {
        b.line(x, y, HEIGHT, keep_end(tail, room, &pale, m), pale);
        return;
    }
    let settled = keep_end(settled, room - tail_w, &ts, m);
    let sw = m.text_width(&settled, &ts);
    b.line(x, y, HEIGHT, settled, ts);
    b.line(x + sw, y, HEIGHT, tail, pale);
}

/// The end of `text` that fits `max` wide, after «…» when cut.
fn keep_end(text: &str, max: f32, style: &TextStyle, m: &mut dyn Measure) -> String {
    if m.text_width(text, style) <= max {
        return text.to_string();
    }
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    // The fewest dropped chars whose rest fits: a search, not a walk, for a long phrase.
    let (mut lo, mut hi) = (0, starts.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if m.text_width(&format!("…{}", &text[starts[mid]..]), style) <= max {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    starts.get(lo).map_or_else(String::new, |&at| format!("…{}", text[at..].trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    #[test]
    fn a_long_phrase_keeps_its_newest_words() {
        let st = TextStyle { size: 10.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let mut m = Mono;
        assert_eq!(keep_end("короткая", 100.0, &st, &mut m), "короткая", "fits: as it is");
        let cut = keep_end("и ещё посмотри почему упал тот же тест", 60.0, &st, &mut m);
        assert!(cut.starts_with('…') && cut.ends_with("тот же тест"), "{cut}");
        assert!(m.text_width(&cut, &st) <= 60.0);
        assert_eq!(keep_end("слово", 2.0, &st, &mut m), "", "no room: nothing, never half a letter");
    }
}
