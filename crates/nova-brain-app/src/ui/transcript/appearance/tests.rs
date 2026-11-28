// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Deterministic paint/intake tests: no sleeps, GPU or service required.
use super::*;
use crate::{select::Join, ui::md::{Env, Styles}};
use nova_paint::TextStyle;
use nova_theme::Color;
use std::{collections::HashSet, time::Duration};

struct Mono;
impl Measure for Mono {
    fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 { text.graphemes(true).count() as f32 * 10.0 }
}
fn style() -> TextStyle {
    TextStyle { size: 14.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
}
fn choice(effect: TextEffect) -> TextAppearance { TextAppearance { effect, duration_ms: 650 } }
fn laid(source: &str, width: f32, seq: u64) -> Arc<md::Laid> {
    let expanded = HashSet::new();
    let styles = Styles { body: style(), k: 1.0, muted: Color::WHITE, link: Color::WHITE, dark: false };
    let env = Env { styles, expanded: &expanded, cwd: "/", scale: 1.0 };
    Arc::new(md::lay(&nova_brain::markdown::parse(source), (1, seq), width, &env, None, &mut Mono))
}
fn line(text: &str) -> Line { Line::plain((1, 0), (0.0, 0.0, 22.0), text, style(), Join::Para) }
fn prim(text: &str) -> Prim { Prim::Text { pos: (0.0, 1.9), text: text.into(), style: style() } }
fn paint(a: &mut Appearance, text: &str, view: RectF) -> Vec<Prim> {
    let l = laid(text, 1000.0, 1);
    a.observe(1, &l);
    let mut out = vec![prim(text)];
    a.paint(&mut out, 0, &[line(text)], view, &mut Mono);
    out
}
/// The bytes a tail's births cover together (paced units are contiguous).
fn covered(births: &[Birth]) -> std::ops::Range<usize> {
    assert!(births.windows(2).all(|w| w[0].bytes.end == w[1].bytes.start && w[0].at <= w[1].at), "in order, no gaps");
    births.first().unwrap().bytes.start..births.last().unwrap().bytes.end
}
fn view() -> RectF { RectF::new(0.0, 0.0, 1000.0, 100.0) }
fn state(now: Instant, effect: TextEffect) -> Appearance {
    let mut a = Appearance::default();
    a.frame(Some(1), now, choice(effect), true);
    a
}

#[test]
fn manually_edited_duration_cannot_leave_a_tail_animating_for_days() {
    let now = Instant::now();
    let mut a = Appearance::default();
    let choice = TextAppearance { effect: TextEffect::Fog, duration_ms: u32::MAX };
    a.frame(Some(1), now, choice, true);
    a.receive(1, "new", true, now);
    assert_eq!(a.last.as_ref().unwrap().births[0].look.duration_ms, 1500);
    // The last paced unit is born within LAG of its arrival, then lives 1.5 s.
    a.frame(Some(1), now + pace::LAG + Duration::from_millis(1501), choice, true);
    assert!(a.active.is_empty());
    assert!(!a.moving());
}

#[test]
fn history_is_sharp_and_a_same_seq_live_tail_keeps_its_own_age() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "old", false, now);
    assert_eq!(paint(&mut a, "old", view()), vec![prim("old")]);
    assert!(!a.moving());
    a.receive(1, "old new", true, now);
    // Not born yet, nothing drawn of it: the old part alone, frames still come.
    assert!(paint(&mut a, "old new", view()).iter().all(|p| !matches!(p, Prim::TextEffect { blur } if *blur > 0.0)));
    assert!(a.moving());
    a.frame(Some(1), now + Duration::from_millis(1), choice(TextEffect::Fog), true);
    let out = paint(&mut a, "old new", view());
    assert!(a.moving());
    assert!(out.iter().any(|p| matches!(p, Prim::TextEffect { blur } if *blur > 8.9)));
    assert!(out.iter().any(|p| matches!(p, Prim::Opacity(alpha) if *alpha < 0.01)));
    assert!(out.iter().filter_map(|p| if let Prim::Text { text, style: s, .. } = p { Some((text, s)) } else { None })
        .all(|(text, s)| text == "old new" && *s == style()), "all passes retain the entire shaped run");
    a.frame(Some(1), now + Duration::from_millis(325), choice(TextEffect::Fog), true);
    let out = paint(&mut a, "old new", view());
    assert!(out.iter().any(|p| matches!(p, Prim::TextEffect { blur } if *blur > 0.0 && *blur < 9.0)));
    a.frame(Some(1), now + pace::LAG + Duration::from_millis(650), choice(TextEffect::Fog), true);
    assert_eq!(paint(&mut a, "old new", view()), vec![prim("old new")]);
    assert!(!a.moving());
    assert!(a.active.is_empty());
}

