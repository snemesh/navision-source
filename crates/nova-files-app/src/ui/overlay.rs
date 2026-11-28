// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What floats over the body inside the window, on frosted glass: Quick
//! Look (`#ql`) and toasts (the context menu is `menu`). A picture in
//! Quick Look is drawn as itself, the panel shaped to it; a document or
//! a sheet as `office` draws them.

use super::thumb;
use super::{center, g, kind_name, modified, FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{FilesApp, Preview};
use nova_paint::toast;
use nova_paint::{Bitmap, Glass, Icon, TextStyle, Tint};
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    /// The last picture Quick Look showed, as a bitmap: made again only for
    /// another one, so the GPU keeps its texture from frame to frame.
    static SHOWN: RefCell<Option<(usize, Bitmap)>> = const { RefCell::new(None) };
}

/// The bitmap of `p`, the same one while `p` is.
fn bitmap(p: &nova_files::ops::Picture) -> Bitmap {
    let key = Arc::as_ptr(&p.rgba) as usize;
    SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        match shown.as_ref() {
            Some((k, b)) if *k == key => b.clone(),
            _ => {
                let b = Bitmap::new(p.width, p.height, p.rgba.as_ref().clone());
                *shown = Some((key, b.clone()));
                b
            }
        }
    })
}

/// Quick Look's widest, logical px, for a picture.
const PICTURE_W: f32 = 960.0;
/// Its widest for the rest.
const PANEL_W: f32 = 600.0;
/// Room around a picture inside the panel's well.
const PICTURE_PAD: f32 = 10.0;

pub(super) fn quick_look(f: &mut F, app: &mut FilesApp, area: RectF, m: &mut dyn Measure) {
    let Some(e) = app.quicklook_entry().cloned() else { return };
    let preview = app.preview(&e);
    let w = match &preview {
        Preview::Picture(_) | Preview::Table(_) => PICTURE_W,
        _ => PANEL_W,
    }
    .min(area.w * 0.9);
    let body_h = match &preview {
        Preview::Text(lines) => (lines.len().min(16) as f32 * 21.0 + 32.0 + 40.0).max(300.0),
        // A page, as tall as the window lets it be.
        Preview::Document(_) => 720.0,
        Preview::Table(s) => (s.rows.len().min(24) as f32 + 2.0) * 24.0 + 12.0 + 40.0,
        // As tall as the picture is at the panel's width (none blown up).
        Preview::Picture(p) => {
            let k = ((w - 20.0 - 2.0 * PICTURE_PAD) / p.width.max(1) as f32).min(1.0);
            (p.height as f32 * k + 2.0 * PICTURE_PAD).max(160.0)
        }
        _ => 300.0,
    };
    // Inside the window: as tall as fits with a margin.
    let body_h = body_h.min(area.h - 2.0 * 12.0 - (10.0 + 48.0 + 8.0 + 10.0)).max(120.0);
    let h = 10.0 + 48.0 + 8.0 + body_h + 10.0;
    let r = RectF::new(area.x + (area.w - w) / 2.0, area.y + ((area.h - h) / 2.0).max(0.0), w, h);
    f.panel("ql", r, 26.0);
    f.hit(r, FileAction::Nothing);
    // Header: icon, name over meta, close button.
    let hy = r.y + 10.0 + 4.0;
    thumb::art(f, app, &e, r.x + 16.0, hy + 8.0, 24.0);
    let name = f.ts(15.0, 600, f.text1());
    f.line(r.x + 16.0 + 24.0 + 12.0, hy, 20.0, m.ellipsize(&e.name, w - 140.0, &name), name);
    let size = app.size_text(&e);
    let meta = format!("{} · {} · изменён {}", kind_name(&e), size, modified(&e));
    let ms = f.ts(12.0, 400, f.text2());
    f.line(r.x + 52.0, hy + 20.0, 16.0, m.ellipsize(&meta, w - 140.0, &ms), ms);
    let x = RectF::new(r.x + r.w - 16.0 - 32.0, hy + 4.0, 32.0, 32.0);
    f.liquid("qlx", x, &Glass::button(x.h, Tint::Clear, &f.ground()).pressed(f.press(&FileAction::CloseQuickLook)));
    f.icon(RectF::new(x.x + 9.0, x.y + 9.0, 14.0, 14.0), Icon::Close, f.text1());
    f.hit(x, FileAction::CloseQuickLook);
    // Body tile.
    let b = RectF::new(r.x + 10.0, r.y + 10.0 + 48.0 + 8.0, r.w - 20.0, body_h);
    well(f, app, &e, preview, b, m);
}

