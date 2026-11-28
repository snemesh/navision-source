// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Births of live answer deltas, independent of wrapping and Markdown styles.
//! Only the latest baseline and messages with an unexpired tail are retained.
mod paint;
mod curve;
mod decor;
mod pace;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod stream_tests;

use crate::select::{Line, LineKey};
use pace::Pace;
use crate::ui::md;
use nova_app::Measure;
use nova_brain::{BrainApp, Event, Item, markdown::Block};
use nova_anim::RectF;
use nova_paint::Prim;
use nova_settings::text_effect::{TextAppearance, TextEffect};
use std::{cell::Cell, collections::HashMap, ops::Range, sync::Arc, time::Instant};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
struct Birth {
    bytes: Range<usize>,
    at: Instant,
    look: TextAppearance,
}

impl Birth {
    fn progress(&self, now: Instant) -> f32 {
        (nova_anim::clock::between(self.at, now) / self.look.duration().as_secs_f32()).min(1.0)
    }
    fn appearance(&self, now: Instant) -> (f32, f32) {
        let t = self.progress(now);
        match self.look.effect {
            TextEffect::Fog => curve::fog(t),
            TextEffect::Fade => (curve::fade(t), 0.0),
            TextEffect::Off => (1.0, 0.0),
        }
    }
    fn alive(&self, now: Instant) -> bool {
        self.progress(now) < 1.0
    }
}

/// Whitespace is absent only from this paint identity, never from transcript,
/// layout or selection. Wrapping (including inside a long word) cannot rebirth it.
fn identity(text: &str) -> String {
    text.graphemes(true).filter(|g| !g.chars().all(char::is_whitespace)).collect()
}

#[derive(Clone)]
struct Seen {
    seq: u64,
    len: usize,
    laid: Option<Arc<md::Laid>>,
    text: String,
    starts: HashMap<LineKey, usize>,
    births: Vec<Birth>,
}

impl Seen {
    fn source(seq: u64, source: &str) -> Self {
        fn blocks(out: &mut String, bs: &[Block]) {
            for block in bs {
                match block {
                    Block::Heading { text, .. } | Block::Para(text) => out.push_str(&identity(&text.text)),
                    Block::Quote(bs) => blocks(out, bs),
                    Block::List(list) => for item in &list.items { blocks(out, &item.blocks); },
                    Block::Table(table) => for row in std::iter::once(&table.head).chain(&table.rows) {
                        for cell in row { out.push_str(&identity(&cell.text)); }
                    },
                    Block::Code(code) => out.push_str(&identity(&code.text)),
                    Block::Image { alt, src } => out.push_str(&identity(if alt.is_empty() { src } else { alt })),
                    Block::Rule => {}
                }
            }
        }
        let mut text = String::new();
        blocks(&mut text, &nova_brain::markdown::parse(source).blocks);
        Self { seq, len: source.len(), laid: None, text, starts: HashMap::new(), births: Vec::new() }
    }

    fn layout(&mut self, laid: &Arc<md::Laid>) {
        if self.laid.as_ref().is_some_and(|old| Arc::ptr_eq(old, laid)) { return; }
        self.starts.clear();
        let mut at = 0;
        let mut lines = Vec::new();
        for (h, row) in &laid.rows {
            lines.clear();
            md::selectable(row, 0.0, 0.0, *h, &mut lines);
            for line in &lines {
                let text = identity(&line.text);
                if let Some(found) = self.text[at..].find(&text) {
                    at += found;
                    self.starts.insert(line.key, at);
                    at += text.len();
                }
            }
        }
        self.laid = Some(laid.clone());
    }