#[test]
fn each_delta_keeps_its_setting_and_birth() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fade);
    a.receive(1, "a", true, now);
    a.frame(Some(1), now + Duration::from_millis(300), choice(TextEffect::Fog), true);
    a.receive(1, "ab", true, now + Duration::from_millis(300));
    let s = &a.active[&1];
    assert_eq!(s.births.len(), 2);
    assert_eq!((s.births[0].at, s.births[0].look.effect), (now, TextEffect::Fade));
    assert_eq!(s.births[1].look.effect, TextEffect::Fog);
    assert_eq!(s.births[1].progress(now + Duration::from_millis(300)), 0.0);
    let out = paint(&mut a, "ab", view());
    assert!(out.iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "ab")));
}

#[test]
fn off_motion_chat_switch_and_hidden_page_do_not_schedule_frames() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "new", true, now);
    paint(&mut a, "new", view());
    assert!(a.moving());
    // new frame without transcript paint (another page).
    a.frame(Some(1), now, choice(TextEffect::Fog), true);
    assert!(!a.moving());
    a.frame(Some(1), now, choice(TextEffect::Off), true);
    assert_eq!(paint(&mut a, "new", view()), vec![prim("new")]);
    assert!(!a.moving());
    a.frame(Some(1), now, choice(TextEffect::Fog), false);
    a.receive(1, "new tail", true, now);
    assert!(a.active.is_empty());
    a.frame(Some(1), now, choice(TextEffect::Fog), true);
    assert_eq!(paint(&mut a, "new tail", view()), vec![prim("new tail")]);
    a.frame(Some(2), now, choice(TextEffect::Fog), true);
    assert!(a.last.is_none() && a.active.is_empty() && !a.moving());
}

#[test]
fn viewport_tests_the_active_tail_not_merely_the_message() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "old ", false, now);
    a.receive(1, "old new", true, now);
    // Left 20px show only the settled prefix of this same visible row.
    paint(&mut a, "old new", RectF::new(0.0, 0.0, 20.0, 22.0));
    assert!(!a.moving());
    a.frame(Some(1), now, choice(TextEffect::Fog), true);
    paint(&mut a, "old new", RectF::new(40.0, 0.0, 20.0, 22.0));
    assert!(a.moving());
    a.frame(Some(1), now, choice(TextEffect::Fog), true);
    paint(&mut a, "old new", RectF::new(0.0, 100.0, 1000.0, 22.0));
    assert!(!a.moving());
}

#[test]
fn unicode_markdown_and_rewrapping_preserve_identity_and_selection() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    let before = "**cafe\u{301} 👩‍💻** [ссылка](https://example.org)";
    let after = format!("{before}\nновое");
    a.receive(1, before, false, now);
    a.receive(1, &after, true, now);
    let births = a.active[&1].births.clone();
    let l1 = laid(&after, 1000.0, 1);
    let l2 = laid(&after, 80.0, 1);
    a.observe(1, &l1);
    a.observe(1, &l2);
    assert_eq!(a.active[&1].births[0].bytes, births[0].bytes);
    assert_eq!(a.active[&1].births[0].at, births[0].at);
    let gather = |l: &md::Laid| {
        let mut lines = Vec::new();
        for (h, row) in &l.rows { md::selectable(row, 0.0, 0.0, *h, &mut lines); }
        lines.iter().map(|l| identity(&l.text)).collect::<String>()
    };
    assert_eq!(gather(&l1), gather(&l2));
    assert_eq!(gather(&l2), a.active[&1].text);
    let mut lines = Vec::new();
    let mut y = 0.0;
    for (h, row) in &l2.rows {
        md::selectable(row, 0.0, y, *h, &mut lines);
        y += h;
    }
    let mut selection = crate::select::Selection::default();
    selection.lay_out(1, lines, &mut Mono);
    assert!(selection.select_all());
    assert_eq!(selection.text().as_deref(), Some("cafe\u{301} 👩‍💻 ссылка\nновое"));
    // Closing streamed emphasis only restyles old letters.
    let mut b = state(now, TextEffect::Fog);
    b.receive(1, "**old", false, now);
    b.receive(1, "**old** new", true, now);
    assert_eq!(covered(&b.active[&1].births), 3..6);
    // Appending a combining mark/ZWJ must not split the full emitted run.
    let mut c = state(now, TextEffect::Fog);
    c.receive(1, "e", false, now);
    c.receive(1, "e\u{301}", true, now);
    let out = paint(&mut c, "e\u{301}", view());
    assert_eq!(out, vec![prim("e\u{301}")]);
    assert!(!c.moving());
}

