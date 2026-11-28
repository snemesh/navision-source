// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Blocks that are more than text: a code block chooses its look here — an
//! `` ```svg `` block is drawn as a picture on a light card (rasterised on a
//! worker; its code a click away, and the code shows by itself when the
//! picture does not parse), `` ```html `` and `` ```mermaid `` get «Предпросмотр»
//! (a page in the browser), others are code. A Markdown picture of a local
//! file is its thumbnail (the thumbnails' worker); a picture on the web is
//! a link, the chat does not download.

use crate::words::ui as w;
use super::super::{BrainAction, B};
use super::cache::SvgKey;
use super::code::{self, Btn, Head, Src};
use super::{BackKind, Back, Lay, MdRow};
use crate::open::{self, Preview};
use crate::svg;
use crate::thumbs::Thumb;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::markdown::{Code, Inline, Link, Style};
use nova_paint::{Icon, PlateStyle, Prim};
use nova_theme::Color;
use std::sync::Arc;

/// Room around a picture on its card, and around the card.
const PAD: f32 = 12.0;
/// A picture not drawn yet whose size is unknown keeps this much room.
const UNKNOWN_H: f32 = 220.0;
/// A Markdown picture's box at most.
const IMAGE: (f32, f32) = (480.0, 260.0);

/// An SVG picture: what to ask the worker for and the room it has.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Picture {
    pub key: SvgKey,
    pub x: f32,
    pub w: f32,
    pub h: f32,
}

/// A Markdown picture of a local file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Image {
    pub path: String,
    pub alt: String,
    pub x: f32,
}

/// A code block from `x`: its strip, then its picture or its lines.
pub(super) fn code_block(l: &mut Lay, c: &Code, x: f32) {
    let src = Arc::new(Src::new(&c.lang, &c.text, c.closed));
    let preview = Preview::of(&src.lang);
    let toggle = format!("code:{}:{}:{}", l.session, l.seq, l.blocks);
    let as_code = l.env.expanded.contains(&toggle);
    let picture = (preview == Some(Preview::Svg) && c.closed && !as_code).then(|| picture(l, &src, x)).flatten();
    let mut buttons = Vec::new();
    match preview {
        Some(Preview::Svg) if c.closed => {
            let (label, icon) = if picture.is_some() { (w::code(), Icon::Code) } else { (w::picture(), Icon::Image) };
            if picture.is_some() || as_code {
                buttons.push(Btn::Toggle { key: toggle, label, icon });
            }
            buttons.push(Btn::Preview { kind: Preview::Svg, label: w::open(), code: c.text.clone() });
        }
        Some(kind @ (Preview::Html | Preview::Mermaid)) if c.closed => buttons.push(Btn::Preview { kind, label: w::preview(), code: c.text.clone() }),
        _ => {}
    }
    buttons.push(Btn::Copy(c.text.clone()));
    let from = l.rows.len();
    let key = l.key();
    l.push(code::HEAD, MdRow::Head(Head { key, label: c.lang.clone(), x, w: 0.0, buttons }));
    match picture {
        Some(p) => {
            let h = p.h + 4.0 * PAD;
            l.push(h, MdRow::Picture(p));
        }
        None => {
            code::lines(l, &src, x);
            l.push(code::FOOT, MdRow::Gap);
        }
    }
    l.backs.push(Back { from, to: l.rows.len(), kind: BackKind::Code, x, w: 0.0 });
}

/// The picture of an SVG block, unless it failed (then: its code).
fn picture(l: &Lay, src: &Arc<Src>, x: f32) -> Option<Picture> {
    if src.code.len() > svg::MAX_SOURCE {
        return None;
    }
    let room = (l.width - x - 4.0 * PAD).max(40.0);
    // Pictures are made for widths in steps of 8 px.
    let w = (room / 8.0).floor() * 8.0;
    let key = SvgKey { hash: src.hash, w: w as u32, scale: (l.env.scale * 100.0) as u32, src: src.code.clone() };
    let (pw, ph) = match l.rich.and_then(|p| p.peek(&key)) {
        Some(Err(_)) => return None,
        Some(Ok(pic)) => (pic.w, pic.h),
        None => match svg::asked_size(&src.code) {
            Some((sw, sh)) => {
                let k = (w / sw).min(svg::MAX_HEIGHT / sh).min(1.0);
                (sw * k, sh * k)
            }
            None => (w, UNKNOWN_H),
        },
    };
    Some(Picture { key, x, w: pw, h: ph })
}

