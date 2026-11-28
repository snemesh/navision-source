// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a tab's rows are laid out: a small text at once, on the window's
//! thread; a big one (from [`SYNC`]) whole on the layout worker
//! (`nova-editor-layout`, latest job only), and meanwhile the window shows
//! the rows it has — the old ones kept up with the edits (another width),
//! or the text's head (`wrap::head`, a file just opened). Laying out
//! 50 MB took the window's thread 2.5 s on one busy core: the window did
//! not answer a second launch, which then opened a window of its own
//! (#600). An edit lays out only the lines it touched, here, whatever
//! the text's size.

use crate::view::View;
use crate::wrap::{self, Glyphs, Wrap, HEAD};
use nova_text::{Buffer, Rope};

/// Texts from this size are laid out whole on the worker: below it the
/// window's thread takes a few milliseconds even on a slow core.
pub const SYNC: usize = 1 << 20;

/// A whole layout for the worker: a snapshot of the text (it shares the
/// document's rope), its revision, the width and the letters' widths.
#[derive(Debug)]
pub struct Job {
    pub id: u64,
    pub text: Rope,
    pub rev: u64,
    pub width: f32,
    pub glyphs: Glyphs,
}

pub struct Done {
    pub id: u64,
    pub wrap: Wrap,
}

pub fn run(job: Job) -> Done {
    Done { id: job.id, wrap: Wrap::build(&job.text, job.rev, job.width, &job.glyphs) }
}

impl View {
    /// The rows, up to date with `buf` as far as the window's thread does
    /// it: the lines its edits touched laid out again; all of them for
    /// another width or letters' widths (or edits too far back to know)
    /// here for a small text, else asked of the worker ([`View::take_job`]).
    pub fn ensure(&mut self, buf: &Buffer, g: &Glyphs) {
        let rev = buf.revision();
        let size = wrap::size(self.width, g);
        let whole = !self.wrap.is_head();
        if whole && self.wrap.fits(rev, size) {
            return;
        }
        let since = |w: &Wrap| w.rev().and_then(|r| buf.edits_since(r));
        if whole && self.wrap.same_size(size) {
            if let Some(edits) = since(&self.wrap) {
                return self.wrap.update(buf.rope(), rev, &edits, g);
            }
        }
        if buf.len() < SYNC {
            self.laying = None;
            self.wrap = Wrap::build(buf.rope(), rev, self.width, g);
            return;
        }
        if self.laying != Some(size) {
            self.laying = Some(size);
            self.job = Some(Job { id: 0, text: buf.snapshot(), rev, width: self.width, glyphs: g.clone() });
        }
        // Meanwhile: the rows there are, kept up with the text; else its head.
        if self.wrap.rev() == Some(rev) && (whole || self.wrap.same_size(size)) {
            return;
        }
        match since(&self.wrap).filter(|_| whole) {
            Some(edits) => self.wrap.update(buf.rope(), rev, &edits, g),
            None => self.wrap = Wrap::head(buf.rope(), rev, self.width, g, HEAD),
        }
    }

    /// The whole layout asked of the worker since last taken, for
    /// document `id`.
    pub fn take_job(&mut self, id: u64) -> Option<Job> {
        self.job.take().map(|j| Job { id, ..j })
    }

    /// The worker's job was dropped for another tab's: asked again when
    /// this tab is drawn.
    pub fn forget_job(&mut self) {
        (self.laying, self.job) = (None, None);
    }