#[test]
fn tail_survives_turn_end_expires_while_hidden_and_restores_paint_state() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fade);
    a.receive(1, "answer", true, now);
    // TurnFinished does not touch Appearance: only text intake and time do.
    let l = laid("answer", 1000.0, 1);
    a.observe(1, &l);
    let clip = Some(RectF::new(5.0, 0.0, 50.0, 22.0));
    a.frame(Some(1), now + Duration::from_millis(1), choice(TextEffect::Fade), true);
    let mut out = vec![Prim::Clip(clip), Prim::Opacity(0.6), Prim::TextEffect { blur: 2.0 }, prim("answer")];
    a.paint(&mut out, 3, &[line("answer")], view(), &mut Mono);
    assert!(a.moving());
    assert_eq!(&out[out.len() - 3..], &[Prim::TextEffect { blur: 2.0 }, Prim::Opacity(0.6), Prim::Clip(clip)]);
    a.frame(Some(1), now + pace::LAG + Duration::from_millis(900), choice(TextEffect::Fade), true);
    assert!(!a.moving() && a.active.is_empty());
}

#[test]
fn translated_row_and_existing_clip_use_window_coordinates() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "answer", true, now);
    let l = laid("answer", 1000.0, 1);
    a.observe(1, &l);
    let mut translated = line("answer");
    translated.x = 120.0;
    translated.y = 240.0;
    let p = Prim::Text { pos: (120.0, 241.9), text: "answer".into(), style: style() };
    let viewport = RectF::new(125.0, 245.0, 100.0, 40.0);
    let mut out = vec![Prim::Clip(Some(viewport)), p];
    a.paint(&mut out, 1, &[translated], viewport, &mut Mono);
    assert!(a.moving());
    for cut in out.iter().filter_map(|p| if let Prim::Clip(Some(r)) = p { Some(r) } else { None }) {
        assert!(cut.x >= viewport.x && cut.y >= viewport.y);
        assert!(cut.x + cut.w <= viewport.x + viewport.w && cut.y + cut.h <= viewport.y + viewport.h);
    }
}

#[test]
fn attach_watermark_excludes_paged_history_but_not_same_seq_continuation() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.accept(1, "old completed", Some(8), now);
    a.accept(3, "another old answer", Some(8), now + Duration::from_millis(50));
    a.accept(8, "already writing", Some(8), now + Duration::from_millis(100));
    assert!(a.active.is_empty());
    a.accept(8, "already writing new", Some(8), now + Duration::from_millis(200));
    assert_eq!(covered(&a.active[&8].births), identity("already writing").len()..identity("already writing new").len());
    assert!(a.active[&8].births[0].at >= now + Duration::from_millis(200));
    a.accept(9, "next live message", Some(8), now + Duration::from_millis(300));
    assert!(a.active.contains_key(&8) && a.active.contains_key(&9));
}

#[test]
fn a_long_hidden_stream_drops_expired_births() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    let mut text = String::new();
    for n in 0..100 {
        let at = now + Duration::from_millis(n * 650);
        a.frame(Some(1), at, choice(TextEffect::Fog), true);
        text.push('x');
        a.receive(1, &text, true, at);
        assert_eq!(a.active[&1].births.len(), 1);
        assert_eq!(a.last.as_ref().unwrap().births.len(), 1);
    }
    assert!(!a.moving(), "hidden: intake never requests frames");
}

#[test]
fn closing_a_link_does_not_rebirth_its_previously_literal_label() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "before [label](https://example.org", false, now);
    a.receive(1, "before [label](https://example.org) new", true, now);
    let seen = &a.active[&1];
    let label = seen.text.find("label").unwrap();
    assert!(seen.births.iter().all(|b| b.bytes.end <= label || b.bytes.start >= label + "label".len()));
    let tail = seen.text.find("new").unwrap();
    assert!(seen.births.iter().any(|b| b.bytes.contains(&tail)));
}