/// Quick Look as a window of its own: the tile fills it, under a line of
/// what the file is (its name is the window's title).
pub(super) fn look_alone(f: &mut F, app: &mut FilesApp, e: &nova_files::Entry, area: RectF, m: &mut dyn Measure) {
    let preview = app.preview(e);
    let size = app.size_text(e);
    let meta = format!("{} · {} · изменён {}", kind_name(e), size, modified(e));
    let ms = f.ts(12.0, 400, f.text2());
    f.line(area.x + 16.0, area.y + 6.0, 16.0, m.ellipsize(&meta, area.w - 32.0, &ms), ms);
    let b = RectF::new(area.x + 10.0, area.y + 28.0, area.w - 20.0, area.h - 38.0);
    well(f, app, e, preview, b, m);
}

/// The tile with what Quick Look shows of `e`.
fn well(f: &mut F, app: &mut FilesApp, e: &nova_files::Entry, preview: Preview, b: RectF, m: &mut dyn Measure) {
    f.well("qlbody", b, 16.0);
    let size = app.size_text(e);
    let inner = RectF::new(b.x + 20.0, b.y + 20.0, b.w - 40.0, b.h - 40.0);
    let info = f.ts(13.0, 400, f.text2());
    match preview {
        Preview::Text(lines) => {
            let card = RectF::new(inner.x, inner.y, inner.w, inner.h);
            f.field_glass("qltext", card, 12.0, false);
            let mono = TextStyle { size: 12.5, weight: 400, color: f.text1(), mono: true, read: 0, tracking: 0.0, italic: false };
            for (k, l) in lines.iter().take(((card.h - 32.0) / 21.0) as usize).enumerate() {
                f.line(card.x + 16.0, card.y + 16.0 + k as f32 * 21.0, 21.0, m.ellipsize(l, card.w - 32.0, &mono), mono);
            }
        }
        Preview::Document(paras) => super::office::document(f, &paras, inner, m),
        Preview::Table(sheet) => super::office::table(f, &sheet, inner, m),
        Preview::Folder { items, size } => {
            let s = 120.0;
            let top = inner.y + (inner.h - s - 12.0 - 18.0) / 2.0;
            f.art(e, inner.x + (inner.w - s) / 2.0, top, s);
            let text = format!("{} · {}", nova_words::count(items, nova_files::OBJECTS), size.map(nova_words::size).unwrap_or_else(|| "—".into()));
            center(f, inner, top + s + 12.0, &text, info, m);
        }
        Preview::Picture(p) => {
            let room = RectF::new(b.x + PICTURE_PAD, b.y + PICTURE_PAD, b.w - 2.0 * PICTURE_PAD, b.h - 2.0 * PICTURE_PAD);
            let k = (room.w / p.width.max(1) as f32).min(room.h / p.height.max(1) as f32).min(1.0);
            let (pw, ph) = (p.width as f32 * k, p.height as f32 * k);
            let rect = RectF::new((room.x + (room.w - pw) / 2.0).round(), (room.y + (room.h - ph) / 2.0).round(), pw, ph);
            f.out.push(nova_app::Prim::Bitmap { rect, bitmap: bitmap(&p), src: None });
        }
        Preview::Icon | Preview::Loading => {
            // A video's frame (or a picture's thumbnail while it is read),
            // made as big as the tile; the icon-sized one stands in until then.
            let room = RectF::new(b.x + PICTURE_PAD, b.y + PICTURE_PAD, b.w - 2.0 * PICTURE_PAD, b.h - 2.0 * PICTURE_PAD);
            if let Some(p) = app.thumb_for_room(e, room.w, room.h) {
                let rect = frame_rect(room, p.width, p.height, app.scale() as f32);
                f.out.push(nova_app::Prim::Bitmap { rect, bitmap: thumb::bitmap(&p), src: None });
                return;
            }
            let s = 120.0;
            let top = inner.y + (inner.h - s - 12.0 - 18.0) / 2.0;
            thumb::art(f, app, e, inner.x + (inner.w - s) / 2.0, top, s);
            center(f, inner, top + s + 12.0, &format!("{} · {size}", kind_name(e)), info, m);
        }
    }
}

