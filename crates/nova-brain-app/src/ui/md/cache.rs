// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window keeps for answers between frames: their parsed
//! documents, their laid-out rows per width and look, highlighted code and
//! SVG pictures and the file names found on disk (made on workers,
//! [`crate::lazy`]). All bounded; nothing here runs unless a frame asks.

use super::found::{self, NameKey};
use super::{lay, Back, Env, MdRow};
use crate::lazy::Lazy;
use crate::svg::Pic;
use nova_app::{Measure, Waker};
use nova_brain::highlight::Highlighted;
use nova_brain::markdown::{Doc, Docs, Link};
use nova_brain::pass_cache::PassCache;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// An answer laid out: its rows (height and row) and backdrops.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Laid {
    pub rows: Vec<(f32, MdRow)>,
    pub backs: Vec<Back>,
}

/// A code block to highlight: known by its hash (language and text).
#[derive(Debug, Clone)]
pub(crate) struct CodeKey {
    pub hash: u64,
    pub lang: Arc<str>,
    pub code: Arc<str>,
}

impl PartialEq for CodeKey {
    fn eq(&self, o: &Self) -> bool {
        self.hash == o.hash
    }
}
impl Eq for CodeKey {}
impl Hash for CodeKey {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.hash.hash(h);
    }
}

/// An SVG to draw at a width (logical px, in steps) for a scale.
#[derive(Debug, Clone)]
pub(crate) struct SvgKey {
    pub hash: u64,
    pub w: u32,
    pub scale: u32,
    pub src: Arc<str>,
}

impl PartialEq for SvgKey {
    fn eq(&self, o: &Self) -> bool {
        (self.hash, self.w, self.scale) == (o.hash, o.w, o.scale)
    }
}
impl Eq for SvgKey {}
impl Hash for SvgKey {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (self.hash, self.w, self.scale).hash(h);
    }
}

pub(crate) type Pictures = Lazy<SvgKey, Result<Pic, String>>;
pub(crate) type Colours = Lazy<CodeKey, Option<Arc<Highlighted>>>;
pub(crate) type Names = Lazy<NameKey, Option<Link>>;

/// Answers laid out kept at least (one layout each: the latest), before
/// what the current frame's pass has not used goes ([`PassCache`], #1137).
const LAID: usize = 400;

/// The window's store for answers.
pub struct Rich {
    docs: Docs,
    /// Per entry (session, seq): the length and look it was laid out for.
    laid: PassCache<(u64, u64), (usize, u64, Arc<Laid>)>,
    pub(crate) code: Colours,
    pub(crate) svg: Pictures,
    /// Pictures made so far: a layout made before one came is stale (a
    /// picture that failed shows its code instead).
    svg_gen: u64,
    /// File names of answers looked up on disk ([`found`]).
    names: Names,
    /// Names looked up so far: a layout made before one came is stale.
    names_gen: u64,
    /// Answers laid out (not found here), for the tests.
    #[cfg(test)]
    pub(crate) made: usize,
}

impl Rich {
    pub fn new(wake: Waker) -> Self {
        let code = Lazy::new(
            "nova-brain-highlight",
            256,
            24 << 20,
            |h: &Option<Arc<Highlighted>>| h.as_ref().map_or(64, |h| h.cost()),
            Arc::new(|k: &CodeKey| nova_brain::highlight::highlight(&k.lang, &k.code).map(Arc::new)),
            wake.clone(),
        );
        let svg = Lazy::new(
            "nova-brain-svg",
            48,
            48 << 20,
            |p: &Result<Pic, String>| p.as_ref().map_or(64, |p| p.bitmap.rgba.len()),
            Arc::new(|k: &SvgKey| crate::svg::render(&k.src, k.w as f32, k.scale as f32 / 100.0)),
            wake.clone(),
        );
        let there = |p: &std::path::Path| p.symlink_metadata().is_ok();
        let names = Lazy::new("nova-brain-names", 512, 512, |_| 1, Arc::new(move |k: &NameKey| found::look(k, &there)), wake);
        #[cfg(test)]
        let made = 0;
        Self {
            docs: Docs::default(),
            laid: PassCache::new(LAID),
            code,
            svg,
            svg_gen: 0,
            names,
            names_gen: 0,
            #[cfg(test)]
            made,
        }
    }

    /// A frame's pass over the transcript begins: what it lays out is kept
    /// through it, however long the chat.
    pub(crate) fn next_pass(&mut self) {
        self.laid.next_pass();
        self.docs.next_pass();
    }

    /// Take in what the workers made. True when the window should redraw.
    pub fn pump(&mut self) -> bool {
        let code = self.code.pump();
        let svg = self.svg.pump();
        if svg {
            self.svg_gen += 1;
        }
        let names = self.names.pump();
        if names {
            self.names_gen += 1;
        }
        code | svg | names
    }

    /// `doc` with the file names it mentions that were found on disk made
    /// links; those not looked up yet are asked for.
    fn with_names(&mut self, doc: Arc<Doc>, cwd: &str) -> Arc<Doc> {
        let names = doc.names();
        if names.is_empty() {
            return doc;
        }
        let Some(folders) = found::folders(&doc, cwd) else { return doc };
        let found: HashMap<Link, Link> = names
            .into_iter()
            .filter_map(|name| {
                let key = NameKey { name, folders: folders.clone() };
                self.names.get(&key).flatten().map(|link| (key.name, link))
            })
            .collect();
        if found.is_empty() {
            return doc;
        }
        Arc::new(doc.with_found(&|n| found.get(n).cloned()))
    }