#[test]
fn intake_never_rewrites_raw_transcript_or_non_answer_entries() {
    use nova_brain::{Autonomy, Entry, NewChat, Provider};
    let raw = "**cafe\u{301}**\n[link](https://example.org) 👩‍💻";
    let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
    let mut app = BrainApp::new("/nonexistent/appearance-test.sock".into(), chat, nova_app::prints::waker());
    app.current = Some(1);
    app.transcript.push(Entry { seq: 1, at: 0, item: Item::user("user") });
    app.transcript.push(Entry { seq: 2, at: 0, item: Item::Agent { event: Event::Text { id: "m".into(), delta: raw.into() } } });
    app.transcript.push(Entry { seq: 3, at: 0, item: Item::Agent { event: Event::TurnFinished { ok: true, error: None } } });
    let snapshot = serde_json::to_value(&app.transcript).unwrap();
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.received(&app, now, choice(TextEffect::Fog));
    a.observe(2, &laid(raw, 80.0, 2));
    assert_eq!(snapshot, serde_json::to_value(&app.transcript).unwrap());
    assert!(a.active.is_empty() && !a.moving());
    assert_eq!(a.last.as_ref().unwrap().seq, 2);
}

#[test]
fn fog_emits_the_approved_intermediate_opacity_and_blur() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "new", true, now);
    for (micros, alpha, blur) in [(117_000, 0.30, 5.6), (247_000, 0.72, 2.0)] {
        a.frame(Some(1), now + Duration::from_micros(micros), choice(TextEffect::Fog), true);
        let out = paint(&mut a, "new", view());
        assert!(out.iter().any(|p| matches!(p, Prim::Opacity(v) if (*v - alpha).abs() < 0.00001)));
        assert!(out.iter().any(|p| matches!(p, Prim::TextEffect { blur: v } if (*v - blur).abs() < 0.00001)));
    }
}

/// The painter must never ask for a prefix width, even to locate its run.
struct Shaped<'a> {
    text: &'a str,
    stops: &'a [(usize, f32)],
}
impl Measure for Shaped<'_> {
    fn text_width(&mut self, _: &str, _: &TextStyle) -> f32 { panic!("paint must use full-run caret geometry"); }
    fn caret_stops(&mut self, text: &str, _: &TextStyle) -> Vec<(usize, f32)> {
        assert_eq!(text, self.text, "shape the entire original run");
        self.stops.to_vec()
    }
}

fn shaped_tail(old: &str, text: &str, stops: &[(usize, f32)]) -> (Vec<Prim>, bool) {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, old, false, now);
    a.receive(1, text, true, now);
    a.observe(1, &laid(text, 1000.0, 1));
    // Just after the last new unit's birth: it is nearly transparent.
    a.frame(Some(1), a.active.get(&1).map_or(now, |s| s.births.last().unwrap().at) + Duration::from_millis(1), choice(TextEffect::Fog), true);
    let mut out = vec![prim(text)];
    a.paint(&mut out, 0, &[line(text)], view(), &mut Shaped { text, stops });
    (out, a.moving())
}

fn newly_appearing_clip(out: &[Prim]) -> Option<RectF> {
    out.windows(2).find_map(|p| match p {
        [Prim::Clip(Some(r)), Prim::Opacity(alpha)] if *alpha < 0.01 => Some(*r),
        _ => None,
    })
}

#[test]
fn kerning_uses_carets_of_av_instead_of_the_width_of_a() {
    let (out, moving) = shaped_tail("A", "AV", &[(0, 0.0), (1, 8.0), (2, 17.0)]);
    assert!(moving);
    assert_eq!(newly_appearing_clip(&out).unwrap().x, 8.0);
    assert!(out.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text) } else { None }).all(|t| t == "AV"));
}

#[test]
fn a_missing_ligature_caret_keeps_the_shared_old_glyph_sharp() {
    let (out, moving) = shaped_tail("f", "fi", &[(0, 0.0), (2, 14.0)]);
    assert!(!moving);
    assert!(newly_appearing_clip(&out).is_none(), "no invented cut inside fi");
    let (out, moving) = shaped_tail("f", "fiX", &[(0, 0.0), (2, 14.0), (3, 22.0)]);
    assert!(moving, "the independent X still appears");
    assert_eq!(newly_appearing_clip(&out).unwrap().x, 14.0);
}