/// Where a frame of `w`×`h` px, made for `room` at `scale` px per logical
/// px, goes in it: fitted and centred, the way a picture is. A frame made
/// at the cache's largest size for a bigger room is drawn as big as the
/// room; one smaller than that (its source had no more) keeps its size.
fn frame_rect(room: RectF, w: u32, h: u32, scale: f32) -> RectF {
    let (pw, ph) = (w.max(1) as f32 / scale, h.max(1) as f32 / scale);
    let mut k = (room.w / pw).min(room.h / ph);
    if w.max(h) < nova_files::ops::thumb::standard_side(u32::MAX) {
        k = k.min(1.0);
    }
    let (pw, ph) = (pw * k, ph * k);
    RectF::new((room.x + (room.w - pw) / 2.0).round(), (room.y + (room.h - ph) / 2.0).round(), pw, ph)
}

pub(super) fn toast(f: &mut F, text: &str, area: RectF, m: &mut dyn Measure) {
    let st = f.ts(toast::SIZE, toast::WEIGHT, f.text1());
    // Centred above the path bar.
    let t = toast::lay(text, area, g::FOOT_BLOCK + 12.0, 0.0, &st, m);
    f.panel("toast", t.rect, t.radius());
    f.line(t.text_x, t.rect.y, t.rect.h, t.text, st);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{theme, Mono};
    use super::*;
    use nova_app::Prim;
    use nova_files::{ops::Picture, Entry};
    use nova_theme::Mode;

    #[test]
    fn a_frame_fills_its_room_and_a_small_one_keeps_its_size() {
        let room = RectF::new(10.0, 20.0, 700.0, 500.0);
        // 16:9 at the largest size, scale 1: as wide as the room.
        let r = frame_rect(room, 1024, 576, 1.0);
        assert_eq!((r.x, r.w.round(), r.h.round()), (10.0, 700.0, 394.0));
        // The largest at scale 2 is 512 logical px: drawn up to the room.
        assert_eq!(frame_rect(room, 1024, 576, 2.0).w.round(), 700.0);
        // A thumbnailer that gave only 64 px: not blown up.
        let r = frame_rect(room, 64, 64, 1.0);
        assert_eq!((r.w, r.x), (64.0, 328.0));
    }

    /// #1794: Quick Look drew a video's frame at an icon's 120 px in the
    /// middle of a big window. Its frame is in the cache here (no ffmpeg
    /// needed); the window must show it as big as its tile.
    #[test]
    fn a_videos_frame_is_as_big_as_the_window_not_an_icon() {
        nova_app::prints::alone("ui::overlay::tests::a_videos_frame_is_as_big_as_the_window_not_an_icon", || {
            let root = std::env::temp_dir().join(format!("nova-files-look-frame-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let home = root.join("home");
            std::fs::create_dir_all(&home).unwrap();
            std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
            let clip = home.join("clip.mp4");
            // No picture, no text: Quick Look has only its thumbnail.
            std::fs::write(&clip, [0u8, 0, 0, 0x18, 0x66, 0x74, 0x79, 0x70, 0, 0xff, 0xfe, 0]).unwrap();
            let frame = Picture { width: 1024, height: 576, rgba: std::sync::Arc::new([40, 80, 200, 255].repeat(1024 * 576)) };
            nova_files::ops::thumb::keep(&clip, &frame);
            let mut app = FilesApp::new(&home);
            app.wait_idle();
            let e = Entry::from_path(&clip).unwrap();
            let t = theme();
            for mode in [Mode::Light, Mode::Dark] {
                let frames = |app: &mut FilesApp| {
                    let prims = crate::ui::look_body(app, &e, (720.0, 560.0), &t, mode, &mut Mono);
                    prims.into_iter().filter_map(|p| if let Prim::Bitmap { rect, .. } = p { Some(rect) } else { None }).collect::<Vec<_>>()
                };
                frames(&mut app);
                app.wait_idle();
                let shown = frames(&mut app);
                assert_eq!(shown.len(), 1, "{mode:?}: one frame, {shown:?}");
                assert!(shown[0].w > 600.0 && shown[0].h > 300.0, "{mode:?}: the frame fills the window, not an icon's 120 px: {:?}", shown[0]);
            }
            std::fs::remove_dir_all(root).unwrap();
        });
    }
}