/// A Markdown picture from `x`: a local file's thumbnail, a web one's link.
pub(super) fn image(l: &mut Lay, alt: &str, src: &str, x: f32) {
    match Link::of(src) {
        Some(Link::Path { path, .. }) => {
            let path = open::resolve(&path, l.env.cwd).to_string_lossy().into_owned();
            let h = IMAGE.1 + if alt.trim().is_empty() { 0.0 } else { 22.0 };
            l.push(h, MdRow::Image(Image { path, alt: alt.trim().to_string(), x }));
        }
        link => {
            let mut i = Inline::default();
            i.push(if alt.trim().is_empty() { src } else { alt }, Style::default(), link);
            l.join = crate::select::Join::Para;
            l.text_lines(&i, x, l.env.styles.body, l.line(), "", None);
        }
    }
}

/// The part of `r` inside `clip` (its height 0 or less when none is).
fn inside(r: RectF, clip: RectF) -> RectF {
    let (top, bottom) = (r.y.max(clip.y), (r.y + r.h).min(clip.y + clip.h));
    RectF::new(r.x, top, r.w, bottom - top)
}

/// An SVG picture on its light card; until it is made, the card says so.
/// A picture is tall: the part of it inside `clip` (the view) is drawn
/// while the rest is scrolled away.
pub(super) fn picture_row(b: &mut B, p: &Picture, r: RectF, clip: RectF, m: &mut dyn Measure) {
    let card = RectF::new(r.x + p.x + PAD, r.y + PAD, r.w - p.x - 2.0 * PAD, r.h - 2.0 * PAD);
    let shown = inside(card, clip);
    if shown.h <= 1.0 {
        return;
    }
    paper(b, shown);
    let whole = shown.h >= card.h - 0.5;
    let at = RectF::new(card.x + (card.w - p.w) / 2.0, card.y + PAD, p.w, p.h);
    match b.rich.as_deref_mut().and_then(|rich| rich.svg.get(&p.key)) {
        Some(Ok(pic)) => {
            // The picture as made, fitted to its room, cut to the view.
            let k = (at.w / pic.w).min(at.h / pic.h).min(1.0);
            let (w, h) = (pic.w * k, pic.h * k);
            let rect = RectF::new(card.x + (card.w - w) / 2.0, at.y + (at.h - h) / 2.0, w, h);
            let seen = inside(rect, clip);
            if seen.h > 0.0 {
                let (bw, bh) = (pic.bitmap.width as f32, pic.bitmap.height as f32);
                let src = RectF::new(0.0, (seen.y - rect.y) / rect.h * bh, bw, seen.h / rect.h * bh);
                b.out.push(Prim::Bitmap { rect: seen, bitmap: pic.bitmap, src: Some(src) });
            }
        }
        _ if !whole => {}
        Some(Err(err)) => {
            let st = b.ts(12.5, 500, b.theme.accent.danger);
            let text = m.ellipsize(&w::not_drawn(&err), card.w - 24.0, &st);
            b.line(card.x + 12.0, card.y, card.h, text, st);
        }
        None => {
            let st = b.ts(12.5, 500, Color::hex(0x5D6178));
            let w = m.text_width(w::drawing(), &st);
            b.line(card.x + (card.w - w) / 2.0, card.y, card.h, w::drawing(), st);
        }
    }
}

/// The card a picture lies on: light in both themes, since charts are
/// drawn for paper.
fn paper(b: &mut B, r: RectF) {
    let (top, bottom) = if b.dark { (Color::hex(0xF4F5FA).with_alpha(0.96), Color::hex(0xE9EBF4).with_alpha(0.96)) } else { (Color::WHITE, Color::hex(0xFBFBFE)) };
    b.plate("md-paper", r, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(8.0, top, bottom) });
}

