// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A screenshot made ready to publish, as the agent asked of `screenshot`:
//! laid on an opaque background (no transparency to turn black in a
//! viewer), a margin around it, private parts pixelated. A saved picture
//! with a blur is asked of NovaOS without saving, blurred in memory and
//! only then written, whole, to the user's screenshots folder: the raw
//! picture never reaches the disk, not even when blurring fails. Without
//! a blur the file NovaOS saved is processed in place, as before.

mod pixels;
mod place;

use crate::host::{connect, nova};
use nova_anim::RectF;
use nova_ipc::{Frame, Message, Request, Screenshot};
use nova_settings::{SectionId, SectionModel};
use nova_shot::{image as picture, mark::Width, Image};
use place::{Map, Place};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A block of the blur covers this many logical pixels at least: a line
/// of the shell's text, so no letter survives it.
const BLUR_LOGICAL: f32 = 16.0;
/// Pictures NovaOS sends are a screen at most; more is not a screenshot.
const MAX_PIXELS: u64 = 120_000_000;

/// What the agent asked to be done to the picture.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Publish {
    /// Opaque colour under the picture; `None`: kept as it is.
    background: Option<[u8; 3]>,
    /// Margin around it, logical pixels.
    padding: f32,
    /// Rects to pixelate, logical desktop pixels.
    blur: Vec<Frame>,
    /// Rects to pixelate, pixels of the picture sent back.
    blur_px: Vec<RectF>,
}

impl Publish {
    /// From the arguments of `screenshot`, checked before NovaOS is asked.
    pub(super) fn read(args: &Value) -> Result<Self, String> {
        let background = match &args["background"] {
            Value::Null => None,
            v => background(v.as_str().ok_or("background must be text")?)?,
        };
        let padding = match &args["padding"] {
            Value::Null => 0.0,
            v => v.as_f64().filter(|p| (0.0..=1000.0).contains(p)).ok_or("padding must be 0 to 1000 logical pixels")? as f32,
        };
        let rects = |key: &str| -> Result<Vec<[f32; 4]>, String> {
            match &args[key] {
                Value::Null => Ok(Vec::new()),
                Value::Array(list) => list.iter().map(|r| super::numbers::<4>(r, key)).collect(),
                _ => Err(format!("{key} must be a list of [x, y, width, height]")),
            }
        };
        let blur = rects("blur")?.into_iter().map(|[x, y, w, h]| Frame { x, y, w, h }).collect();
        let blur_px = rects("blur_px")?.into_iter().map(|[x, y, w, h]| RectF::new(x, y, w, h)).collect();
        Ok(Publish { background, padding, blur, blur_px })
    }

    /// The screenshot `req` asks for, made ready: as NovaOS sends it when
    /// nothing is asked of it; a picture to keep with a blur is saved here,
    /// not by NovaOS.
    pub(super) fn take(&self, req: &Request) -> Result<Screenshot, String> {
        match req {
            _ if *self == Publish::default() => connect()?.screenshot(req).map_err(nova),
            Request::Screenshot { save: true, max_size, .. } if self.hides() => self.save(req, *max_size),
            _ => self.apply(connect()?.screenshot(req).map_err(nova)?, req),
        }
    }

    /// A blur was asked: what is under it must never reach the disk raw.
    fn hides(&self) -> bool {
        !self.blur.is_empty() || !self.blur_px.is_empty()
    }

