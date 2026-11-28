// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File changes as the transcript draws them: per file a head (what
//! happens to it, +N −M, how the call ended) and its hunks as red and
//! green monospace lines, folded past [`FOLDED`] lines behind «Показать
//! всё». An edit's approval card shows the same lines, so «Разрешить»
//! knows what it allows.

use crate::words::ui as w;
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{ChangeKind, DiffLine, FileDiff};
use nova_paint::{Icon, PlateStyle};

/// Lines shown before «Показать всё».
pub(super) const FOLDED: usize = 12;
/// Lines shown at most when unfolded; the rest are counted.
const MAX_SHOWN: usize = 2000;
pub(super) const LINE: f32 = 18.0;
pub(super) const HEAD: f32 = 34.0;
pub(super) const MORE: f32 = 28.0;
/// A file's line in an approval card of several files.
const ROW: f32 = 19.0;

/// What a line of a diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Between hunks, or a note (the change was cut).
    Gap,
    Same,
    Added,
    Removed,
}

/// The lines of an edit as shown: per file its head (the index into the
/// files) and its lines, and how many lines are folded away.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shown {
    pub parts: Vec<Part>,
    pub hidden: usize,
    /// More lines than [`FOLDED`]: the fold has something to do.
    pub foldable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Part {
    File(usize),
    Line(Kind, String),
}

/// The lines of `files`, folded unless `open`.
pub(super) fn shown(files: &[FileDiff], open: bool) -> Shown {
    let limit = if open { MAX_SHOWN } else { FOLDED };
    let (mut parts, mut used, mut total) = (Vec::new(), 0, 0);
    // Every line is counted; only the shown ones are copied (this runs
    // with every frame's layout).
    let mut take = |parts: &mut Vec<Part>, kind: Kind, text: &str| {
        total += 1;
        if used < limit {
            parts.push(Part::Line(kind, tabs(text)));
            used += 1;
        }
    };
    for (i, f) in files.iter().enumerate() {
        parts.push(Part::File(i));
        for (k, line) in f.lines().enumerate() {
            match line {
                // Line numbers are left out: the first header says nothing.
                DiffLine::Hunk(_) if k == 0 => {}
                DiffLine::Hunk(_) => take(&mut parts, Kind::Gap, "⋯"),
                DiffLine::Same(t) => take(&mut parts, Kind::Same, t),
                DiffLine::Added(t) => take(&mut parts, Kind::Added, t),
                DiffLine::Removed(t) => take(&mut parts, Kind::Removed, t),
            }
        }
        if f.cut {
            take(&mut parts, Kind::Gap, crate::words::forge::cut_change());
        }
    }
    Shown { parts, hidden: total - used, foldable: total > FOLDED }
}

/// Tabs as four spaces: the font has no tab stops.
fn tabs(text: &str) -> String {
    text.replace('\t', "    ")
}

/// What the head says the change does.
pub(super) fn verb(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Add => w::new_file(),
        ChangeKind::Delete => w::delete(),
        ChangeKind::Write => w::write(),
        ChangeKind::Update => w::edit(),
    }
}