    /// Inserted text is born on `pace`'s schedule (None: settled at once).
    fn changed(&mut self, old: &Self, now: Instant, look: TextAppearance, pace: Option<&mut Pace>) {
        let mut inserted = Vec::new();
        let (prefix, suffix) = unchanged(&old.text, &self.text);
        let old_end = old.text.len() - suffix;
        let new_end = self.text.len() - suffix;
        self.retain(old, 0..prefix, 0);
        // Markdown closing syntax can remove interior delimiters/URLs. A
        // prefix/suffix alone would rebirth an already visible link label.
        // Use Similar's established Myers implementation on just the changed
        // middle (the common streaming append path has an empty old middle).
        // https://docs.rs/similar/3.2.1/similar/fn.capture_diff_slices.html
        let old_chars: Vec<char> = old.text[prefix..old_end].chars().collect();
        let new_chars: Vec<char> = self.text[prefix..new_end].chars().collect();
        let bounds = |text: &str| text.char_indices().map(|(at, _)| at).chain(std::iter::once(text.len())).collect::<Vec<_>>();
        let old_bytes = bounds(&old.text[prefix..old_end]);
        let new_bytes = bounds(&self.text[prefix..new_end]);
        for op in similar::capture_diff_slices(similar::Algorithm::Myers, &old_chars, &new_chars) {
            let a = op.old_range();
            let z = op.new_range();
            let old_range = (prefix + old_bytes[a.start])..(prefix + old_bytes[a.end]);
            let new_range = (prefix + new_bytes[z.start])..(prefix + new_bytes[z.end]);
            match op.tag() {
                similar::DiffTag::Equal => self.retain(old, old_range, new_range.start),
                similar::DiffTag::Insert | similar::DiffTag::Replace if !new_range.is_empty() => inserted.push(new_range),
                _ => {}
            }
        }
        self.retain(old, old_end..old.text.len(), new_end);
        if let Some(pace) = pace { self.born(pace, &inserted, now, look); }
    }

    fn born(&mut self, pace: &mut Pace, ranges: &[Range<usize>], now: Instant, look: TextAppearance) {
        // Births not started yet are planned again with the new text.
        let (queued, kept): (Vec<Birth>, Vec<Birth>) = std::mem::take(&mut self.births).into_iter().partition(|b| b.at > now);
        self.births = kept;
        let pairs: Vec<_> = queued.iter().map(|b| (b.bytes.clone(), b.at)).collect();
        for (bytes, at, was) in pace.schedule(&self.text, &pairs, ranges, now, pace::step(look.duration())) {
            let look = if was { queued.iter().find(|b| b.bytes.contains(&bytes.start)).map_or(look, |b| b.look) } else { look };
            self.births.push(Birth { bytes, at, look });
        }
        // Retained and new births interleave only on a Markdown rewrite: keep
        // them in text order, as paint merges equal neighbours.
        self.births.sort_by_key(|b| b.bytes.start);
    }

    fn retain(&mut self, old: &Self, range: Range<usize>, new_start: usize) {
        for birth in &old.births {
            let a = birth.bytes.start.max(range.start);
            let z = birth.bytes.end.min(range.end);
            if a < z {
                self.births.push(Birth { bytes: (new_start + a - range.start)..(new_start + z - range.start), ..birth.clone() });
            }
        }
    }
}

/// Common Unicode scalar prefix/suffix: a combining mark appended to an old
/// grapheme inherits its first byte's age at paint time, so its base never flashes.
fn unchanged(old: &str, new: &str) -> (usize, usize) {
    let prefix = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    let suffix = old[prefix..].chars().rev().zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8()).sum();
    (prefix, suffix)
}

pub(crate) struct Appearance {
    session: Option<u64>,
    last: Option<Seen>,
    active: HashMap<u64, Seen>,
    now: Option<Instant>,
    look: TextAppearance,
    enabled: bool,
    visible: Cell<bool>,
    pace: Pace,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { session: None, last: None, active: HashMap::new(), now: None,
            look: TextAppearance::default(), enabled: true, visible: Cell::new(false), pace: Pace::default() }
    }
}

impl Appearance {
    pub(crate) fn frame(&mut self, session: Option<u64>, now: Instant, look: TextAppearance, motion: bool) {
        let look = look.sane();
        if self.session != session {
            self.last = None;
            self.active.clear();
            self.pace = Pace::default();
            self.session = session;
        }
        self.now = Some(now);
        self.look = look;
        self.enabled = motion && look.effect != TextEffect::Off && look.duration_ms > 0;
        self.visible.set(false);
        for seen in self.active.values_mut().chain(self.last.iter_mut()) {
            seen.births.retain(|b| self.enabled && b.alive(now));
        }
        self.active.retain(|_, s| !s.births.is_empty());
    }