    /// Entry `seq` of `session` with `text`, laid out `width` wide in the
    /// look `look` (a hash of the styles and toggles): kept, or made now.
    pub(crate) fn laid(&mut self, (session, seq): (u64, u64), text: &str, width: f32, env: &Env, look: u64, m: &mut dyn Measure) -> Arc<Laid> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (look, width.to_bits(), self.svg_gen, self.names_gen, env.cwd).hash(&mut h);
        let look = h.finish();
        let key = (session, seq);
        if let Some((len, l, laid)) = self.laid.get(&key) {
            if *len == text.len() && *l == look {
                return laid.clone();
            }
        }
        #[cfg(test)]
        {
            self.made += 1;
        }
        let doc = self.docs.get(session, seq, text);
        let doc = self.with_names(doc, env.cwd);
        let laid = Arc::new(lay(&doc, (session, seq), width, env, Some(&self.svg), m));
        self.laid.insert(key, (text.len(), look, laid.clone()));
        laid
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MdRow, Styles};
    use super::*;
    use nova_paint::TextStyle;
    use std::collections::HashSet;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    /// Counts the text it measures: a layout made, not kept.
    struct Counting(usize);
    impl Measure for Counting {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            self.0 += 1;
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    #[test]
    fn a_chat_longer_than_the_cache_is_laid_out_once() {
        // #1137: 401 answers walked in order every frame; FIFO kept 400, so nothing was ever found.
        let c = nova_theme::Color::WHITE;
        let styles = Styles { body: TextStyle { size: 14.0, weight: 400, color: c, mono: false, read: 0, tracking: 0.0, italic: false }, k: 1.0, muted: c, link: c, dark: false };
        let expanded = HashSet::new();
        let env = Env { styles, expanded: &expanded, cwd: "/", scale: 1.0 };
        let mut rich = Rich::new(nova_app::prints::waker());
        let n = LAID as u64 * 2 + 1;
        let mut m = Counting(0);
        for _pass in 0..2 {
            rich.next_pass();
            for seq in 0..n {
                rich.laid((1, seq), &format!("Ответ {seq}: **готово**"), 400.0, &env, 0, &mut m);
            }
        }
        let first = m.0;
        rich.next_pass();
        for seq in 0..n {
            rich.laid((1, seq), &format!("Ответ {seq}: **готово**"), 400.0, &env, 0, &mut m);
        }
        assert_eq!(m.0, first, "a frame of nothing new measures nothing");
        assert_eq!(rich.made, n as usize, "each answer laid out once");
    }

    /// The frame's cost of a long chat: `cargo test -p nova-brain-app --release
    /// long_chat_frame -- --ignored --nocapture` (#1137: 1000 answers).
    #[test]
    #[ignore = "a measurement, not a check"]
    fn long_chat_frame() {
        let c = nova_theme::Color::WHITE;
        let styles = Styles { body: TextStyle { size: 14.0, weight: 400, color: c, mono: false, read: 0, tracking: 0.0, italic: false }, k: 1.0, muted: c, link: c, dark: false };
        let expanded = HashSet::new();
        let env = Env { styles, expanded: &expanded, cwd: "/", scale: 1.0 };
        let mut rich = Rich::new(nova_app::prints::waker());
        let text = |seq: u64| format!("Ответ {seq}: сделал **это** и `то`.\n\n- пункт один\n- пункт два с [ссылкой](https://example.com)\n\nИ ещё абзац текста, чтобы было что переносить по словам.");
        let mut frames = Vec::new();
        for _ in 0..6 {
            let t = std::time::Instant::now();
            rich.next_pass();
            for seq in 0..1000 {
                rich.laid((1, seq), &text(seq), 600.0, &env, 0, &mut Mono);
            }
            frames.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("long_chat_frame: first {:.2} ms, then {:?} ms", frames[0], frames[1..].iter().map(|f| format!("{f:.2}")).collect::<Vec<_>>());
    }

    #[test]
    fn an_answer_keeps_one_layout_the_latest() {
        let c = nova_theme::Color::WHITE;
        let styles = Styles { body: TextStyle { size: 14.0, weight: 400, color: c, mono: false, read: 0, tracking: 0.0, italic: false }, k: 1.0, muted: c, link: c, dark: false };
        let expanded = HashSet::new();
        let env = Env { styles, expanded: &expanded, cwd: "/", scale: 1.0 };
        let mut rich = Rich::new(Arc::new(|| {}));
        let mut text = String::new();
        for word in ["Один", " два", " **три**", "\n\n- четыре"] {
            text.push_str(word);
            rich.laid((1, 9), &text, 400.0, &env, 0, &mut Mono);
        }
        assert_eq!(rich.laid.len(), 1, "a streaming answer replaces its layout");
        let l = rich.laid((1, 9), &text, 400.0, &env, 0, &mut Mono);
        assert!(l.rows.iter().any(|(_, r)| matches!(r, MdRow::Text { t, .. } if t.text == "четыре")));
        for seq in 0..LAID as u64 + 20 {
            // An answer a frame: the bound holds while no frame lays out more.
            rich.next_pass();
            rich.laid((2, seq), "x", 400.0, &env, 0, &mut Mono);
        }
        assert!(rich.laid.len() <= LAID);
    }
}