/// A file's head in `r`: the verb and the path, +N −M on the right;
/// `status`: how the call ended, whose ✓ or ✗ it shows (the first file's
/// head only).
pub(super) fn head(b: &mut B, file: &FileDiff, status: Option<Option<bool>>, r: RectF, m: &mut dyn Measure) {
    b.frost("diff-head", r, 12.0);
    let ic = RectF::new(r.x + 13.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
    b.icon(ic, if file.kind == ChangeKind::Add { Icon::File } else { Icon::Edit }, b.text2());
    let right = r.x + r.w - if status.is_some() { 34.0 } else { 12.0 };
    let counts = counts(b, file, right, r, m);
    let st = b.ts(13.0, 500, b.text1());
    let label = format!("{} {}", verb(file.kind), nova_paths::xdg::tilde(&file.path));
    b.line(ic.x + 26.0, r.y, r.h, m.ellipsize(&label, counts - (ic.x + 26.0) - 10.0, &st), st);
    if let Some(done) = status {
        super::transcript::status(b, done, r);
    }
}

/// "+N −M" ending at `right`, centred in `r`; returns where it starts.
pub(super) fn counts(b: &mut B, file: &FileDiff, right: f32, r: RectF, m: &mut dyn Measure) -> f32 {
    let (add, del) = (b.mono(12.0, b.theme.accent.success), b.mono(12.0, b.theme.accent.danger));
    let (plus, minus) = (format!("+{}", file.added), format!("−{}", file.removed));
    let mut x = right;
    if file.removed > 0 || file.added == 0 {
        x -= m.text_width(&minus, &del);
        b.line(x, r.y, r.h, minus, del);
        x -= 8.0;
    }
    if file.added > 0 {
        x -= m.text_width(&plus, &add);
        b.line(x, r.y, r.h, plus, add);
    }
    x
}

/// A line of a diff in `r`: its tint, the sign and the text.
pub(super) fn line(b: &mut B, kind: Kind, text: &str, r: RectF, m: &mut dyn Measure) {
    let a = &b.theme.accent;
    let (tint, sign, ink) = match kind {
        Kind::Added => (Some(a.success.with_alpha(if b.dark { 0.20 } else { 0.16 })), "+", a.success),
        Kind::Removed => (Some(a.danger.with_alpha(if b.dark { 0.20 } else { 0.14 })), "−", a.danger),
        Kind::Same | Kind::Gap => (None, " ", b.text2()),
    };
    super::transcript::code_bg(b, r);
    if let Some(c) = tint {
        b.plate("diff-tint", r, PlateStyle::fill(0.0, c, c));
    }
    let st = b.mono(12.0, if kind == Kind::Gap { b.text2() } else { b.text1() });
    b.line(r.x + 8.0, r.y, r.h, sign, b.mono(12.0, ink));
    b.line(r.x + 24.0, r.y, r.h, m.ellipsize(text, r.w - 32.0, &st), st);
}

/// The fold under a diff in `r`: «Показать всё · ещё N строк», or
/// «Свернуть»; `key` names the diff in `BrainApp::expanded`.
pub(super) fn fold(b: &mut B, key: &str, hidden: usize, open: bool, r: RectF, m: &mut dyn Measure) {
    let label = if open { w::collapse().to_string() } else { w::show_all(&crate::words::forge::LINES.count(hidden)) };
    let st = b.ts(12.5, 500, b.theme.accent.nova);
    let w = m.text_width(&label, &st) + 24.0;
    let chip = RectF::new(r.x, r.y + (r.h - 22.0) / 2.0, w, 22.0);
    b.icon(RectF::new(chip.x + 2.0, chip.y + 5.0, 12.0, 12.0), if open { Icon::ChevronUp } else { Icon::ChevronDown }, b.theme.accent.nova);
    b.line(chip.x + 20.0, chip.y, chip.h, label, st);
    b.hit(chip, BrainAction::Expand(key.to_string()));
}

/// The height an edit's lines take in its approval card.
pub(super) fn card_height(d: &Shown) -> f32 {
    let lines = d.parts.iter().filter(|p| matches!(p, Part::Line(..))).count() as f32;
    let files = d.parts.len() as f32 - lines;
    let heads = if files > 1.0 { files * ROW } else { 0.0 };
    8.0 + heads + lines * LINE + if d.foldable { MORE } else { 4.0 }
}

/// An edit's lines in its approval card from `r`'s top; returns the y
/// under them.
pub(super) fn in_card(b: &mut B, key: &str, files: &[FileDiff], shown: &Shown, r: RectF, m: &mut dyn Measure) -> f32 {
    let mut y = r.y + 8.0;
    for part in &shown.parts {
        match part {
            Part::File(k) if files.len() > 1 => {
                let st = b.ts(12.5, 600, b.text1());
                let label = format!("{} {}", verb(files[*k].kind), nova_paths::xdg::tilde(&files[*k].path));
                let row = RectF::new(r.x, y, r.w, ROW);
                let counts = counts(b, &files[*k], r.x + r.w, row, m);
                b.line(r.x, y, ROW, m.ellipsize(&label, counts - r.x - 10.0, &st), st);
                y += ROW;
            }
            Part::File(_) => {}
            Part::Line(kind, text) => {
                line(b, *kind, text, RectF::new(r.x, y, r.w, LINE), m);
                y += LINE;
            }
        }
    }
    if shown.foldable {
        fold(b, key, shown.hidden, shown.hidden == 0, RectF::new(r.x, y, r.w, MORE), m);
        y += MORE;
    } else {
        y += 4.0;
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::FileDiff;

    fn edit(n: usize) -> FileDiff {
        let old: String = (0..n).map(|i| format!("old {i}\n")).collect();
        let new: String = (0..n).map(|i| format!("new {i}\n")).collect();
        FileDiff::edits("/p/a.rs", &[(&old, &new)], 64 * 1024)
    }

    #[test]
    fn a_long_diff_folds_after_twelve_lines_and_unfolds() {
        let files = [edit(10)];
        let folded = shown(&files, false);
        assert_eq!(folded.parts[0], Part::File(0));
        assert_eq!(folded.parts.len(), 1 + FOLDED);
        assert_eq!((folded.hidden, folded.foldable), (20 - FOLDED, true));
        assert_eq!(folded.parts[1], Part::Line(Kind::Removed, "old 0".into()), "the first header is left out");
        let open = shown(&files, true);
        assert_eq!((open.parts.len(), open.hidden), (21, 0));
        let short = shown(&[edit(2)], false);
        assert_eq!((short.hidden, short.foldable), (0, false), "nothing to fold");
    }

    #[test]
    fn every_file_has_its_head_even_when_folded_and_a_cut_change_says_so() {
        let mut big = edit(10);
        big.cut = true;
        let files = [big, FileDiff::whole("/p/b.txt", ChangeKind::Add, "x\n\ty\n", 1024)];
        let folded = shown(&files, false);
        assert!(folded.parts.contains(&Part::File(1)), "the second file is named");
        let open = shown(&files, true);
        assert!(open.parts.contains(&Part::Line(Kind::Gap, crate::words::forge::cut_change().into())));
        assert!(open.parts.contains(&Part::Line(Kind::Added, "    y".into())), "tabs as spaces");
    }
}