    /// The worker laid out `wrap`: taken when it is of the width and the
    /// letters' widths the tab has now (else a newer job is on its way),
    /// and brought up to the text's edits since. A caret past the head
    /// shown meanwhile (a file opened at a line far on) comes into sight.
    pub fn laid_out(&mut self, wrap: Wrap, buf: &Buffer, g: &Glyphs) {
        let size = wrap::size(self.width, g);
        if wrap.size() != Some(size) {
            return;
        }
        let past_head = self.wrap.is_head() && buf.caret() > self.wrap.range(self.wrap.rows().saturating_sub(1)).end;
        self.laying = None;
        self.wrap = wrap;
        self.ensure(buf, g);
        self.follow |= past_head;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;

    fn view() -> View {
        View { area: RectF::new(0.0, 0.0, 400.0, 300.0), width: 300.0, line_h: 20.0, ..View::default() }
    }

    fn same(a: &Wrap, b: &Wrap) {
        assert_eq!(a.rows(), b.rows());
        for n in 0..a.rows() {
            assert_eq!((a.range(n), a.hang(n), a.line_of_row(n), a.line_number(n)), (b.range(n), b.hang(n), b.line_of_row(n), b.line_number(n)), "row {n}");
        }
    }

    #[test]
    fn a_small_text_is_laid_out_at_once() {
        let g = Glyphs::new(10.0);
        let b = Buffer::new(&"some words here\n".repeat(100));
        let mut v = view();
        v.ensure(&b, &g);
        assert!(v.take_job(1).is_none() && !v.wrap.is_head());
        same(&v.wrap, &Wrap::build(b.rope(), b.revision(), 300.0, &g));
    }

    #[test]
    fn a_big_text_shows_its_head_until_the_worker_lays_it_out_whole() {
        let g = Glyphs::new(10.0);
        let mut b = Buffer::new(&"word ".repeat(SYNC / 5 + 1000));
        let mut v = view();
        v.ensure(&b, &g);
        assert!(v.wrap.is_head(), "one long line: its head at once");
        let job = v.take_job(7).expect("the whole asked of the worker");
        assert_eq!((job.id, job.rev), (7, b.revision()));
        v.ensure(&b, &g);
        assert!(v.take_job(7).is_none(), "asked once");
        // Typed into meanwhile: the head follows the text.
        b.edit(0..0, "new ");
        v.ensure(&b, &g);
        assert!(v.wrap.is_head() && v.wrap.fits(b.revision(), wrap::size(300.0, &g)));
        assert!(v.take_job(7).is_none(), "the job is of the same size: its answer is brought up to the edit");
        let done = run(job);
        v.laid_out(done.wrap, &b, &g);
        assert!(!v.wrap.is_head());
        same(&v.wrap, &Wrap::build(b.rope(), b.revision(), 300.0, &g));
    }

    #[test]
    fn a_new_width_keeps_the_old_rows_until_the_new_ones_come() {
        let g = Glyphs::new(10.0);
        let mut b = Buffer::new(&"a line that wraps at some width or other\n".repeat(SYNC / 40 + 100));
        let mut v = view();
        v.ensure(&b, &g);
        let job = v.take_job(1).unwrap();
        v.laid_out(run(job).wrap, &b, &g);
        let old = v.wrap.rows();
        v.width = 200.0;
        v.ensure(&b, &g);
        let job = v.take_job(1).expect("the new width asked of the worker");
        assert_eq!(v.wrap.rows(), old, "the old rows shown meanwhile");
        b.edit(0..0, "x");
        v.ensure(&b, &g);
        assert!(v.wrap.rev() == Some(b.revision()) && !v.wrap.is_head(), "and kept up with the edits");
        // An answer for an older width is not taken.
        v.width = 250.0;
        v.ensure(&b, &g);
        let newest = v.take_job(1).unwrap();
        v.laid_out(run(job).wrap, &b, &g);
        assert_eq!(v.wrap.rows(), old);
        v.laid_out(run(newest).wrap, &b, &g);
        same(&v.wrap, &Wrap::build(b.rope(), b.revision(), 250.0, &g));
    }

    #[test]
    fn a_caret_past_the_head_comes_into_sight_with_the_whole() {
        let g = Glyphs::new(10.0);
        let mut b = Buffer::new(&"line of text\n".repeat(SYNC / 13 + 100));
        b.place(b.len() - 5, false);
        let mut v = view();
        v.ensure(&b, &g);
        v.follow = false;
        let job = v.take_job(1).unwrap();
        v.laid_out(run(job).wrap, &b, &g);
        assert!(v.follow);
    }
}
