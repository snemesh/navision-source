// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Paint-time clipping of complete original runs: shaping and metrics stay put.
//! Like Flutter RenderParagraph's paint/selection separation, layout is reused:
//! <https://api.flutter.dev/flutter/rendering/RenderParagraph/paint.html>
use super::{decor, identity, Birth, Seen};
use crate::select::Line;
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::Prim;
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;

fn intersect(a: RectF, b: RectF) -> RectF {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    RectF::new(x, y, (a.x + a.w).min(b.x + b.w) - x, (a.y + a.h).min(b.y + b.h) - y)
}

pub(super) fn birth_at(seen: &Seen, at: usize) -> Option<&Birth> {
    seen.births.iter().find(|b| b.bytes.contains(&at))
}

// Missing interior carets (a ligature/cluster) belong to the preceding age:
// move both adjacent clip edges to the next real stop. An old shared glyph
// stays sharp rather than flashing again or being cut at an invented position.
fn boundary(stops: &[(usize, f32)], byte: usize) -> Option<(usize, f32)> {
    stops.iter().copied().find(|s| s.0 >= byte)
}

fn line_x(line: &Line, byte: usize, m: &mut dyn Measure) -> Option<f32> {
    let run = line.runs.iter().rposition(|r| r.0 <= byte);
    let (start, style, x, end) = run.map_or((0, line.style, 0.0, line.text.len()), |k| {
        let (start, style, x) = line.runs[k];
        (start, style, x, line.runs.get(k + 1).map_or(line.text.len(), |r| r.0))
    });
    if byte == start { return Some(x); }
    let stops = m.caret_stops(&line.text[start..end], &style);
    boundary(&stops, byte - start).map(|s| x + s.1)
}

// Match an emitted run against selection geometry, including repeated words and
// syntax-highlighted subruns. This does not split or reshape the source run.
fn locate<'a>(lines: &'a [Line], text: &str, pos: (f32, f32), m: &mut dyn Measure) -> Option<(&'a Line, usize)> {
    let mut best = None;
    let mut distance = f32::INFINITY;
    for line in lines {
        if pos.1 < line.y - 0.5 || pos.1 >= line.y + line.h { continue; }
        for (at, _) in line.text.match_indices(text) {
            let Some(x) = line_x(line, at, m) else { continue };
            let dx = (line.x + x - pos.0).abs();
            if dx < distance {
                distance = dx;
                best = Some((line, at));
            }
        }
    }
    // TextStyle is unchanged, so positions should agree (allow pixel rounding).
    best.filter(|_| distance < 1.0)
}

// Status emoji are existing icon/plate runs, with the original Unicode still
// in selection. Fade that visual run too; TextEffect intentionally blurs Text
// only, so it must never leak onto its surrounding plates.
fn glyph_birth<'a>(prim: &Prim, lines: &[Line], seen: &'a Seen, m: &mut dyn Measure) -> Option<(&'a Birth, RectF)> {
    let rect = match prim {
        Prim::Plate { id, rect, .. } if id.contains("-md-glyph") => *rect,
        Prim::Icon { rect, .. } => *rect,
        _ => return None,
    };
    let center = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    for line in lines {
        if center.1 < line.y || center.1 >= line.y + line.h { continue; }
        let base = *seen.starts.get(&line.key)?;
        for (at, g) in line.text.grapheme_indices(true) {
            if !g.starts_with(['✅', '✔', '☑', '❌', '✖', '❎', '⚠']) { continue; }
            let Some(x) = line_x(line, at, m).map(|x| line.x + x) else { continue };
            // These existing status runs reserve 1.15 times their font size.
            let size = line.runs.iter().rev().find(|r| r.0 <= at).map_or(line.style.size, |r| r.1.size);
            if center.0 >= x && center.0 < x + (size * 1.15).round() {
                return birth_at(seen, base + identity(&line.text[..at]).len()).map(|b| (b, rect));
            }
        }
    }
    None
}

/// Where a non-text primitive of the row draws: decoration that takes its text's age.
fn decoration(prim: &Prim) -> Option<RectF> {
    match prim {
        Prim::Plate { rect, .. } | Prim::Icon { rect, .. } | Prim::Bitmap { rect, .. } => Some(*rect),
        Prim::Text { pos, style, .. } => Some(RectF::new(pos.0, pos.1, 0.0, style.size)),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)] // paint adapter: output, row geometry, identity, time and measurement are independent inputs