/// A Markdown picture: its thumbnail (a click opens it), a placeholder
/// while it is made, its name when it is not a picture we draw.
pub(super) fn image_row(b: &mut B, i: &Image, r: RectF, m: &mut dyn Measure) {
    let x = r.x + i.x;
    let (bw, bh) = (IMAGE.0.min(r.w - i.x), IMAGE.1);
    let shown = match b.thumb(std::path::Path::new(&i.path), bw) {
        Thumb::Ready(bitmap) => {
            let k = (bw / bitmap.width as f32).min(bh / bitmap.height as f32).min(1.0 / b.scale());
            let rect = RectF::new(x, r.y + (bh - bitmap.height as f32 * k) / 2.0, bitmap.width as f32 * k, bitmap.height as f32 * k);
            b.out.push(Prim::Bitmap { rect, bitmap, src: None });
            b.plate("md-img-ring", rect, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(0.0, Color::TRANSPARENT, Color::TRANSPARENT) });
            b.hit(rect, BrainAction::Open(i.path.clone()));
            true
        }
        Thumb::Loading => {
            let rect = RectF::new(x, r.y, bh * 1.4, bh);
            code::backdrop(b, rect);
            b.icon(RectF::new(rect.x + (rect.w - 24.0) / 2.0, rect.y + (bh - 24.0) / 2.0, 24.0, 24.0), Icon::Image, b.text2());
            true
        }
        Thumb::Failed => false,
    };
    let st = b.ts(12.5, 400, b.text2());
    let caption = if shown { i.alt.clone() } else { w::not_opened(&i.path) };
    if !caption.is_empty() {
        let y = if shown { r.y + bh } else { r.y + (r.h - 22.0) / 2.0 };
        b.line(x, y, 22.0, m.ellipsize(&caption, r.w - i.x, &st), st);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{lay, Env, Styles};
    use super::*;
    use nova_paint::TextStyle;
    use std::collections::HashSet;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn rows(md: &str) -> Vec<MdRow> {
        let c = Color::WHITE;
        let styles = Styles { body: TextStyle { size: 14.0, weight: 400, color: c, mono: false, read: 0, tracking: 0.0, italic: false }, k: 1.0, muted: c, link: c, dark: false };
        let expanded = HashSet::new();
        let env = Env { styles, expanded: &expanded, cwd: "/home/dev/p", scale: 1.0 };
        lay(&nova_brain::markdown::parse(md), (1, 1), 600.0, &env, None, &mut Mono).rows.into_iter().map(|(_, r)| r).collect()
    }

    #[test]
    fn a_local_picture_is_its_thumbnail_and_a_web_one_a_link() {
        let local = rows("![Схема](docs/a.png)");
        assert!(matches!(&local[0], MdRow::Image(i) if i.path == "/home/dev/p/docs/a.png" && i.alt == "Схема"), "from the chat's folder");
        let web = rows("![логотип](https://x.org/logo.png)");
        assert!(matches!(&web[0], MdRow::Text { t, .. } if t.text == "логотип" && t.runs[0].link.is_some()), "not downloaded: a link");
    }

    #[test]
    fn html_and_mermaid_get_a_preview_and_an_open_fence_only_copy() {
        let head = |md: &str| rows(md).into_iter().find_map(|r| if let MdRow::Head(h) = r { Some(h.buttons) } else { None }).unwrap();
        assert!(matches!(&head("```html\n<b>x</b>\n```")[..], [Btn::Preview { kind: Preview::Html, .. }, Btn::Copy(_)]));
        assert!(matches!(&head("```mermaid\ngraph TD; A-->B\n```")[..], [Btn::Preview { kind: Preview::Mermaid, .. }, Btn::Copy(_)]));
        assert!(matches!(&head("```html\n<b>x")[..], [Btn::Copy(_)]), "still streaming: nothing to preview yet");
        assert!(rows("```svg\n<svg>").iter().any(|r| matches!(r, MdRow::Code(_))), "an svg still streaming shows as code");
    }
}