#[test]
fn arabic_carets_can_run_from_right_to_left() {
    let (out, moving) = shaped_tail("س", "سل", &[(0, 18.0), (2, 8.0), (4, 0.0)]);
    assert!(moving);
    let clip = newly_appearing_clip(&out).unwrap();
    assert_eq!((clip.x, clip.w), (0.0, 8.0));
}

#[test]
fn mixed_direction_ranges_cannot_paint_new_ink_through_an_overlapping_old_clip() {
    let (out, moving) = shaped_tail("ABCא", "ABCאב", &[
        (0, 0.0), (1, 10.0), (2, 20.0), (3, 50.0), (5, 40.0), (7, 30.0),
    ]);
    assert_eq!(out, vec![prim("ABCאב")], "keep the full run sharp rather than overlapping logical spans");
    assert!(!moving);
}

/// #1693: Markdown decoration of a new fragment (its code plate, its list
/// number) appears with that fragment's words; the settled part's stays put.
#[test]
fn decoration_of_new_text_takes_its_birth_and_old_decoration_stays_sharp() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "old ", false, now);
    a.receive(1, "old new", true, now);
    a.observe(1, &laid("old new", 1000.0, 1));
    let plate = |id: &str, x: f32| Prim::Plate { id: id.into(), rect: RectF::new(x, 2.0, 30.0, 18.0), style: nova_paint::PlateStyle::FLAT };
    let number = Prim::Text { pos: (34.0, 1.9), text: "2.".into(), style: style() };
    let draw = |a: &mut Appearance| {
        let mut out = vec![plate("r-md-code-old", 0.0), plate("r-md-code-new", 40.0), number.clone(), prim("old new")];
        a.paint(&mut out, 0, &[line("old new")], view(), &mut Mono);
        out
    };
    a.frame(Some(1), now + Duration::from_millis(30), choice(TextEffect::Fog), true);
    let out = draw(&mut a);
    assert_eq!(out[0], plate("r-md-code-old", 0.0), "settled decoration is untouched");
    let faded = |p: &Prim| out.windows(3).any(|w| matches!(w[0], Prim::Opacity(v) if v > 0.0 && v < 0.2)
        && w[1] == *p && w[2] == Prim::Opacity(1.0));
    assert!(faded(&plate("r-md-code-new", 40.0)), "the new code plate fades in: {out:?}");
    assert!(faded(&number), "the new list number fades in");
    let blur_before = |p: &Prim| out.windows(2).any(|w| matches!(w[0], Prim::TextEffect { blur } if blur > 0.0) && w[1] == *p);
    assert!(!blur_before(&plate("r-md-code-new", 40.0)) && !blur_before(&number), "blur stays on answer text");
    assert!(a.moving());
    a.frame(Some(1), now + pace::LAG + Duration::from_millis(650), choice(TextEffect::Fog), true);
    let out = draw(&mut a);
    assert!(!out.iter().any(|p| matches!(p, Prim::Opacity(_))), "settled: everything as drawn");
}

/// #2177: a table row's rule is a pixel at the row's bottom edge, under its
/// text and over no line of it. It belonged to no text, so it was drawn at
/// once, before the row's words; now it is the nearest line's.
#[test]
fn a_rule_under_its_rows_text_appears_with_that_text() {
    let now = Instant::now();
    let mut a = state(now, TextEffect::Fog);
    a.receive(1, "old ", false, now);
    a.receive(1, "old new", true, now);
    a.observe(1, &laid("old new", 1000.0, 1));
    // The line is 22 high from 0; the rule lies below it, as a row's does below its padding.
    let rule = |id: &str, x: f32| Prim::Plate { id: id.into(), rect: RectF::new(x, 35.0, 30.0, 1.0), style: nova_paint::PlateStyle::FLAT };
    let mut out = vec![rule("r-md-tr-old", 0.0), rule("r-md-tr-new", 40.0), prim("old new")];
    a.frame(Some(1), now + Duration::from_millis(30), choice(TextEffect::Fog), true);
    a.paint(&mut out, 0, &[line("old new")], view(), &mut Mono);
    assert_eq!(out[0], rule("r-md-tr-old", 0.0), "under settled text: as drawn");
    let faded = out.windows(3).any(|w| matches!(w[0], Prim::Opacity(v) if v > 0.0 && v < 0.2)
        && w[1] == rule("r-md-tr-new", 40.0) && w[2] == Prim::Opacity(1.0));
    assert!(faded, "the rule under new words fades in with them: {out:?}");
}