    /// Intake timestamps are monotonic and captured before drawing. Hidden
    /// pages/windows consume arrivals too, so reopening cannot replay their tail.
    pub(crate) fn received(&mut self, app: &BrainApp, now: Instant, look: TextAppearance) {
        let look = look.sane();
        if self.session != app.current {
            self.last = None;
            self.active.clear();
            self.pace = Pace::default();
            self.session = app.current;
        }
        if self.last.as_ref().is_some_and(|s| app.transcript.last().is_none_or(|e| e.seq < s.seq)) {
            self.last = None;
            self.active.clear();
        }
        self.look = look;
        if look.effect == TextEffect::Off {
            self.active.clear();
            if let Some(last) = &mut self.last { last.births.clear(); }
            self.visible.set(false);
        }
        if let Some(last) = &mut self.last { last.births.retain(|b| b.alive(now)); }
        let history = app.text_history_seq();
        let from = self.last.as_ref().map_or(0, |s| app.transcript.partition_point(|e| e.seq < s.seq));
        for entry in &app.transcript[from..] {
            if self.last.as_ref().is_some_and(|s| entry.seq < s.seq) { continue; }
            let Item::Agent { event: Event::Text { delta, .. } } = &entry.item else { continue };
            self.accept(entry.seq, delta, history, now);
        }
        for seen in self.active.values_mut() { seen.births.retain(|b| b.alive(now)); }
        self.active.retain(|_, s| !s.births.is_empty());
    }

    fn accept(&mut self, seq: u64, source: &str, history: Option<u64>, now: Instant) {
        // Attach sends the existing entry once, whole. Its later pieces keep
        // that seq: baseline length, not seq alone, excludes history. Other
        // entries still arriving from replay remain sharp.
        let continuation = self.last.as_ref().is_some_and(|s| s.seq == seq && s.len < source.len());
        let live = history.is_some_and(|end| seq > end || seq == end && continuation);
        self.receive(seq, source, live, now);
    }

    fn receive(&mut self, seq: u64, source: &str, live: bool, now: Instant) {
        if self.last.as_ref().is_some_and(|s| s.seq == seq && s.len == source.len()) { return; }
        let mut seen = Seen::source(seq, source);
        let animate = self.enabled && live && self.look.effect != TextEffect::Off && self.look.duration_ms > 0;
        let pace = animate.then_some(&mut self.pace);
        if let Some(old) = self.last.as_ref().filter(|s| s.seq == seq && s.len <= source.len()) {
            seen.changed(old, now, self.look, pace);
        } else if let Some(pace) = pace {
            let all = 0..seen.text.len();
            seen.born(pace, std::slice::from_ref(&all), now, self.look);
        }
        if !seen.births.is_empty() {
            self.active.insert(seq, seen.clone());
        } else {
            self.active.remove(&seq);
        }
        self.last = Some(seen);
    }

    /// Projection is rebuilt only with layout; the clock never invalidates Rich.
    pub(crate) fn observe(&mut self, seq: u64, laid: &Arc<md::Laid>) {
        if let Some(seen) = self.active.get_mut(&seq) { seen.layout(laid); }
    }

    /// Transform only text primitives emitted by this Markdown row; all plates,
    /// hit regions and selection lines keep their existing geometry and contents.
    pub(crate) fn paint(&self, out: &mut Vec<Prim>, from: usize, lines: &[Line], view: RectF, m: &mut dyn Measure) {
        let Some(now) = self.now else { return };
        let Some(seq) = lines.first().map(|l| l.key.0) else { return };
        let Some(seen) = self.active.get(&seq) else { return };
        let visible = paint::row(out, from, lines, view, seen, now, m);
        self.visible.set(self.visible.get() || visible);
    }

    pub(crate) fn moving(&self) -> bool {
        self.enabled && self.visible.get()
    }
}