    /// `shot`, taken for `req`, processed: the file NovaOS saved it to
    /// (never with a blur, see [`Publish::take`]) rewritten whole, the
    /// picture in the reply too.
    fn apply(&self, mut shot: Screenshot, req: &Request) -> Result<Screenshot, String> {
        let place = self.place(req, shot.area)?;
        let inline = decode(&shot.png_bytes().ok_or("NovaOS sent no image")??)?;
        if let Some(path) = shot.path.as_deref().map(Path::new) {
            let full = picture::load_png(path)?;
            let k = full.width as f32 / (inline.width as f32).max(1.0);
            let full = self.process(full, place, k)?;
            let png = picture::encode_png(full.width, full.height, &full.rgba)?;
            nova_paths::file::write_atomic(path, &png).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let inner = inline.width;
        let out = self.process(inline, place, 1.0)?;
        use base64::Engine;
        shot.png = Some(base64::engine::general_purpose::STANDARD.encode(picture::encode_png(out.width, out.height, &out.rgba)?));
        (shot.width, shot.height) = (out.width, out.height);
        shot.area = shot.area.map(|a| padded(a, inner, out.width));
        Ok(shot)
    }

    /// `req` kept as the user's screenshots are, processed before it is
    /// written: NovaOS sends the whole picture in the reply (`save` off,
    /// no `max_size`), the file gets it processed at its own size, the
    /// reply at `max_size`. A failure before the file is written leaves none;
    /// nothing here fails after the write.
    fn save(&self, req: &Request, max_size: Option<u32>) -> Result<Screenshot, String> {
        let (dir, shot) = take_whole(req)?;
        let place = self.place(req, shot.area)?;
        let (full, shown) = decode_fitted(&shot.png_bytes().ok_or("NovaOS sent no image")??, max_size)?;
        let k = full.width as f32 / (shown.width as f32).max(1.0);
        let full = self.process(full, place, k)?;
        let file = picture::encode_png(full.width, full.height, &full.rgba)?;
        drop(full);
        let inner = shown.width;
        let out = self.process(shown, place, 1.0)?;
        let png = picture::encode_png(out.width, out.height, &out.rgba)?;
        let kept = keep(&dir, "", &file)?;
        use base64::Engine;
        let png = Some(base64::engine::general_purpose::STANDARD.encode(png));
        let area = shot.area.map(|a| padded(a, inner, out.width));
        Ok(Screenshot { width: out.width, height: out.height, path: Some(kept.display().to_string()), png, area })
    }

    /// What the picture shows, when logical pixels must be placed on it:
    /// the part of the desktop NovaOS says the picture shows (`area`, told
    /// with the capture, so a window that moves after it takes no blur
    /// along); asked of NovaOS only when an older one does not say.
    fn place(&self, req: &Request, area: Option<Frame>) -> Result<Place, String> {
        if self.blur.is_empty() && self.padding == 0.0 {
            return Ok(Place::Unknown);
        }
        if let Some(area) = area.filter(|a| a.w > 0.0 && a.h > 0.0) {
            return Ok(Place::Covers(area));
        }
        let asked = connect().and_then(|mut c| {
            let outputs = c.outputs().map_err(nova)?;
            let windows = if matches!(req, Request::Screenshot { window: Some(_), .. }) { c.windows().map_err(nova)? } else { Vec::new() };
            Ok(place::of(req, &outputs, &windows))
        });
        match asked {
            Ok(p) => Ok(p),
            // The margin can do without: it is then in the picture's pixels.
            Err(_) if self.blur.is_empty() => Ok(Place::Unknown),
            Err(e) => Err(format!("blur: where the picture lies is not known ({e}); give blur_px in the picture's pixels")),
        }
    }

    /// One picture: `k` of its pixels to one of the picture sent back.
    fn process(&self, mut img: Image, place: Place, k: f32) -> Result<Image, String> {
        let map = Map::of(place, &img);
        if map.is_none() && !self.blur.is_empty() {
            return Err("blur: where the picture lies on the desktop is not known; give blur_px in the picture's pixels".into());
        }
        let scale = map.map_or(k, |m| m.scale());
        let mut rects: Vec<RectF> = self.blur.iter().filter_map(|r| map.and_then(|m| m.rect(*r))).collect();
        rects.extend(self.blur_px.iter().map(|r| RectF::new(r.x * k, r.y * k, r.w * k, r.h * k)));
        if let Some(bg) = self.background {
            pixels::over(&mut img, bg);
        }
        let unit = (img.width.max(img.height) as f32 / 1600.0).max(1.0);
        let block = (BLUR_LOGICAL * scale).max(Width::Thick.block(unit));
        img = pixels::blur(img, &rects, block);
        let fill = self.background.map_or([0; 4], |[r, g, b]| [r, g, b, 255]);
        Ok(pixels::pad(img, (self.padding * scale).round() as u32, fill))
    }
}

/// The part of the desktop a picture `outer` pixels wide shows, when `inner` of them showed `area` before a margin
/// was put around it: the margin lies around `area` too, so `shot:` pixels land where they are (#2814).
fn padded(area: Frame, inner: u32, outer: u32) -> Frame {
    let m = outer.saturating_sub(inner) as f32 / 2.0 * area.w / inner.max(1) as f32;
    Frame { x: area.x - m, y: area.y - m, w: area.w + 2.0 * m, h: area.h + 2.0 * m }
}

/// `white`, `black`, `#RRGGBB`; `transparent` (or nothing): none.
fn background(name: &str) -> Result<Option<[u8; 3]>, String> {
    let hex = |h: &str| u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8]);
    match name.to_ascii_lowercase().as_str() {
        "transparent" => Ok(None),
        "white" => Ok(Some([255; 3])),
        "black" => Ok(Some([0; 3])),
        other => other.strip_prefix('#').and_then(hex).map(Some).ok_or(format!("background {name}: white, black, #RRGGBB or transparent")),
    }
}

