// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_app::{Key, KeyEvent, Mods, Request};
use std::sync::Arc;

/// A folder with three pictures: a.png (2000×1000), b.png (40×20), c.png.
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nova-view-win-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, w, h) in [("a.png", 2000, 1000), ("b.png", 40, 20), ("c.png", 300, 300)] {
        let mut out = Vec::new();
        let mut enc = png_encoder(&mut out, w, h);
        enc.write_image_data(&vec![120u8; (w * h * 4) as usize]).unwrap();
        drop(enc);
        std::fs::write(dir.join(name), out).unwrap();
    }
    std::fs::write(dir.join("notes.txt"), b"x").unwrap();
    dir
}

fn png_encoder(out: &mut Vec<u8>, w: u32, h: u32) -> png::Writer<&mut Vec<u8>> {
    let mut enc = png::Encoder::new(out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap()
}

struct Mono;
impl Measure for Mono {
    fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

fn draw(w: &mut ViewWindow) -> Vec<Prim> {
    draw_at(w, 1.0)
}

/// [`draw`] on a screen of `scale`.
fn draw_at(w: &mut ViewWindow, scale: f64) -> Vec<Prim> {
    let theme = nova_app::look::load_theme();
    let look = Look { size: (1000.0, 700.0), theme: &theme, mode: nova_app::Mode::Light, focused: true, scale, now: Instant::now(), motion: true, strip: None };
    let mut out = Vec::new();
    w.draw(&look, &mut Mono, &mut out);
    out
}

/// Wake and draw until `done` holds (the workers run on threads).
fn settle(w: &mut ViewWindow, done: impl Fn(&ViewWindow, &[Prim]) -> bool) -> Vec<Prim> {
    for _ in 0..1000 {
        w.wake(&mut Cx::default());
        let prims = draw(w);
        if done(w, &prims) {
            return prims;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never settled");
}

fn has_picture(prims: &[Prim]) -> bool {
    prims.iter().any(|p| matches!(p, Prim::Bitmap { .. }))
}

fn key(w: &mut ViewWindow, key: Key, mods: Mods) -> Cx {
    let mut cx = Cx::default();
    w.event(&mut cx, Event::Key(KeyEvent { key, mods, text: None, repeat: false }));
    cx
}

const CMD: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };

#[test]
fn the_picture_shows_fitted_and_arrows_go_through_the_folder() {
    let dir = folder("arrows");
    let mut w = ViewWindow::open(Some(dir.join("b.png")), Arc::new(|| {}));
    let prims = settle(&mut w, |_, p| has_picture(p));
    let texts: Vec<String> = prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
    assert!(texts.iter().any(|t| t == "b.png"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("40 × 20") && t.ends_with("2 из 3")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "100 %"), "a small picture keeps its pixels");
    key(&mut w, Key::Right, Mods::default());
    settle(&mut w, |w, p| w.picture.as_ref().is_some_and(|(_, p)| p.width == 300) && has_picture(p));
    assert_eq!(w.path.as_deref(), Some(dir.join("c.png").as_path()));
    key(&mut w, Key::Right, Mods::default());
    assert_eq!(w.path.as_deref(), Some(dir.join("c.png").as_path()), "the last stays");
    key(&mut w, Key::Left, Mods::default());
    key(&mut w, Key::Left, Mods::default());
    settle(&mut w, |w, _| w.picture.as_ref().is_some_and(|(_, p)| p.width == 2000));
    assert_eq!(w.title(), "a.png");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn zoom_steps_fit_and_actual_pixels_and_esc_backs_out() {
    let dir = folder("zoom");
    let mut w = ViewWindow::open(Some(dir.join("a.png")), Arc::new(|| {}));
    settle(&mut w, |_, p| has_picture(p));
    let fit = w.view.unwrap();
    assert!(fit.k < 1.0 && !fit.zoomed());
    assert!(draw(&mut w).iter().any(|p| matches!(p, Prim::Text { text, .. } if text == "По размеру")));
    key(&mut w, Key::Char('+'), CMD);
    draw(&mut w);
    assert!(w.view.unwrap().k > fit.k);
    key(&mut w, Key::Char('0'), CMD);
    draw(&mut w);
    assert_eq!(w.view.unwrap(), fit);
    key(&mut w, Key::Char('1'), CMD);
    draw(&mut w);
    assert_eq!(w.view.unwrap().k, 1.0);
    // A drag moves the zoomed picture.
    let before = w.view.unwrap().region;
    let mut cx = Cx::default();
    w.event(&mut cx, Event::Press { pos: (500.0, 400.0), button: Button::Left, clicks: 1, mods: Mods::default() });
    w.event(&mut cx, Event::Motion { pos: (400.0, 400.0), mods: Mods::default() });
    w.event(&mut cx, Event::Release { pos: (400.0, 400.0), button: Button::Left, mods: Mods::default() });
    draw(&mut w);
    assert!((w.view.unwrap().region.x - before.x - 100.0).abs() < 0.5, "{before:?} → {:?}", w.view.unwrap().region);
    assert!(key(&mut w, Key::Escape, Mods::default()).requests().is_empty(), "Esc fits first");
    draw(&mut w);
    assert!(!w.view.unwrap().zoomed());
    assert!(key(&mut w, Key::Escape, Mods::default()).requests().contains(&Request::Close), "then closes");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn markup_opens_the_picture_and_a_broken_file_says_why() {
    let dir = folder("markup");
    let mut w = ViewWindow::open(Some(dir.join("a.png")), Arc::new(|| {}));
    settle(&mut w, |_, p| has_picture(p));
    let at = w.hits.iter().find(|h| h.act == Act::Markup).unwrap().rect;
    let mut cx = Cx::default();
    let mid = (at.x + at.w / 2.0, at.y + at.h / 2.0);
    w.event(&mut cx, Event::Press { pos: mid, button: Button::Left, clicks: 1, mods: Mods::default() });
    w.event(&mut cx, Event::Release { pos: mid, button: Button::Left, mods: Mods::default() });
    let launched = cx.requests().iter().find_map(|r| if let Request::Launch(argv) = r { Some(argv.clone()) } else { None }).unwrap();
    assert!(launched[0].to_string_lossy().ends_with("nova-shot") && launched[1] == dir.join("a.png").as_os_str());
    assert!(w.moves_window((5.0, 5.0)) && !w.moves_window(mid), "the strip moves the window, not its buttons");
    std::fs::write(dir.join("broken.png"), b"\x89PNG\r\n\x1a\nbroken").unwrap();
    let mut bad = ViewWindow::open(Some(dir.join("broken.png")), Arc::new(|| {}));
    settle(&mut bad, |w, _| w.failed.is_some());
    assert!(draw(&mut bad).iter().any(|p| matches!(p, Prim::Text { text, .. } if text.starts_with("Не удалось открыть"))));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Two pages, 200×100 pt and 100×300 pt (xref left to the reader's repair).
const TWO_PAGES: &[u8] = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>\nendobj\n4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 300] >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";

#[test]
fn a_pdf_shows_its_pages_and_arrows_go_through_them() {
    let dir = folder("pdf");
    std::fs::write(dir.join("doc.pdf"), TWO_PAGES).unwrap();
    let mut w = ViewWindow::open(Some(dir.join("doc.pdf")), Arc::new(|| {}));
    let prims = settle(&mut w, |_, p| has_picture(p));
    let p = &w.picture.as_ref().unwrap().1;
    assert_eq!((p.width, p.height, p.pages), (400, 200, Some((0, 2))), "pages at 144 dpi");
    assert!(prims.iter().any(|p| matches!(p, Prim::Text { text, .. } if text.starts_with("стр. 1 из 2"))));
    assert!(!w.hits.iter().any(|h| h.act == Act::Markup), "«Разметка» takes no PDF");
    key(&mut w, Key::Right, Mods::default());
    settle(&mut w, |_, p| has_picture(p));
    assert_eq!(w.picture.as_ref().unwrap().1.pages, Some((1, 2)));
    key(&mut w, Key::Right, Mods::default());
    assert_eq!(w.path.as_deref(), Some(dir.join("doc.pdf").as_path()), "a PDF's arrows stay in it");
    key(&mut w, Key::Left, Mods::default());
    assert_eq!(w.picture.as_ref().unwrap().1.width, 400);
    std::fs::remove_dir_all(dir).unwrap();
}

/// T47: the zoomed picture's two pans each have a key of their own, and
/// stay stiff: they stop dead at an edge, with no rubber band.
#[test]
fn scroll_keys_each_pan_its_own_and_stiff() {
    let dir = folder("keys");
    let w = ViewWindow::open(Some(dir.join("a.png")), Arc::new(|| {}));
    assert!(w.pan.iter().all(Scroller::is_stiff), "the pans stop dead at an edge, keyed or not");
    let keys: Vec<Option<String>> = w.pan.iter().map(|s| s.key().map(str::to_owned)).collect();
    assert!(keys.iter().all(Option::is_some), "each pan is keyed: {keys:?}");
    assert_ne!(keys[0], keys[1], "the two pans do not share a key");
    std::fs::remove_dir_all(dir).unwrap();
}

/// On a screen of scale 2 the closest zoom is still MAX_ZOOM of the picture's
/// pixels, and there + is off: it would do nothing.
#[test]
fn zoom_in_is_off_at_the_closest_zoom_on_a_scaled_screen() {
    let dir = folder("closest");
    let mut frames = nova_app::prints::Frames::new((1000.0, 700.0), None);
    let mut w = ViewWindow::open(Some(dir.join("a.png")), frames.waker());
    frames.quiet_until(&mut w, has_picture);
    draw_at(&mut w, 2.0);
    assert!(w.hits.iter().any(|h| h.act == Act::ZoomIn), "+ is on while fitted");
    for _ in 0..30 {
        w.zoom_step(true);
        draw_at(&mut w, 2.0);
    }
    let v = w.view.unwrap();
    assert!((v.percent() - MAX_ZOOM).abs() < 1e-3, "at the closest zoom: {}", v.percent());
    let on = w.hits.iter().any(|h| h.act == Act::ZoomIn);
    assert!(!on, "+ stays on at {} %, where it does nothing", v.percent() * 100.0);
    std::fs::remove_dir_all(dir).unwrap();
}