pub(super) fn row(out: &mut Vec<Prim>, from: usize, lines: &[Line], view: RectF, seen: &Seen, now: Instant,
    m: &mut dyn Measure) -> bool {
    let mut clip = out[..from].iter().rev().find_map(|p| if let Prim::Clip(c) = p { Some(*c) } else { None }).flatten();
    let mut opacity = out[..from].iter().rev().find_map(|p| if let Prim::Opacity(a) = p { Some(*a) } else { None }).unwrap_or(1.0);
    let mut blur = out[..from].iter().rev().find_map(|p| if let Prim::TextEffect { blur } = p { Some(*blur) } else { None }).unwrap_or(0.0);
    let original = out.split_off(from);
    let mut visible = false;
    let mut memo = decor::Lines::default();
    // Opacity only: TextEffect blurs located answer text alone, never plates.
    let fade = |out: &mut Vec<Prim>, prim: Prim, birth: &Birth, rect: RectF, clip: Option<RectF>, opacity: f32| -> bool {
        let viewport = clip.map_or(view, |c| intersect(view, c));
        let ink = intersect(viewport, rect);
        let alpha = birth.appearance(now).0;
        if alpha > 0.0 {
            out.push(Prim::Opacity(opacity * alpha));
            out.push(prim);
            out.push(Prim::Opacity(opacity));
        }
        opacity > 0.0 && ink.w >= 0.0 && ink.h > 0.0
    };
    for prim in original {
        match &prim {
            Prim::Clip(c) => clip = *c,
            Prim::Opacity(a) => opacity = *a,
            Prim::TextEffect { blur: b } => blur = *b,
            _ => {}
        }
        let Prim::Text { pos, text, style } = &prim else {
            if let Some((birth, rect)) = glyph_birth(&prim, lines, seen, m).filter(|(b, _)| b.alive(now)) {
                visible |= fade(out, prim, birth, rect, clip, opacity);
            } else if let Some((birth, rect)) = decoration(&prim)
                .and_then(|r| decor::birth(r, lines, &mut memo, seen, now, m).map(|b| (b, r))) {
                visible |= fade(out, prim, birth, rect, clip, opacity);
            } else {
                out.push(prim);
            }
            continue;
        };
        if text.is_empty() { out.push(prim); continue; }
        let located = locate(lines, text, *pos, m).and_then(|(line, start)| seen.starts.get(&line.key).map(|b| (line, start, *b)));
        let Some((line, start, base)) = located else {
            // Text drawn outside selection (a list number, a task box glyph).
            match decoration(&prim).and_then(|r| decor::birth(r, lines, &mut memo, seen, now, m).map(|b| (b, r))) {
                Some((birth, rect)) => visible |= fade(out, prim, birth, rect, clip, opacity),
                None => out.push(prim),
            }
            continue;
        };
        let mut offset = base + identity(&line.text[..start]).len();
        let mut spans: Vec<(usize, usize, Option<&Birth>)> = Vec::new();
        for (at, g) in text.grapheme_indices(true) {
            let birth = birth_at(seen, offset).filter(|b| b.alive(now) && !g.chars().all(char::is_whitespace));
            if let Some(last) = spans.last_mut().filter(|s| match (s.2, birth) {
                (None, None) => true,
                (Some(a), Some(b)) => std::ptr::eq(a, b),
                _ => false,
            }) {
                last.1 = at + g.len();
            } else {
                spans.push((at, at + g.len(), birth));
            }
            if !g.chars().all(char::is_whitespace) { offset += g.len(); }
        }
        if spans.iter().all(|s| s.2.is_none()) { out.push(prim); continue; }
        let stops = m.caret_stops(text, style);
        if boundary(&stops, text.len()).is_none() { out.push(prim); continue; }
        // A mixed-direction run can have disjoint visual ranges for one
        // logical interval. One bounding clip would overlap old/new ink.
        // Until Measure exposes visual ranges, retain the original sharp run.
        let forward = stops.windows(2).all(|s| s[0].1 <= s[1].1);
        let backward = stops.windows(2).all(|s| s[0].1 >= s[1].1);
        if !forward && !backward { out.push(prim); continue; }
        let min_x = stops.iter().map(|s| s.1).fold(f32::INFINITY, f32::min);
        let max_x = stops.iter().map(|s| s.1).fold(f32::NEG_INFINITY, f32::max);
        let viewport = clip.map_or(view, |c| intersect(view, c));
        for (a, z, birth) in spans {
            let (Some(a), Some(z)) = (boundary(&stops, a), boundary(&stops, z)) else { continue };
            if a.0 == z.0 { continue; }
            // Take the visual extent from the full run, including RTL carets.
            let cells = || stops.iter().filter(|s| s.0 >= a.0 && s.0 <= z.0).map(|s| s.1);
            let ink_left = cells().fold(f32::INFINITY, f32::min);
            let ink_right = cells().fold(f32::NEG_INFINITY, f32::max);
            let left = ink_left - if ink_left == min_x { 27.0 } else { 0.0 };
            let right = ink_right + if ink_right == max_x { 27.0 } else { 0.0 };
            // 27 = three times the specified initial 9px blur: retain its halo
            // at outer run edges, while adjacent intervals partition the run.
            let region = RectF::new(pos.0 + left, line.y - 27.0, right - left, line.h + 54.0);
            let cut = intersect(viewport, region);
            if cut.w <= 0.0 || cut.h <= 0.0 { continue; }
            let (alpha, fog) = birth.map_or((1.0, blur), |b| b.appearance(now));
            let ink = intersect(viewport, RectF::new(pos.0 + ink_left, line.y, ink_right - ink_left, line.h));
            visible |= birth.is_some() && opacity > 0.0 && ink.w > 0.0 && ink.h > 0.0;
            // Not born yet (a paced unit) or fully transparent: nothing to
            // draw or blur. Its frames still come, as `visible` says.
            if alpha <= 0.0 { continue; }
            out.push(Prim::Clip(Some(cut)));
            out.push(Prim::Opacity(opacity * alpha));
            out.push(Prim::TextEffect { blur: fog });
            out.push(prim.clone());
            out.push(Prim::TextEffect { blur });
            out.push(Prim::Opacity(opacity));
            out.push(Prim::Clip(clip));
        }
    }
    visible
}