/// What screenshot `req` shows, whole and in memory, and the folder a
/// picture made of it is kept in. The folder comes first: one that cannot
/// be told takes no picture. NovaOS is asked with `save` off, no `path`
/// and no `max_size`: it writes nothing and sends the picture at its size.
pub(in crate::tools::shots) fn take_whole(req: &Request) -> Result<(PathBuf, Screenshot), String> {
    let Request::Screenshot { window, frame, region, output, cursor, .. } = req.clone() else { return Err("not a screenshot".into()) };
    let dir = folder()?;
    let whole = Request::Screenshot { window, frame, region, output, path: None, cursor, max_size: None, save: false };
    let shot = connect()?.screenshot(&whole).map_err(nova)?;
    if shot.path.is_some() {
        // Refused, and nothing removed: a wrong reply does not prove this request made that file.
        return Err("NovaOS saved the picture itself; it must send it in the reply".into());
    }
    Ok((dir, shot))
}

/// A finished picture kept in `dir` as the user's screenshots are named,
/// `suffix` after the name: whole, never over another file.
pub(in crate::tools::shots) fn keep(dir: &Path, suffix: &str, png: &[u8]) -> Result<PathBuf, String> {
    let base = nova_screenshot::files::base_name(nova_time::local_now(), None);
    nova_screenshot::files::write_new_whole(dir, &format!("{base}{suffix}"), png).map_err(|e| format!("{}: {e}", dir.display()))
}

/// PNG bytes as a premultiplied picture.
pub(in crate::tools::shots) fn decode(png: &[u8]) -> Result<Image, String> {
    let (width, height, rgba) = nova_image::decode(png, MAX_PIXELS)?;
    Ok(premultiplied(width, height, rgba))
}

fn premultiplied(width: u32, height: u32, mut rgba: Vec<u8>) -> Image {
    nova_image::premultiply(&mut rgba);
    Image { width, height, rgba }
}

/// The whole picture and the one sent back, its longest side at most
/// `max_size`, fitted as NovaOS fits the picture of its reply.
fn decode_fitted(png: &[u8], max_size: Option<u32>) -> Result<(Image, Image), String> {
    let (width, height, rgba) = nova_image::decode(png, MAX_PIXELS)?;
    let (w, h, small) = nova_screenshot::pixels::fit(width, height, &rgba, max_size);
    let shown = premultiplied(w, h, small.into_owned());
    Ok((premultiplied(width, height, rgba), shown))
}

/// The folder the user's screenshots go to, as the NovaOS that takes them
/// says in Settings → Снимки и запись экрана: as a full path, never by
/// this process's `~` (a caged agent's home is not the compositor's).
fn folder() -> Result<PathBuf, String> {
    let req = Request::SettingsModel { section: SectionId::Screenshots.key().into(), watch: false };
    match connect()?.request(&req).map_err(nova)? {
        Message::SettingsModel { model } => match *model {
            SectionModel::Screenshots(m) => {
                absolute(&m).ok_or_else(|| "NovaOS did not say where screenshots go as a full path: it is older than this nova-mcp".into())
            }
            _ => Err("NovaOS did not say where screenshots go".into()),
        },
        other => Err(format!("NovaOS answered {other:?}")),
    }
}

/// `dir` of the model; from an older NovaOS, `path` when it has no `~`.
fn absolute(m: &nova_settings::ShotsModel) -> Option<PathBuf> {
    [&m.dir, &m.path].into_iter().map(PathBuf::from).find(|p| p.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::super::fake::{files_in, screen, screen_at, AREA, SCREEN};
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_are_read_and_checked() {
        assert_eq!(Publish::read(&json!({})).unwrap(), Publish::default(), "nothing asked: the picture as it is");
        let p = Publish::read(&json!({ "background": "White", "padding": 24, "blur": [[10, 20, 30, 40]], "blur_px": [[1, 2, 3, 4]] })).unwrap();
        assert_eq!(p.background, Some([255, 255, 255]));
        assert_eq!(p.padding, 24.0);
        assert_eq!(p.blur, vec![Frame { x: 10.0, y: 20.0, w: 30.0, h: 40.0 }]);
        assert_eq!(p.blur_px, vec![RectF::new(1.0, 2.0, 3.0, 4.0)]);
        assert_eq!(Publish::read(&json!({ "background": "#1C2b3D" })).unwrap().background, Some([0x1c, 0x2b, 0x3d]));
        assert_eq!(Publish::read(&json!({ "background": "transparent" })).unwrap(), Publish::default());
        for bad in [json!({ "background": "pink" }), json!({ "background": "#12345" }), json!({ "padding": -1 }), json!({ "blur": [[1, 2, 3]] }), json!({ "blur_px": 5 })] {
            assert!(Publish::read(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_padded_screenshot_aims_clicks_where_its_pixels_are() {
        let fake = screen("padded-aim", None);
        let out = crate::tools::shots::call("screenshot", &json!({ "padding": 10, "max_size": 400 })).unwrap().unwrap();
        drop(fake);
        let text = out[0]["text"].as_str().unwrap();
        let n: u64 = text[..text.find(": the picture").expect(text)].rsplit(' ').next().unwrap().parse().expect(text);
        // The 400×200 picture of the 400×200 AREA, a 10-pixel margin around it: its corner is picture 10,10.
        let (args, _) = crate::tools::aim::resolve("click", &json!({ "shot": n, "x": 10, "y": 10 })).unwrap();
        let (x, y) = (args["x"].as_f64().unwrap(), args["y"].as_f64().unwrap());
        assert!((x - AREA.x as f64).abs() < 0.5 && (y - AREA.y as f64).abs() < 0.5, "the content's corner lands at {x},{y}; told: {text}");
        let (args, _) = crate::tools::aim::resolve("click", &json!({ "shot": n, "x": 410, "y": 210 })).unwrap();
        let (x, y) = (args["x"].as_f64().unwrap(), args["y"].as_f64().unwrap());
        assert!((x - (AREA.x + AREA.w) as f64).abs() < 0.5 && (y - (AREA.y + AREA.h) as f64).abs() < 0.5, "and its far corner at {x},{y}");
    }

    #[test]
    fn a_framed_window_on_white_comes_out_opaque_with_its_margin() {
        // A 4×2 picture: body opaque in the middle, a half shadow at the sides.
        let row = [[0, 0, 0, 128], [200, 10, 10, 255], [200, 10, 10, 255], [0, 0, 0, 128]].concat();
        let img = Image { width: 4, height: 2, rgba: row.repeat(2) };
        let p = Publish { background: Some([255; 3]), padding: 1.0, ..Default::default() };
        let out = p.process(img, Place::Framed(Frame { x: 50.0, y: 50.0, w: 2.0, h: 2.0 }), 1.0).unwrap();
        assert_eq!((out.width, out.height), (6, 4), "a logical pixel of margin at scale 1");
        assert!(out.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "opaque everywhere");
        assert_eq!(out.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(out.pixel(1, 1), [127, 127, 127, 255], "the shadow on white is grey, not black");
        assert_eq!(out.pixel(2, 1), [200, 10, 10, 255]);
    }

    fn saved(max_size: u32) -> Request {
        Request::Screenshot { window: None, frame: false, region: None, output: None, path: None, cursor: false, max_size: Some(max_size), save: true }
    }

    #[test]
    fn the_folder_is_the_full_path_novaos_tells_never_this_process_home() {
        let model = |path: &str, dir: &str| nova_settings::ShotsModel { path: path.into(), dir: dir.into(), ..Default::default() };
        assert_eq!(absolute(&model("~/Изображения/Снимки экрана", "/home/u/Изображения/Снимки экрана")), Some("/home/u/Изображения/Снимки экрана".into()));
        assert_eq!(absolute(&model("~/Изображения/Снимки экрана", "")), None, "an older NovaOS's `~` is not guessed");
        assert_eq!(absolute(&model("/mnt/shots", "")), Some("/mnt/shots".into()));
    }

    #[test]
    fn a_blurred_picture_reaches_the_disk_only_blurred_whole_and_at_its_size() {
        let folder = std::env::temp_dir().join(format!("nova-mcp-blur-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let fake = screen("blur-saved", Some(folder.clone()));
        let p = Publish::read(&json!({ "blur_px": [[0, 0, 100, 100]] })).unwrap();
        let shot = p.take(&saved(400)).unwrap();
        assert_eq!((shot.width, shot.height), (400, 200), "the reply at max_size");
        assert!(matches!(fake.seen().as_slice(), [Request::SettingsModel { .. }, Request::Screenshot { save: false, max_size: None, .. }]), "{:?}", fake.seen());
        let path = PathBuf::from(shot.path.unwrap());
        assert_eq!(files_in(&folder), vec![path.clone()], "one file, no temporary one beside it");
        assert!(path.file_name().unwrap().to_string_lossy().starts_with("Снимок экрана "), "named as the user's are");
        let (w, h, file) = nova_image::decode(&std::fs::read(&path).unwrap(), MAX_PIXELS).unwrap();
        assert_eq!((w, h), SCREEN, "the file keeps the whole picture's size");
        let px = |x: u32, y: u32| &file[((y * w + x) * 4) as usize..][..4];
        for (x, y) in [(0, 0), (64, 64), (150, 190)] {
            assert_eq!(px(x, y), px(x + 1, y), "pixelated at {x},{y}: no raw neighbour survives");
        }
        assert_ne!(px(600, 300), px(601, 300), "the rest is the picture as taken");
        drop(fake);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_failure_while_making_it_ready_leaves_no_file_at_all() {
        let folder = std::env::temp_dir().join(format!("nova-mcp-blur-failed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        // Logical blur needs to know where the picture lies: an older NovaOS
        // says nothing with the picture, and this one tells no monitors.
        let fake = screen_at("blur-failed", Some(folder.clone()), None);
        let p = Publish::read(&json!({ "blur": [[0, 0, 100, 100]] })).unwrap();
        assert!(p.take(&saved(400)).unwrap_err().contains("blur"));
        assert!(fake.seen().iter().any(|r| matches!(r, Request::Screenshot { save: false, .. })), "the picture was taken, in memory");
        assert!(files_in(&folder).is_empty(), "nothing of it on the disk: {:?}", files_in(&folder));
        // A folder that cannot be told: no picture is taken at all.
        drop(fake);
        let fake = screen("blur-nofolder", None);
        assert!(p.take(&saved(400)).is_err());
        assert!(!fake.seen().iter().any(|r| matches!(r, Request::Screenshot { .. })), "{:?}", fake.seen());
    }

    /// Review 716: a logical blur placed by monitors and windows asked
    /// after the capture misses what moved in between. It is placed by the
    /// part of the desktop NovaOS says the picture shows, told with it.
    #[test]
    fn a_logical_blur_lies_where_the_capture_says_the_picture_is() {
        let folder = std::env::temp_dir().join(format!("nova-mcp-blur-area-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let fake = screen("blur-area", Some(folder.clone()));
        // 100×100 logical at the picture's top left corner: 200×200 of its pixels at scale 2.
        let p = Publish::read(&json!({ "blur": [[AREA.x, AREA.y, 100, 100]] })).unwrap();
        let shot = p.take(&saved(400)).unwrap();
        assert!(!fake.seen().iter().any(|r| matches!(r, Request::Outputs | Request::Windows)), "no geometry asked after: {:?}", fake.seen());
        let (w, _, file) = nova_image::decode(&std::fs::read(shot.path.unwrap()).unwrap(), MAX_PIXELS).unwrap();
        let px = |x: u32, y: u32| &file[((y * w + x) * 4) as usize..][..4];
        for (x, y) in [(0, 0), (100, 100), (198, 198)] {
            assert_eq!(px(x, y), px(x + 1, y), "pixelated at {x},{y}");
        }
        assert_ne!(px(300, 300), px(301, 300), "past it, the picture as taken");
        drop(fake);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A wrong reply — a path though save was off — is refused, and the
    /// file it names is left as it is: the reply does not prove this
    /// request made it.
    #[test]
    fn a_reply_with_a_path_is_refused_and_the_file_it_names_stays() {
        let folder = std::env::temp_dir().join(format!("nova-mcp-blur-wrong-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let theirs = folder.join("Снимок экрана уже был.png");
        std::fs::write(&theirs, b"theirs").unwrap();
        let (dir, named) = (folder.clone(), theirs.clone());
        let fake = super::super::fake::Fake::start("blur-wrong", move |req| match req {
            Request::SettingsModel { .. } => {
                let model = nova_settings::ShotsModel { dir: dir.display().to_string(), ..Default::default() };
                Message::SettingsModel { model: Box::new(model.into()) }
            }
            _ => {
                let png = nova_image::encode_png(2, 2, &[0; 16]).unwrap();
                Message::Screenshot(Screenshot { path: Some(named.display().to_string()), ..Screenshot::inline(2, 2, &png) })
            }
        });
        let p = Publish::read(&json!({ "blur_px": [[0, 0, 1, 1]] })).unwrap();
        assert!(p.take(&saved(400)).unwrap_err().contains("must send it in the reply"));
        assert!(fake.seen().iter().any(|r| matches!(r, Request::Screenshot { save: false, path: None, .. })), "{:?}", fake.seen());
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs", "the file the reply names is left as it is");
        assert_eq!(files_in(&folder), vec![theirs], "nothing else written");
        drop(fake);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_saved_picture_without_a_blur_is_saved_by_novaos_as_before() {
        // This NovaOS refuses to save: the request shows the way it went.
        let fake = screen("plain-saved", Some(std::env::temp_dir()));
        let p = Publish::read(&json!({ "background": "white", "padding": 8 })).unwrap();
        assert!(p.take(&saved(400)).is_err());
        assert!(matches!(fake.seen().as_slice(), [Request::Screenshot { save: true, max_size: Some(400), .. }]), "{:?}", fake.seen());
    }

    #[test]
    fn logical_blur_needs_a_known_place_but_pixel_blur_does_not() {
        let img = Image { width: 8, height: 8, rgba: [10, 20, 30, 255].repeat(64) };
        let logical = Publish { blur: vec![Frame { x: 0.0, y: 0.0, w: 4.0, h: 4.0 }], ..Default::default() };
        assert!(logical.process(img.clone(), Place::Unknown, 1.0).is_err());
        let px = Publish { blur_px: vec![RectF::new(0.0, 0.0, 4.0, 4.0)], ..Default::default() };
        assert_eq!(px.process(img, Place::Unknown, 1.0).unwrap().width, 8);
    }
}
