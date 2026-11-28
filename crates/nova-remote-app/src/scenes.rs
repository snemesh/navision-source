// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own apps' windows drawn here from their scenes (T37): each
//! window's list of pieces drawn by this GPU into a texture of the
//! window's own, with the resources the screen draws with (one device, one
//! raster, one cache of pictures and text: [`Renderer::share`]) and a frame
//! state of its own. The texture goes where the window's pixels would
//! ([`Windows`]), so everything that moves a window moves it as before.
//! A window is drawn again only when it changes: a new frame, a picture it
//! waits for, a hint in motion; once that is on the glass the server hears
//! `Presented{id, serial}`. Its pixels stay until its first scene frame is
//! whole with its pictures, but no longer than [`PIXELS_HOLD`]; a picture
//! not here yet leaves the one drawn there before in its place.

use crate::windows::Windows;
use nova_anim::RectF;
use nova_paint::{Measure, Prim};
use nova_remote_client::apps::motion::Paint;
use nova_remote_client::{apps, Bitmaps};
use nova_remote_protocol::scene::{BitmapRef, Lenient, Piece};
use nova_remote_protocol::surface::{self, SurfaceId};
use nova_render_wgpu::{NoSurfaces, Renderer, Scene};
use nova_theme::{Mode, Theme};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a window that comes by its scene now keeps showing its pixels
/// while its first scene frame waits for its pictures: 300 ms, a wait for
/// the network, not a motion.
pub const PIXELS_HOLD: Duration = Duration::new(0, 300_000_000);

/// An app window's frame as the session applied it.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// The frame's number, for `Presented`.
    pub serial: u64,
    /// The window in logical points.
    pub size: (f32, f32),
    /// Buffer pixels per logical point.
    pub scale: f64,
    /// The app's pieces.
    pub list: Vec<Lenient<Piece>>,
}

/// What moves in the app windows on the Mac's clock, the hints of their
/// frames (the session's `nova_remote_client::apps::Scenes`, each window's
/// `Motion`).
pub trait Motions {
    /// Whether window `id`'s hints move at `now`: it is drawn again for them.
    fn moving(&self, id: SurfaceId, now: Instant) -> bool;
    /// Window `id`'s prims drawn at `now`, in its list's order, each with
    /// its position in the list (the hints' ranges count the list's
    /// positions, a placeholder's and a picture's not here yet among
    /// them); its hints' motions put in.
    fn frame(&mut self, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, now: Instant);
    /// [`Motions::frame`], the parts of the app's own a motion redraws
    /// (the launcher's icons in its wave) drawn with `paint`.
    fn frame_in(&mut self, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, now: Instant, paint: &mut Paint<'_>) {
        let _ = paint;
        self.frame(id, prims, now);
    }
    /// The person's press or wheel over window `id` (in its logical
    /// points): answered here or sent to the server.
    fn input(&mut self, id: SurfaceId, input: apps::Input, now: Instant) -> apps::Route;
}

impl Motions for apps::Scenes {
    fn moving(&self, id: SurfaceId, now: Instant) -> bool {
        self.window(id).is_some_and(|w| w.motion().moving(now))
    }

    fn frame(&mut self, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, now: Instant) {
        motion_frame(self, id, prims, now, None);
    }

    fn frame_in(&mut self, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, now: Instant, paint: &mut Paint<'_>) {
        motion_frame(self, id, prims, now, Some(paint));
    }

    fn input(&mut self, id: SurfaceId, input: apps::Input, now: Instant) -> apps::Route {
        self.window_mut(id).map_or(apps::Route::Server, |w| w.motion_mut().input(input, now))
    }
}

/// Window `id`'s `prims` with its hints' motions put in at `now`, the
/// app's own parts they redraw drawn with `paint`.
fn motion_frame(scenes: &mut apps::Scenes, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, now: Instant, paint: Option<&mut Paint<'_>>) {
    if let Some(w) = scenes.window_mut(id) {
        // The motions find their ranges by the prims' positions in the list.
        w.motion_mut().frame_at(prims, now, paint);
    }
}

/// What the windows' motions redraw the apps' own parts with (the
/// launcher's wave): the session's theme and mode, the text's measure.
pub struct Redraw<'a> {
    pub theme: &'a Theme,
    pub mode: Mode,
    pub m: &'a mut dyn Measure,
}

/// Nothing moves: the frames as the apps laid them out.
struct AtRest;

impl Motions for AtRest {
    fn moving(&self, _: SurfaceId, _: Instant) -> bool {
        false
    }

    fn frame(&mut self, _: SurfaceId, _: &mut Vec<(u32, Prim)>, _: Instant) {}

    fn input(&mut self, _: SurfaceId, _: apps::Input, _: Instant) -> apps::Route {
        apps::Route::Server
    }
}

/// The app windows drawn here from their scenes.
pub struct Scenes {
    /// The screen's resources, each window's target made from them.
    screen: Renderer,
    windows: HashMap<SurfaceId, Win>,
}

/// One app window drawn here.
struct Win {
    /// Its own frame state, drawing with the screen's resources.
    target: Renderer,
    frame: Frame,
    /// A frame came since it was last drawn.
    fresh: bool,
    /// A frame drawn and not told `Presented` yet.
    untold: bool,
    /// The pictures of its list that were not here when it was drawn.
    waits: Vec<BitmapRef>,
    /// The pictures drawn last, by their place: one not here yet is drawn
    /// with the picture that was in its place before.
    pictures: Vec<Prim>,
    /// When its first scene frame came (the pixels are held from then).
    since: Instant,
    /// The serial of the pixels held for its first frame: pixels that
    /// come after them bring the window back to its pixels.
    held: Option<u64>,
    /// Its texture is in [`Windows`] in place of its pixels.
    shown: bool,
    /// Its hints moved when it was last drawn: it is drawn once more at rest.
    moving: bool,
}

impl Scenes {
    /// Drawing with what `renderer` (the screen's) draws with.
    pub fn new(renderer: &Renderer) -> Self {
        Self { screen: renderer.share(), windows: HashMap::new() }
    }

    /// Window `id`'s new frame, applied by the session at `now`; its
    /// list's pictures stay in `bitmaps` from now on, as long as it is.
    pub fn frame(&mut self, id: SurfaceId, frame: Frame, bitmaps: &mut Bitmaps, now: Instant) {
        let shows: Vec<_> = frame.list.iter().filter_map(blob).collect();
        bitmaps.pin(id, &shows);
        let screen = &self.screen;
        let win = self.windows.entry(id).or_insert_with(|| Win {
            target: screen.share(),
            frame: Frame::default(),
            fresh: false,
            untold: false,
            waits: Vec::new(),
            pictures: Vec::new(),
            since: now,
            held: None,
            shown: false,
            moving: false,
        });
        win.frame = frame;
        win.fresh = true;
    }

    /// Draw the windows that changed since the last call (a new frame, a
    /// picture they wait for); their textures go to `windows` in place of
    /// their pixels once [`PIXELS_HOLD`] allows. The windows drawn anew.
    pub fn draw(&mut self, windows: &mut Windows, bitmaps: &mut Bitmaps, now: Instant) -> Vec<SurfaceId> {
        self.draw_with(windows, bitmaps, &mut AtRest, now)
    }

    /// [`Scenes::draw`], the windows' hints put in by `motions`: a window
    /// whose hints move is drawn every call while they do, and once more
    /// after, at rest.
    pub fn draw_with(&mut self, windows: &mut Windows, bitmaps: &mut Bitmaps, motions: &mut dyn Motions, now: Instant) -> Vec<SurfaceId> {
        self.draw_in(windows, bitmaps, motions, None, now)
    }

    /// [`Scenes::draw_with`], the apps' own parts the motions redraw (the
    /// launcher's wave) drawn with `redraw`; without it they stay at rest.
    pub fn draw_in(
        &mut self,
        windows: &mut Windows,
        bitmaps: &mut Bitmaps,
        motions: &mut dyn Motions,
        mut redraw: Option<Redraw<'_>>,
        now: Instant,
    ) -> Vec<SurfaceId> {
        // A copy of its pixels came (the daemon refused its scene, or the
        // app closed it), or its texture went hidden over the budget: the
        // window is drawn here no more, until its next frame.
        let left: Vec<SurfaceId> = self.windows.iter().filter(|(&id, w)| w.left(windows, id)).map(|(&id, _)| id).collect();
        for id in left {
            tracing::debug!(?id, "remote: an app window no longer drawn here from its scene");
            self.gone(id, bitmaps);
        }
        let mut drawn = Vec::new();
        for (&id, win) in &mut self.windows {
            let came = win.waits.iter().any(|r| bitmaps.get(r).is_some());
            let moving = motions.moving(id, now);
            let drew = win.fresh || came || moving || win.moving;
            win.moving = moving;
            if drew {
                if win.fresh {
                    win.untold = true;
                }
                win.fresh = false;
                let mut placed = win.prims(bitmaps);
                match redraw.as_mut() {
                    Some(Redraw { theme, mode, m }) => {
                        let mut bitmap = |r: &BitmapRef| bitmaps.get(r);
                        let mut paint = Paint { theme, mode: *mode, size: win.frame.size, m: &mut **m, bitmap: &mut bitmap };
                        motions.frame_in(id, &mut placed, now, &mut paint);
                    }
                    None => motions.frame(id, &mut placed, now),
                }
                let prims: Vec<Prim> = placed.into_iter().map(|(_, p)| p).collect();
                let scene = Scene { size: win.frame.size, scale: win.frame.scale, wall: None, prims: &prims, surfaces: &NoSurfaces };
                win.target.render(&scene);
            }
            // The pixels stay while the first frame waits for its pictures, a while.
            let pixels = windows.pixels_serial(id);
            if !win.shown && !win.waits.is_empty() && pixels.is_some() && now < win.since + PIXELS_HOLD {
                win.held = win.held.or(pixels);
                continue;
            }
            if win.shown && !drew {
                continue;
            }
            let Some(canvas) = win.target.canvas() else { continue };
            windows.scene(id, canvas);
            win.shown = true;
            drawn.push(id);
        }
        drawn
    }

    /// The Mac's next frame is wanted for the windows' hints at `now`: a
    /// window was drawn in motion by the last [`Scenes::draw_with`], or its
    /// hints by `motions` move now (a motion begun since, by a press, a
    /// wheel or a frame), before it is drawn so.
    pub fn moving(&self, motions: &dyn Motions, now: Instant) -> bool {
        self.windows.iter().any(|(&id, w)| w.moving || motions.moving(id, now))
    }

    /// The screen's frame with them is on the glass: `Presented` for each
    /// window's frame drawn since, once a frame.
    pub fn presented(&mut self) -> Vec<surface::ToServer> {
        self.windows
            .iter_mut()
            .filter(|(_, w)| w.shown && w.untold)
            .map(|(&id, w)| {
                w.untold = false;
                surface::ToServer::Presented { id, serial: w.frame.serial }
            })
            .collect()
    }

    /// When a window whose pixels are held is shown anyway ([`PIXELS_HOLD`]).
    pub fn next(&self) -> Option<Instant> {
        self.windows.values().filter(|w| !w.shown && !w.waits.is_empty()).map(|w| w.since + PIXELS_HOLD).min()
    }

    /// Window `id` is gone, or comes by its pixels again: its pictures are
    /// no longer pinned.
    pub fn gone(&mut self, id: SurfaceId, bitmaps: &mut Bitmaps) {
        if self.windows.remove(&id).is_some() {
            bitmaps.unpin(id);
        }
    }

    /// No connection: no window is drawn here any more.
    pub fn clear(&mut self, bitmaps: &mut Bitmaps) {
        for (id, _) in self.windows.drain() {
            bitmaps.unpin(id);
        }
    }
}

impl Win {
    /// Whether `windows` no longer shows it from its scene: its texture is
    /// not there any more, and no frame newer than the copy of pixels in
    /// its place came (a copy and a frame are numbered by one count; a
    /// newer frame is drawn over the copy), or the pixels held for it
    /// changed.
    fn left(&self, windows: &Windows, id: SurfaceId) -> bool {
        if self.shown {
            return !windows.shows_scene(id) && windows.copy(id).is_none_or(|copy| copy > self.frame.serial);
        }
        self.held.is_some_and(|serial| windows.pixels_serial(id) != Some(serial))
    }

    /// The prims of its list, each with its position in the list, a piece
    /// this client cannot read (`Lenient::Unknown`) left out; a picture not
    /// here yet is the one drawn in its place before, or nothing, and
    /// waited for.
    fn prims(&mut self, bitmaps: &mut Bitmaps) -> Vec<(u32, Prim)> {
        self.waits.clear();
        let before = std::mem::take(&mut self.pictures);
        let mut prims = Vec::with_capacity(self.frame.list.len());
        for (at, piece) in self.frame.list.iter().enumerate().filter_map(|(at, p)| Some((at as u32, p.known()?))) {
            let Piece::Bitmap { rect, bitmap, src } = piece else {
                prims.extend(piece.prim(&mut |_| None).map(|p| (at, p)));
                continue;
            };
            let prim = match bitmaps.get(bitmap) {
                Some(b) => Some(Prim::Bitmap { rect: *rect, bitmap: b, src: *src }),
                None => {
                    self.waits.push(*bitmap);
                    before.iter().find(|p| place(p) == Some(*rect)).cloned()
                }
            };
            if let Some(prim) = prim {
                self.pictures.push(prim.clone());
                prims.push((at, prim));
            }
        }
        prims
    }
}

/// The picture a piece shows, if it is one.
fn blob(piece: &Lenient<Piece>) -> Option<nova_remote_protocol::BlobId> {
    match piece.known()? {
        Piece::Bitmap { bitmap, .. } => Some(bitmap.blob),
        Piece::Prim(_) => None,
    }
}

/// Where a picture is drawn.
fn place(prim: &Prim) -> Option<RectF> {
    match prim {
        Prim::Bitmap { rect, .. } => Some(*rect),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    //! T37 on a real (or software) GPU; skipped without an adapter (the
    //! macOS sandbox of an agent hides Metal). Time is passed in: nothing
    //! here waits.

    use super::*;
    use nova_anim::RectF;
    use nova_core::WindowId;
    use nova_paint::{Icon, PlateStyle, Prim, TextStyle};
    use nova_remote_protocol::scene::{BitmapRef, Place};
    use nova_remote_protocol::surface::{Rect, ToServer};
    use nova_remote_protocol::BlobId;
    use nova_render_wgpu::{offscreen, NoSurfaces, Pixels, Raster, Scene, Surfaces, TextPixels};
    use nova_theme::Color;

    const A: u64 = 7;
    const B: u64 = 8;
    /// A window of 100 × 60 points at scale 2: a texture of 200 × 120.
    const SIZE: (f32, f32) = (100.0, 60.0);
    const SCALE: f64 = 2.0;
    const PX: (u32, u32) = (200, 120);

    /// Text as a box of coverage 7 px a letter, icons as a solid square.
    struct Boxes;

    impl Raster for Boxes {
        fn text(&mut self, text: &str, style: &TextStyle, scale: f64, paint: Option<[u8; 4]>, _: u32) -> TextPixels {
            let w = (text.chars().count() as f64 * 7.0 * scale) as u32;
            let h = (f64::from(style.size) * scale) as u32;
            let px = paint.unwrap_or([255; 4]);
            TextPixels { pixels: Pixels { rgba: px.repeat((w * h) as usize), size: (w, h) }, own_colours: false }
        }
        fn icon_px(&self, size: f32, scale: f64) -> u32 {
            (f64::from(size) * scale).round() as u32
        }
        fn icon(&mut self, _: Icon, px: u32, color: Color) -> Option<Pixels> {
            let [r, g, b, a] = color.to_rgba8();
            Some(Pixels { rgba: [r, g, b, a].repeat((px * px) as usize), size: (px, px) })
        }
    }

    /// The GPU, and the screen's renderer the windows share.
    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
        screen: Renderer,
    }

    fn gpu() -> Option<Gpu> {
        let (device, queue) = offscreen::for_test()?;
        let screen = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(Boxes));
        Some(Gpu { device, queue, screen })
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// The scene puts windows `ids` at the top left of the screen, each its
    /// own surface of the same number.
    fn place(windows: &mut Windows, ids: &[u64]) {
        let places: Vec<Place> = ids
            .iter()
            .map(|&id| Place { window: WindowId(id), surface: SurfaceId(id), rect: RectF::new(0.0, 0.0, SIZE.0, SIZE.1), radius: 0.0, alpha: 1.0 })
            .collect();
        windows.place(&places);
    }

    /// Window `id`'s pixels as the server streams them: all `bgra`.
    fn pixels(g: &Gpu, windows: &mut Windows, id: u64, bgra: [u8; 4]) {
        windows.size(&g.device, SurfaceId(id), PX.0, PX.1);
        windows.commit(&g.queue, SurfaceId(id), &[(Rect::new(0, 0, PX.0, PX.1), bgra.repeat((PX.0 * PX.1) as usize))]);
    }

    fn piece(prim: Prim) -> Lenient<Piece> {
        Lenient::Known(Piece::Prim(prim))
    }

    /// A plate of `rgb` over `rect`, under the id `id`.
    fn plate(id: &str, rect: RectF, rgb: u32) -> Lenient<Piece> {
        piece(Prim::Plate { id: id.into(), rect, style: PlateStyle::fill(0.0, Color::hex(rgb), Color::hex(rgb)) })
    }

    /// The window's ground, all of it in `rgb`.
    fn ground(rgb: u32) -> Lenient<Piece> {
        plate("ground", RectF::new(0.0, 0.0, SIZE.0, SIZE.1), rgb)
    }

    fn text(pos: (f32, f32), s: &str) -> Lenient<Piece> {
        let style = TextStyle { size: 10.0, weight: 400, color: Color::hex(0x101010), mono: false, read: 0, tracking: 0.0, italic: false };
        piece(Prim::Text { pos, text: s.into(), style })
    }

    /// A picture of 8 × 8 all `rgb`, and its pixels.
    fn picture(rgb: [u8; 3]) -> (BitmapRef, Vec<u8>) {
        let rgba = [rgb[0], rgb[1], rgb[2], 255].repeat(64);
        (BitmapRef { width: 8, height: 8, blob: BlobId::of(&rgba) }, rgba)
    }

    fn image(rect: RectF, r: &BitmapRef) -> Lenient<Piece> {
        Lenient::Known(Piece::Bitmap { rect, bitmap: *r, src: None })
    }

    /// `r`'s pixels come: asked for first, as a frame of the screen does.
    fn bring(bitmaps: &mut Bitmaps, (r, rgba): &(BitmapRef, Vec<u8>)) {
        if bitmaps.get(r).is_none() {
            bitmaps.wants();
            bitmaps.arrived(r.blob, rgba.clone()).unwrap();
        }
    }

    fn frame(serial: u64, list: Vec<Lenient<Piece>>) -> Frame {
        Frame { serial, size: SIZE, scale: SCALE, list }
    }

    /// What the screen draws for window `id` now: its one surface's
    /// pixels read back as RGBA, their size, and the serial that tells the
    /// screen to draw them again; `None` when it draws nothing for it.
    fn shown(g: &Gpu, windows: &Windows, id: u64) -> Option<(Vec<u8>, (u32, u32), u64)> {
        let surfaces = windows.window(WindowId(id));
        assert!(surfaces.len() <= 1, "window {id} is one surface: {} drawn", surfaces.len());
        let s = surfaces.first()?;
        let texture = s.view.texture();
        let mut px = offscreen::read(&g.device, &g.queue, texture);
        if matches!(texture.format(), wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb) {
            for p in px.chunks_mut(4) {
                p.swap(0, 2);
            }
        }
        Some((px, (texture.width(), texture.height()), s.serial))
    }

    /// The colour at logical point `(x, y)` of a window's pixels.
    fn at(px: &[u8], (x, y): (f32, f32)) -> [u8; 4] {
        let (x, y) = ((f64::from(x) * SCALE) as u32, (f64::from(y) * SCALE) as u32);
        let i = ((y * PX.0 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    /// The colour window `id` shows at `point`.
    fn colour(g: &Gpu, windows: &Windows, id: u64, point: (f32, f32)) -> [u8; 4] {
        let Some((px, size, _)) = shown(g, windows, id) else { panic!("window {id} is drawn where the scene places it") };
        assert_eq!(size, PX, "window {id}: a texture of its size in pixels");
        at(&px, point)
    }

    fn serial(g: &Gpu, windows: &Windows, id: u64) -> u64 {
        shown(g, windows, id).unwrap_or_else(|| panic!("window {id} is drawn")).2
    }

    fn rgba(rgb: u32) -> [u8; 4] {
        [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]
    }

    fn first_difference(got: &[u8], want: &[u8]) -> Option<(usize, usize)> {
        if got.len() != want.len() {
            return Some((usize::MAX, usize::MAX));
        }
        let i = got.chunks(4).zip(want.chunks(4)).position(|(a, b)| a != b)?;
        Some((i % PX.0 as usize, i / PX.0 as usize))
    }

    /// Acceptance (5): the texture of a window drawn from its scene is, bit
    /// for bit, what a renderer of its own draws of the same list, the
    /// first frame, one drawn over it where it changed, and one with pieces
    /// the daemon dropped (`Lenient::Unknown`): those are not drawn.
    #[test]
    fn scene_window_matches_direct_render() {
        let Some(g) = gpu() else { return };
        let mut scenes = Scenes::new(&g.screen);
        let mut windows = Windows::default();
        place(&mut windows, &[A]);
        let mut bitmaps = Bitmaps::default();
        let cover = picture([200, 40, 90]);
        bring(&mut bitmaps, &cover);
        let one = vec![
            ground(0xF4F4F8),
            plate("row", RectF::new(4.0, 20.0, 92.0, 14.0), 0xD0E0FF),
            text((8.0, 22.0), "Files"),
            image(RectF::new(70.0, 4.0, 24.0, 12.0), &cover.0),
        ];
        let mut two = one.clone();
        two[1] = plate("row", RectF::new(4.0, 36.0, 92.0, 14.0), 0xD0E0FF);
        two[2] = text((8.0, 38.0), "Documents");
        // A piece the daemon dropped comes as a stand-in it cannot read
        // (`Lenient::Unknown`): not drawn, the rest in their places.
        let mut three = two.clone();
        three.insert(1, Lenient::Unknown);
        three.insert(4, Lenient::Unknown);
        three.push(Lenient::Unknown);

        let t0 = Instant::now();
        for (n, list) in [one, two, three].into_iter().enumerate() {
            let now = t0 + ms(16 * n as u64);
            scenes.frame(SurfaceId(A), frame(n as u64 + 1, list.clone()), &mut bitmaps, now);
            scenes.draw(&mut windows, &mut bitmaps, now);
            let Some((got, size, _)) = shown(&g, &windows, A) else { panic!("frame {}: the window is drawn where the scene places it", n + 1) };
            assert_eq!(size, PX, "frame {}: a texture of the window's size in pixels (size × scale)", n + 1);

            let prims: Vec<Prim> = list.iter().filter_map(|p| p.known()?.prim(&mut |r| bitmaps.get(r))).collect();
            let known = list.iter().filter(|p| p.known().is_some()).count();
            assert_eq!(prims.len(), known, "the harness: every piece read is a prim, the picture here");
            let mut direct = Renderer::new(&g.device, &g.queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(Boxes));
            direct.render(&Scene { size: SIZE, scale: SCALE, wall: None, prims: &prims, surfaces: &NoSurfaces });
            let want = offscreen::read(&g.device, &g.queue, direct.canvas().expect("the direct render drew"));
            assert!(got == want, "frame {}: the window's texture differs from the list drawn directly, first at {:?}", n + 1, first_difference(&got, &want));
        }
    }

    /// Acceptance (2): a window that starts to come by its scene keeps its
    /// pixels until its first scene frame is drawn whole, its pictures with
    /// it, and no longer than 300 ms; pixels that come late after that do
    /// not bring them back.
    #[test]
    fn pixels_kept_until_first_scene_frame_max_300ms() {
        assert_eq!(PIXELS_HOLD, ms(300), "the pixels are held 300 ms at most");
        let Some(g) = gpu() else { return };
        // The pixels: all blue; the scene: a red ground with a green picture.
        let (blue, red, green) = ([255, 0, 0, 255], 0xFF0000, [0, 200, 0]);
        let cover = picture(green);
        let middle = (50.0, 30.0);
        let on_cover = (14.0, 8.0);
        let t0 = Instant::now();

        enum Case {
            PictureLate,
            PictureIn50Ms,
            NoPicture,
        }
        for case in [Case::PictureLate, Case::PictureIn50Ms, Case::NoPicture] {
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            let mut bitmaps = Bitmaps::default();
            place(&mut windows, &[A]);
            pixels(&g, &mut windows, A, blue);
            assert_eq!(colour(&g, &windows, A, middle), [0, 0, 255, 255], "the harness: the window shows its pixels");
            let mut list = vec![ground(red)];
            if !matches!(case, Case::NoPicture) {
                list.push(image(RectF::new(10.0, 4.0, 8.0, 8.0), &cover.0));
            }
            scenes.frame(SurfaceId(A), frame(1, list), &mut bitmaps, t0);
            scenes.draw(&mut windows, &mut bitmaps, t0);
            match case {
                Case::NoPicture => {
                    assert_eq!(colour(&g, &windows, A, middle), rgba(red), "a first scene frame with nothing to wait for is shown at once");
                }
                Case::PictureLate => {
                    assert_eq!(colour(&g, &windows, A, middle), [0, 0, 255, 255], "the first scene frame lacks its picture: the pixels stay");
                    assert_eq!(bitmaps.wants(), [cover.0.blob], "the picture is asked for");
                    scenes.draw(&mut windows, &mut bitmaps, t0 + PIXELS_HOLD - ms(1));
                    assert_eq!(colour(&g, &windows, A, middle), [0, 0, 255, 255], "{} ms: still the pixels", PIXELS_HOLD.as_millis() - 1);
                    scenes.draw(&mut windows, &mut bitmaps, t0 + PIXELS_HOLD);
                    assert_eq!(colour(&g, &windows, A, middle), rgba(red), "{} ms: the scene, its picture or not", PIXELS_HOLD.as_millis());
                    // The picture comes after all: drawn in its place.
                    bring(&mut bitmaps, &cover);
                    scenes.draw(&mut windows, &mut bitmaps, t0 + PIXELS_HOLD + ms(20));
                    assert_eq!(colour(&g, &windows, A, on_cover), [0, 200, 0, 255], "the picture that came late is drawn");
                }
                Case::PictureIn50Ms => {
                    assert_eq!(colour(&g, &windows, A, middle), [0, 0, 255, 255], "the first scene frame lacks its picture: the pixels stay");
                    bring(&mut bitmaps, &cover);
                    scenes.draw(&mut windows, &mut bitmaps, t0 + ms(50));
                    assert_eq!(colour(&g, &windows, A, middle), rgba(red), "the picture came at 50 ms: the scene is shown");
                    assert_eq!(colour(&g, &windows, A, on_cover), [0, 200, 0, 255], "with its picture");
                }
            }
            // A commit of pixels late on the way: the scene stays.
            windows.commit(&g.queue, SurfaceId(A), &[(Rect::new(0, 0, PX.0, PX.1), blue.repeat((PX.0 * PX.1) as usize))]);
            assert_eq!(colour(&g, &windows, A, middle), rgba(red), "pixels that come after the scene took over are not shown");
        }
    }

    /// Acceptance (3): while a new picture has not come, the one drawn in
    /// its place before stays there (a chart that changes does not blink);
    /// where none was, nothing until it comes.
    #[test]
    fn previous_picture_until_blob() {
        let Some(g) = gpu() else { return };
        let mut scenes = Scenes::new(&g.screen);
        let mut windows = Windows::default();
        place(&mut windows, &[A]);
        // Room for one picture: the screen's pictures push the rest out.
        let mut bitmaps = Bitmaps::with_budget(256);
        let (x, y, w) = (picture([220, 0, 0]), picture([0, 0, 220]), picture([0, 220, 0]));
        let (chart, badge) = (RectF::new(10.0, 10.0, 40.0, 40.0), RectF::new(60.0, 10.0, 20.0, 20.0));
        let (in_chart, in_badge) = ((30.0, 30.0), (70.0, 20.0));
        let t0 = Instant::now();

        bring(&mut bitmaps, &x);
        scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFFFFFF), image(chart, &x.0)]), &mut bitmaps, t0);
        scenes.draw(&mut windows, &mut bitmaps, t0);
        assert_eq!(colour(&g, &windows, A, in_chart), [220, 0, 0, 255], "the harness: the chart shows x");

        // The chart changes to y, and a badge w appears; neither is here.
        scenes.frame(SurfaceId(A), frame(2, vec![ground(0xFFFFFF), image(chart, &y.0), image(badge, &w.0)]), &mut bitmaps, t0 + ms(16));
        scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16));
        assert_eq!(colour(&g, &windows, A, in_chart), [220, 0, 0, 255], "y has not come: x, drawn there before, stays in its place");
        assert_eq!(colour(&g, &windows, A, in_badge), [255, 255, 255, 255], "w has not come and nothing was there: the ground");
        let mut wants = bitmaps.wants();
        wants.sort();
        let mut asked = vec![y.0.blob, w.0.blob];
        asked.sort();
        assert_eq!(wants, asked, "the new pictures are asked for");

        // The screen's frames show pictures of their own over the budget,
        // and the window's next frame changes its ground: x still stands in.
        for seed in [1, 2] {
            bitmaps.begin_frame();
            bring(&mut bitmaps, &picture([seed, seed, seed]));
        }
        scenes.frame(SurfaceId(A), frame(3, vec![ground(0xE0E0E0), image(chart, &y.0), image(badge, &w.0)]), &mut bitmaps, t0 + ms(32));
        scenes.draw(&mut windows, &mut bitmaps, t0 + ms(32));
        assert_eq!(colour(&g, &windows, A, in_chart), [220, 0, 0, 255], "a frame later, y not here yet: still x");
        assert_eq!(colour(&g, &windows, A, in_badge), [224, 224, 224, 255], "the new ground where w will be");

        // y comes: it takes x's place; w still not.
        bring(&mut bitmaps, &y);
        scenes.draw(&mut windows, &mut bitmaps, t0 + ms(48));
        assert_eq!(colour(&g, &windows, A, in_chart), [0, 0, 220, 255], "y came: drawn in place of x");
        assert_eq!(colour(&g, &windows, A, in_badge), [224, 224, 224, 255], "w not yet");
        bring(&mut bitmaps, &w);
        scenes.draw(&mut windows, &mut bitmaps, t0 + ms(64));
        assert_eq!(colour(&g, &windows, A, in_badge), [0, 220, 0, 255], "w came");
    }

    /// Acceptance (1): a window is drawn again only when it changed (its
    /// new frame, a picture it waited for), not for another window's frame
    /// or picture, nor when nothing came; each frame shown is told
    /// `Presented` once, with its number.
    #[test]
    fn redraw_only_on_change() {
        let Some(g) = gpu() else { return };
        let mut scenes = Scenes::new(&g.screen);
        let mut windows = Windows::default();
        place(&mut windows, &[A, B]);
        let mut bitmaps = Bitmaps::default();
        let t0 = Instant::now();
        let presented = |scenes: &mut Scenes| {
            let mut told: Vec<(u64, u64)> = scenes
                .presented()
                .into_iter()
                .map(|m| match m {
                    ToServer::Presented { id, serial } => (id.0, serial),
                    other => panic!("only Presented: {other:?}"),
                })
                .collect();
            told.sort_unstable();
            told
        };
        let drawn = |mut ids: Vec<SurfaceId>| {
            ids.sort_unstable_by_key(|id| id.0);
            ids.into_iter().map(|id| id.0).collect::<Vec<u64>>()
        };

        scenes.frame(SurfaceId(A), frame(1, vec![ground(0x336699)]), &mut bitmaps, t0);
        scenes.frame(SurfaceId(B), frame(1, vec![ground(0x993366)]), &mut bitmaps, t0);
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0)), [A, B], "both windows' first frames are drawn");
        assert_eq!(presented(&mut scenes), [(A, 1), (B, 1)], "each first frame, once on the glass, is told shown");
        let (a1, b1) = (serial(&g, &windows, A), serial(&g, &windows, B));

        // Nothing came: nothing drawn, nothing told.
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16))), Vec::<u64>::new(), "nothing changed: nothing drawn");
        assert_eq!(presented(&mut scenes), [], "a frame is told shown once");
        assert_eq!((serial(&g, &windows, A), serial(&g, &windows, B)), (a1, b1), "the screen need not draw either again");

        // B's next frame: B alone.
        scenes.frame(SurfaceId(B), frame(2, vec![ground(0x996633)]), &mut bitmaps, t0 + ms(20));
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(32))), [B], "B changed, A did not");
        assert_eq!(presented(&mut scenes), [(B, 2)]);
        assert_eq!(serial(&g, &windows, A), a1, "A's texture is as it was: the screen does not draw it again");
        let b2 = serial(&g, &windows, B);
        assert_ne!(b2, b1, "B's texture changed: the screen draws it again");
        assert_eq!(colour(&g, &windows, B, (50.0, 30.0)), rgba(0x996633));

        // A's next frame shows a picture not here yet: drawn without it.
        let cover = picture([10, 200, 10]);
        scenes.frame(SurfaceId(A), frame(2, vec![ground(0x336699), image(RectF::new(10.0, 10.0, 20.0, 20.0), &cover.0)]), &mut bitmaps, t0 + ms(40));
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(48))), [A]);
        assert_eq!(presented(&mut scenes), [(A, 2)]);
        let a2 = serial(&g, &windows, A);

        // A picture of the screen's, nobody's window waits for: no window drawn.
        let other = picture([1, 2, 3]);
        bring(&mut bitmaps, &other);
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(64))), Vec::<u64>::new(), "a picture no window waits for draws none");
        assert_eq!(serial(&g, &windows, A), a2);

        // The picture A waits for comes: A drawn again, its frame told once already.
        bring(&mut bitmaps, &cover);
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(80))), [A], "the picture A waited for came");
        assert_ne!(serial(&g, &windows, A), a2, "the screen draws A again");
        assert_eq!(serial(&g, &windows, B), b2, "B is as it was");
        assert_eq!(colour(&g, &windows, A, (20.0, 20.0)), [10, 200, 10, 255], "with the picture");
        assert_eq!(presented(&mut scenes), [], "frame 2 of A was told shown already");
        assert_eq!(drawn(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(96))), Vec::<u64>::new(), "and then nothing again");
    }

    /// Acceptance (3): the pictures of every window's current list are
    /// kept while the screen's frames show others over the budget, though
    /// the window is not drawn again: its next frame does not ask for them.
    #[test]
    fn a_windows_pictures_are_kept_while_it_is_not_drawn() {
        let Some(g) = gpu() else { return };
        let mut scenes = Scenes::new(&g.screen);
        let mut windows = Windows::default();
        place(&mut windows, &[A]);
        let mut bitmaps = Bitmaps::with_budget(256);
        let cover = picture([0, 120, 240]);
        let cover_at = RectF::new(10.0, 10.0, 20.0, 20.0);
        let t0 = Instant::now();
        bring(&mut bitmaps, &cover);
        scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFFFFFF), image(cover_at, &cover.0)]), &mut bitmaps, t0);
        scenes.draw(&mut windows, &mut bitmaps, t0);
        // Frames of the screen with pictures of their own; the window rests.
        for seed in 1..=4 {
            bitmaps.begin_frame();
            bring(&mut bitmaps, &picture([seed, seed, seed]));
            scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16 * u64::from(seed)));
        }
        assert_eq!(bitmaps.wants(), [], "the harness: nothing asked so far");
        scenes.frame(SurfaceId(A), frame(2, vec![ground(0xEEEEEE), image(cover_at, &cover.0)]), &mut bitmaps, t0 + ms(100));
        scenes.draw(&mut windows, &mut bitmaps, t0 + ms(100));
        assert_eq!(bitmaps.wants(), [], "the window's picture was kept for it: not asked of the server again");
        assert_eq!(colour(&g, &windows, A, (20.0, 20.0)), [0, 120, 240, 255]);
    }

    // ---- T37b: a window drawn again while its hints move ----

    /// Window `id`'s hints move from `from` until `until`: meanwhile its
    /// ground is drawn in a colour of the moment, red the milliseconds
    /// since `from` (a press easing in, say); at rest the frame is as the
    /// app laid it out.
    struct Moves {
        id: SurfaceId,
        from: Instant,
        until: Instant,
    }

    impl Moves {
        fn rgb(&self, now: Instant) -> u32 {
            (now.duration_since(self.from).as_millis() as u32) << 16 | 0x80
        }
    }

    impl Motions for Moves {
        fn moving(&self, id: SurfaceId, now: Instant) -> bool {
            id == self.id && self.from <= now && now < self.until
        }

        fn frame(&mut self, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, now: Instant) {
            if self.moving(id, now) {
                let Lenient::Known(Piece::Prim(moved)) = ground(self.rgb(now)) else { unreachable!("a ground is a prim") };
                prims[0].1 = moved;
            }
        }

        fn input(&mut self, _: SurfaceId, _: apps::Input, _: Instant) -> apps::Route {
            apps::Route::Server
        }
    }

    /// Acceptance T37b (1): while a window's hints move it is drawn again
    /// every frame of the Mac, what they move in its picture; the frame
    /// after they come to rest draws it once more at rest, and then it is
    /// not drawn again; the other window, at rest, is not drawn for it;
    /// the app's frame is told `Presented` once, not for every picture of
    /// the motion.
    #[test]
    fn redraw_while_a_hint_moves_and_stop_after() {
        let Some(g) = gpu() else { return };
        let mut scenes = Scenes::new(&g.screen);
        let mut windows = Windows::default();
        place(&mut windows, &[A, B]);
        let mut bitmaps = Bitmaps::default();
        let t0 = Instant::now();
        let mut moves = Moves { id: SurfaceId(A), from: t0 + ms(16), until: t0 + ms(100) };
        let drawn = |mut ids: Vec<SurfaceId>| {
            ids.sort_unstable_by_key(|id| id.0);
            ids.into_iter().map(|id| id.0).collect::<Vec<u64>>()
        };
        let (red, blue) = (0xFF0000, 0x0000FF);
        scenes.frame(SurfaceId(A), frame(1, vec![ground(red)]), &mut bitmaps, t0);
        scenes.frame(SurfaceId(B), frame(1, vec![ground(blue)]), &mut bitmaps, t0);
        assert_eq!(drawn(scenes.draw_with(&mut windows, &mut bitmaps, &mut moves, t0)), [A, B], "the harness: both first frames drawn");
        assert_eq!(scenes.presented().len(), 2, "the harness: both told shown");
        assert_eq!(colour(&g, &windows, A, (50.0, 30.0)), rgba(red), "before the motion: the frame as laid out");
        let b = serial(&g, &windows, B);

        let mut last = serial(&g, &windows, A);
        for step in 1..=6u64 {
            let now = t0 + ms(16 * step);
            assert!(moves.moving(SurfaceId(A), now), "the harness: A's hint moves at {} ms", 16 * step);
            assert_eq!(drawn(scenes.draw_with(&mut windows, &mut bitmaps, &mut moves, now)), [A], "{} ms: A's hint moves, A alone is drawn again", 16 * step);
            assert!(scenes.moving(&moves, now), "{} ms: the Mac's next frame is wanted", 16 * step);
            let a = serial(&g, &windows, A);
            assert_ne!(a, last, "{} ms: the screen draws A again", 16 * step);
            last = a;
            assert_eq!(colour(&g, &windows, A, (50.0, 30.0)), rgba(moves.rgb(now)), "{} ms: A shows the motion's picture of the moment", 16 * step);
            assert_eq!(serial(&g, &windows, B), b, "{} ms: B rests, not drawn again", 16 * step);
            assert_eq!(scenes.presented(), [], "{} ms: no new frame of the app, nothing told", 16 * step);
        }

        // The hint came to rest at 100 ms: drawn once more, at rest.
        let rest = t0 + ms(112);
        assert!(!moves.moving(SurfaceId(A), rest), "the harness: at rest");
        assert_eq!(drawn(scenes.draw_with(&mut windows, &mut bitmaps, &mut moves, rest)), [A], "the frame after the motion ends draws A at rest");
        assert_eq!(colour(&g, &windows, A, (50.0, 30.0)), rgba(red), "at rest: the frame as the app laid it out");
        assert!(!scenes.moving(&moves, rest), "nothing moves any more: no frame wanted for it");
        assert_eq!(drawn(scenes.draw_with(&mut windows, &mut bitmaps, &mut moves, t0 + ms(128))), Vec::<u64>::new(), "and then A is not drawn again");
        assert!(!scenes.moving(&moves, t0 + ms(128)));
        assert_eq!(scenes.presented(), [], "the app's frame was told shown once");
    }

    mod t37c {
        //! T37c: a window back to its pixels without `Size`,
        //! hidden scene windows let go within the ceiling of textures, and
        //! a new list's pictures pinned as the frame comes.

        use super::*;
        use crate::windows::Upload;

        /// Copy `serial` of window `id`'s pixels (counted with its scene
        /// frames), whole, all `bgra`, as the connection hands it over
        /// (`Committed`).
        pub(super) fn copy(g: &Gpu, windows: &mut Windows, id: u64, serial: u64, bgra: [u8; 4]) {
            let upload = Upload { moves: Vec::new(), rects: vec![(Rect::new(0, 0, PX.0, PX.1), bgra.repeat((PX.0 * PX.1) as usize))] };
            windows.update(&g.device, &g.queue, SurfaceId(id), serial, &upload);
        }

        /// Window `id` keeps a canvas of its own here.
        pub(super) fn canvas(scenes: &Scenes, id: u64) -> bool {
            scenes.windows.get(&SurfaceId(id)).is_some_and(|w| w.target.canvas().is_some())
        }

        /// Where the client puts windows `ids` (it draws them itself).
        pub(super) fn local(windows: &mut Windows, ids: &[u64], now: Instant) {
            let places = ids
                .iter()
                .map(|&id| Place { window: WindowId(id), surface: SurfaceId(id), rect: RectF::new(0.0, 0.0, SIZE.0, SIZE.1), radius: 0.0, alpha: 1.0 })
                .collect();
            windows.local(Some(places), now);
        }

        pub(super) fn presented(scenes: &mut Scenes) -> Vec<(u64, u64)> {
            let mut told: Vec<(u64, u64)> = scenes
                .presented()
                .into_iter()
                .map(|m| match m {
                    ToServer::Presented { id, serial } => (id.0, serial),
                    other => panic!("only Presented: {other:?}"),
                })
                .collect();
            told.sort_unstable();
            told
        }

        pub(super) const BLUE: [u8; 4] = [255, 0, 0, 255];
        /// The copy's pixels, BGRA; drawn they read as [`COPIED`].
        pub(super) const COPY: [u8; 4] = [30, 200, 10, 255];
        pub(super) const COPIED: [u8; 4] = [10, 200, 30, 255];

        /// Acceptance T37c (1): a window shown by its scene gets a whole
        /// copy of its pixels and no `Size` (the daemon refused the scene,
        /// or the app closed it): the copy is on screen at once, and the
        /// scene does not take its place again, not even when a picture it
        /// waited for comes; its canvas and its pictures' pins go; a new
        /// scene frame later shows the scene again.
        #[test]
        fn a_copy_without_size_brings_the_window_back_to_pixels() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            place(&mut windows, &[A]);
            // Room for one picture.
            let mut bitmaps = Bitmaps::with_budget(256);
            let (cover, badge) = (picture([0, 120, 240]), picture([240, 120, 0]));
            let middle = (50.0, 30.0);
            let t0 = Instant::now();
            bring(&mut bitmaps, &cover);
            pixels(&g, &mut windows, A, BLUE);
            let list = vec![ground(0xFF0000), image(RectF::new(10.0, 10.0, 8.0, 8.0), &cover.0), image(RectF::new(60.0, 10.0, 8.0, 8.0), &badge.0)];
            scenes.frame(SurfaceId(A), frame(1, list), &mut bitmaps, t0);
            scenes.draw(&mut windows, &mut bitmaps, t0);
            scenes.draw(&mut windows, &mut bitmaps, t0 + PIXELS_HOLD);
            assert_eq!(colour(&g, &windows, A, middle), rgba(0xFF0000), "the harness: the scene is shown, its badge not here");
            assert_eq!(presented(&mut scenes), [(A, 1)], "the harness");

            copy(&g, &mut windows, A, 2, COPY);
            assert_eq!(colour(&g, &windows, A, middle), COPIED, "the copy is on screen at once");

            let now = t0 + PIXELS_HOLD + ms(16);
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, now), [], "nothing of the scene drawn over the pixels");
            assert_eq!(colour(&g, &windows, A, middle), COPIED, "the pixels stay");
            assert_eq!(presented(&mut scenes), [], "no scene frame shown, none told");
            assert!(!canvas(&scenes, A), "the window's canvas here goes");
            assert_eq!(scenes.next(), None, "nothing held for it");

            // The badge it waited for comes: the scene does not come back with it.
            bitmaps.begin_frame();
            bring(&mut bitmaps, &badge);
            assert_eq!(bitmaps.bytes(), 256, "the window's pictures are no longer pinned: the cover let go over the budget");
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, now + ms(16)), [], "a picture of the scene that went draws nothing");
            assert_eq!(colour(&g, &windows, A, middle), COPIED, "the pixels stay");

            // The app comes by its scene again.
            scenes.frame(SurfaceId(A), frame(3, vec![ground(0x00FF00)]), &mut bitmaps, now + ms(32));
            scenes.draw(&mut windows, &mut bitmaps, now + ms(32));
            assert_eq!(colour(&g, &windows, A, middle), rgba(0x00FF00), "a new scene frame is shown");
            assert_eq!(presented(&mut scenes), [(A, 3)]);
        }

        /// Acceptance T37c (1): the copy comes while the first scene frame
        /// waits for its pictures, its pixels held: the copy is shown, and
        /// the scene does not take over when the hold runs out.
        #[test]
        fn a_copy_while_the_first_scene_frame_waits_keeps_the_pixels() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            place(&mut windows, &[A]);
            let mut bitmaps = Bitmaps::default();
            let badge = picture([240, 120, 0]);
            let middle = (50.0, 30.0);
            let t0 = Instant::now();
            pixels(&g, &mut windows, A, BLUE);
            scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFF0000), image(RectF::new(60.0, 10.0, 8.0, 8.0), &badge.0)]), &mut bitmaps, t0);
            scenes.draw(&mut windows, &mut bitmaps, t0);
            assert_eq!(colour(&g, &windows, A, middle), [0, 0, 255, 255], "the harness: the pixels held");

            copy(&g, &mut windows, A, 2, COPY);
            assert_eq!(colour(&g, &windows, A, middle), COPIED, "the copy is on screen");
            scenes.draw(&mut windows, &mut bitmaps, t0 + PIXELS_HOLD + ms(1));
            assert_eq!(colour(&g, &windows, A, middle), COPIED, "the hold ran out: the copy stays, the scene that went does not take over");
            assert_eq!(presented(&mut scenes), [], "no scene frame shown, none told");
            assert_eq!(scenes.next(), None, "nothing held any more");
        }

        /// Acceptance T37c (2): a hidden scene window over the ceiling of
        /// textures lets its canvas here go too, a picture it waited for
        /// does not bring it back; shown again, it is drawn anew by its
        /// next frame. Within the ceiling a hidden one keeps its canvas
        /// and shows at once with its last picture.
        #[test]
        fn hidden_scene_windows_over_the_budget_let_their_canvas_go() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            // Each texture 200 × 120: 96 000 bytes; room for one.
            let mut windows = Windows::with_budget(100_000);
            let mut bitmaps = Bitmaps::default();
            let badge = picture([240, 120, 0]);
            let middle = (50.0, 30.0);
            let t0 = Instant::now();
            local(&mut windows, &[A, B], t0);
            scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFF0000), image(RectF::new(60.0, 10.0, 8.0, 8.0), &badge.0)]), &mut bitmaps, t0);
            scenes.frame(SurfaceId(B), frame(1, vec![ground(0x0000FF)]), &mut bitmaps, t0);
            scenes.draw(&mut windows, &mut bitmaps, t0);
            local(&mut windows, &[A, B], t0);
            assert_eq!(colour(&g, &windows, A, middle), rgba(0xFF0000), "the harness: A shown");
            assert_eq!(presented(&mut scenes).len(), 2, "the harness");

            // A minimized: over the ceiling, its texture goes.
            local(&mut windows, &[B], t0 + ms(16));
            assert!(!windows.have().contains(&SurfaceId(A)), "the hidden scene window's texture let go over the budget");
            assert_eq!(windows.dropped(), [SurfaceId(A)], "the server is to send it whole when it shows again");
            scenes.draw(&mut windows, &mut bitmaps, t0 + ms(32));
            assert!(!canvas(&scenes, A), "its canvas here goes too");
            assert!(canvas(&scenes, B), "the shown window keeps its canvas");

            // The badge it waited for comes: it is not drawn back into the textures.
            bring(&mut bitmaps, &badge);
            assert!(!scenes.draw(&mut windows, &mut bitmaps, t0 + ms(48)).contains(&SurfaceId(A)), "a window let go is not drawn for a picture");
            local(&mut windows, &[B], t0 + ms(48));
            assert!(!windows.have().contains(&SurfaceId(A)), "nor is its texture back");
            assert_eq!(windows.dropped(), [], "told once");

            // Shown again: nothing until its next frame, which is drawn anew.
            local(&mut windows, &[A, B], t0 + ms(64));
            assert!(windows.window(WindowId(A)).is_empty(), "no texture until its next frame");
            assert!(windows.shown().any(|s| s == (SurfaceId(A), true)), "the server hears it is shown");
            scenes.frame(SurfaceId(A), frame(2, vec![ground(0x00FF00)]), &mut bitmaps, t0 + ms(80));
            scenes.draw(&mut windows, &mut bitmaps, t0 + ms(80));
            assert_eq!(colour(&g, &windows, A, middle), rgba(0x00FF00), "its next frame is drawn");
            assert_eq!(presented(&mut scenes), [(A, 2)]);

            // Within the ceiling: a hidden window keeps its canvas and shows at once.
            let mut roomy = Windows::default();
            let mut scenes = Scenes::new(&g.screen);
            local(&mut roomy, &[A], t0);
            scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFF0000)]), &mut bitmaps, t0);
            scenes.draw(&mut roomy, &mut bitmaps, t0);
            local(&mut roomy, &[], t0 + ms(16));
            scenes.draw(&mut roomy, &mut bitmaps, t0 + ms(32));
            assert!(canvas(&scenes, A), "hidden within the ceiling: its canvas kept");
            local(&mut roomy, &[A], t0 + ms(48));
            assert_eq!(colour(&g, &roomy, A, middle), rgba(0xFF0000), "shown again with its last picture at once");
        }

        /// Acceptance T37c (3): the pictures of a window's new list are
        /// pinned as its frame comes, not when it is drawn: pictures that
        /// come between the frame and the drawing over the budget do not
        /// push them out.
        #[test]
        fn a_new_lists_pictures_are_pinned_as_the_frame_comes() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            place(&mut windows, &[A]);
            // Room for one picture.
            let mut bitmaps = Bitmaps::with_budget(256);
            let cover = picture([0, 120, 240]);
            let on_cover = (14.0, 14.0);
            let t0 = Instant::now();
            bring(&mut bitmaps, &cover);
            scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFFFFFF), image(RectF::new(10.0, 10.0, 8.0, 8.0), &cover.0)]), &mut bitmaps, t0);
            // Before the next drawing a frame of the screen shows a picture of its own.
            bitmaps.begin_frame();
            bring(&mut bitmaps, &picture([1, 2, 3]));
            scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16));
            assert_eq!(bitmaps.wants(), [], "the window's picture was pinned with its frame: not asked of the server again");
            assert_eq!(colour(&g, &windows, A, on_cover), [0, 120, 240, 255], "drawn with its picture");
        }
    }

    mod t37d {
        //! T37d: a hint's motion begun since the last frame
        //! wants the Mac's next frame before it is drawn, and the hints see
        //! the prims by their positions in the window's list.

        use super::*;

        /// Acceptance (1): a motion that begins after the last frame (a
        /// press, a wheel, a frame of the server started it) wants the
        /// Mac's next frame at its start, asked before that frame draws
        /// it: the window's loop asks first, then draws.
        #[test]
        fn t37d_a_motion_begun_since_the_last_frame_is_wanted_before_it_is_drawn() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            place(&mut windows, &[A, B]);
            let mut bitmaps = Bitmaps::default();
            let t0 = Instant::now();
            let t1 = t0 + ms(40);
            let mut moves = Moves { id: SurfaceId(A), from: t1, until: t1 + ms(100) };
            scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFF0000)]), &mut bitmaps, t0);
            scenes.frame(SurfaceId(B), frame(1, vec![ground(0x0000FF)]), &mut bitmaps, t0);
            assert_eq!(scenes.draw_with(&mut windows, &mut bitmaps, &mut moves, t0).len(), 2, "the harness: both first frames drawn");
            assert!(!scenes.moving(&moves, t0 + ms(16)), "before the motion nothing is wanted");
            assert!(scenes.moving(&moves, t1), "the motion begun since: the frame at its start is wanted");
            assert!(scenes.moving(&moves, t1 + ms(50)), "and while it moves, drawn or not");
        }

        /// A window's hints that see what [`Motions::frame`] gives them, and
        /// move the pieces at positions `range` of its list: each prim there
        /// a white plate over `rect` (a list scrolled, a page turned).
        struct Seen {
            id: SurfaceId,
            range: (u32, u32),
            rect: RectF,
            seen: Vec<Vec<(u32, Prim)>>,
        }

        impl Motions for Seen {
            fn moving(&self, _: SurfaceId, _: Instant) -> bool {
                false
            }

            fn frame(&mut self, id: SurfaceId, prims: &mut Vec<(u32, Prim)>, _: Instant) {
                if id != self.id {
                    return;
                }
                self.seen.push(prims.clone());
                for (at, prim) in prims.iter_mut() {
                    if (self.range.0..self.range.1).contains(at) {
                        let Lenient::Known(Piece::Prim(white)) = plate("moved", self.rect, 0xFFFFFF) else { unreachable!("a plate is a prim") };
                        *prim = white;
                    }
                }
            }

            fn input(&mut self, _: SurfaceId, _: apps::Input, _: Instant) -> apps::Route {
                apps::Route::Server
            }
        }

        fn prim(piece: &Lenient<Piece>) -> Prim {
            let Lenient::Known(Piece::Prim(prim)) = piece else { panic!("the harness: a prim") };
            prim.clone()
        }

        /// Acceptance (2): the hints' ranges count the positions of the
        /// window's list (T36c keeps a placeholder where the daemon left a
        /// piece out, so that they are the program's): the hints see each
        /// prim with its position in the list, a placeholder's and a
        /// picture's not here yet (none drawn in its place before) shifting
        /// none of them, and what they move at a position is what is drawn
        /// there. Once the picture comes it is seen at its own position.
        #[test]
        fn t37d_the_hints_see_the_prims_at_their_positions_in_the_list() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            place(&mut windows, &[A]);
            let mut bitmaps = Bitmaps::default();
            let t0 = Instant::now();
            let (red, blue, green) = (0xFF0000, 0x0000FF, 0x00FF00);
            let (left, right) = (RectF::new(0.0, 0.0, 50.0, 30.0), RectF::new(50.0, 0.0, 50.0, 30.0));
            let (low_left, low_right) = (RectF::new(0.0, 30.0, 50.0, 30.0), RectF::new(50.0, 30.0, 50.0, 30.0));
            let cover = picture([0, 120, 240]);
            let list = vec![
                Lenient::Unknown,
                plate("a", left, red),
                image(right, &cover.0),
                plate("b", low_left, blue),
                Lenient::Unknown,
                plate("c", low_right, green),
            ];
            let mut seen = Seen { id: SurfaceId(A), range: (3, 4), rect: low_left, seen: Vec::new() };
            scenes.frame(SurfaceId(A), frame(1, list.clone()), &mut bitmaps, t0);
            assert_eq!(scenes.draw_with(&mut windows, &mut bitmaps, &mut seen, t0).len(), 1, "the harness: A drawn");
            let positions = |prims: &[(u32, Prim)]| prims.iter().map(|(at, _)| *at).collect::<Vec<u32>>();
            let first = seen.seen.last().expect("the hints were asked for the frame").clone();
            assert_eq!(positions(&first), [1, 3, 5], "each prim at its position in the list, the placeholders' and the missing picture's skipped");
            assert_eq!(first, [(1, prim(&list[1])), (3, prim(&list[3])), (5, prim(&list[5]))], "the prims as the list has them");
            assert_eq!(colour(&g, &windows, A, (25.0, 45.0)), [255; 4], "position 3, moved by the hints, is drawn moved");
            assert_eq!(colour(&g, &windows, A, (25.0, 15.0)), rgba(red), "position 1 is not");
            assert_eq!(colour(&g, &windows, A, (75.0, 45.0)), rgba(green), "nor is position 5");

            bitmaps.begin_frame();
            bring(&mut bitmaps, &cover);
            assert_eq!(scenes.draw_with(&mut windows, &mut bitmaps, &mut seen, t0 + ms(16)).len(), 1, "the harness: the picture came, A drawn again");
            let later = seen.seen.last().unwrap();
            assert_eq!(positions(later), [1, 2, 3, 5], "the picture at its own position");
            assert_eq!(colour(&g, &windows, A, (75.0, 15.0)), [0, 120, 240, 255], "the harness: the picture is drawn");
            assert_eq!(colour(&g, &windows, A, (25.0, 45.0)), [255; 4], "position 3 still the one moved");
        }
    }

    mod t37e {
        //! T37e: a copy of a window's pixels and its scene's
        //! frame are numbered by one count (the compositor's `win.serial`);
        //! a window drawn from its scene goes back to its pixels only for a
        //! copy newer than its scene's frame. The window shown again (after
        //! it was minimized, or on another desktop) gets a copy and a new
        //! frame of its scene in one frame of the Mac: the frame is not
        //! lost, and `Presented` goes for it, or the compositor holds the
        //! app's frame callbacks.

        use super::t37c::{canvas, copy, local, presented, BLUE, COPIED, COPY};
        use super::*;
        use crate::windows::Upload;

        /// A tile of a later copy, BGRA; drawn it reads as [`TILED`].
        const TILE: [u8; 4] = [200, 40, 90, 255];
        const TILED: [u8; 4] = [90, 40, 200, 255];
        /// Where it goes, in pixels.
        const TILE_AT: Rect = Rect { x: 0, y: 0, w: 40, h: 40 };
        const MIDDLE: (f32, f32) = (50.0, 30.0);

        /// Window A shown by frame 1 of its scene (red) over its pixels
        /// (blue), told `Presented` for it.
        fn shown_by_its_scene(g: &Gpu, t0: Instant) -> (Scenes, Windows, Bitmaps) {
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            let mut bitmaps = Bitmaps::default();
            local(&mut windows, &[A], t0);
            pixels(g, &mut windows, A, BLUE);
            scenes.frame(SurfaceId(A), frame(1, vec![ground(0xFF0000)]), &mut bitmaps, t0);
            scenes.draw(&mut windows, &mut bitmaps, t0);
            assert_eq!(colour(g, &windows, A, MIDDLE), rgba(0xFF0000), "the harness: A shown by its scene");
            assert_eq!(presented(&mut scenes), [(A, 1)], "the harness: frame 1 told");
            (scenes, windows, bitmaps)
        }

        /// Copy `serial` of A: only [`TILE_AT`] changed, all [`TILE`].
        fn tile(g: &Gpu, windows: &mut Windows, serial: u64) {
            let upload = Upload { moves: Vec::new(), rects: vec![(TILE_AT, TILE.repeat((TILE_AT.w * TILE_AT.h) as usize))] };
            windows.update(&g.device, &g.queue, SurfaceId(A), serial, &upload);
        }

        /// The first point of A's texture that is not `want` at (x, y) in pixels.
        fn first_not(g: &Gpu, windows: &Windows, want: impl Fn(u32, u32) -> [u8; 4]) -> Option<((u32, u32), [u8; 4])> {
            let Some((px, size, _)) = shown(g, windows, A) else { panic!("window A is drawn") };
            assert_eq!(size, PX, "a texture of the size the pixels had");
            px.chunks(4).enumerate().find_map(|(i, p)| {
                let (x, y) = (i as u32 % PX.0, i as u32 / PX.0);
                (p != want(x, y)).then(|| ((x, y), [p[0], p[1], p[2], p[3]]))
            })
        }

        /// Acceptance T37e (1, 2): shown again, the window gets copy 2 of
        /// its pixels and frame 3 of its scene in one frame of the Mac:
        /// frame 3 is drawn and stays on screen, `Presented{3}` goes for
        /// it. A later copy (4) brings the window back to its pixels with
        /// nothing old in them (T37c): copy 2 under the scene, the tile of
        /// copy 4 over it.
        #[test]
        fn a_copy_and_a_newer_scene_frame_in_one_mac_frame_show_the_scene() {
            let Some(g) = gpu() else { return };
            let t0 = Instant::now();
            let (mut scenes, mut windows, mut bitmaps) = shown_by_its_scene(&g, t0);
            // Minimized and shown again (within the ceiling: its texture kept).
            local(&mut windows, &[], t0 + ms(16));
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16)), [], "the harness: nothing new while hidden");
            local(&mut windows, &[A], t0 + ms(32));

            // One frame of the Mac: the copy the compositor starts as it shows
            // the window, then the app's new frame, numbered after it.
            copy(&g, &mut windows, A, 2, COPY);
            scenes.frame(SurfaceId(A), frame(3, vec![ground(0x00FF00)]), &mut bitmaps, t0 + ms(48));
            let drawn = scenes.draw(&mut windows, &mut bitmaps, t0 + ms(48));
            assert_eq!(drawn, [SurfaceId(A)], "frame 3 is newer than copy 2: it is drawn, not let go with the window's scene");
            assert_eq!(colour(&g, &windows, A, MIDDLE), rgba(0x00FF00), "frame 3 is on screen, not copy 2");
            assert!(windows.shows_scene(SurfaceId(A)), "the window shows its scene");
            assert_eq!(presented(&mut scenes), [(A, 3)], "Presented{{3}} goes: the compositor lets the app draw on");
            assert!(canvas(&scenes, A), "the window keeps its canvas here");

            // The Mac's next frame: nothing new, the scene stays, told once.
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(64)), [], "nothing new to draw");
            assert_eq!(colour(&g, &windows, A, MIDDLE), rgba(0x00FF00), "frame 3 stays on screen");
            assert_eq!(presented(&mut scenes), [], "frame 3 told once");

            // Copy 4, newer than frame 3, of one changed tile: back to the
            // pixels, copy 2 with the tile over it, no blue of before.
            tile(&g, &mut windows, 4);
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(80)), [], "copy 4 is newer than frame 3: nothing of the scene drawn over it");
            let want = |x: u32, y: u32| if x < TILE_AT.w && y < TILE_AT.h { TILED } else { COPIED };
            assert_eq!(first_not(&g, &windows, want), None, "the pixels are copy 2 with copy 4's tile over it, nothing older or of the scene");
            assert_eq!(presented(&mut scenes), [], "no scene frame shown, none told");
            assert!(!canvas(&scenes, A), "the window's canvas here goes");
        }

        /// Acceptance T37e (1), guard (T37c): frame 3 of the scene, then
        /// copy 4 of the pixels in one frame of the Mac: the copy is newer,
        /// the window shows its pixels and the scene does not take over;
        /// the copy's own `Presented{4}` (sent as it comes) covers frame 3.
        #[test]
        fn a_scene_frame_then_a_newer_copy_in_one_mac_frame_show_the_pixels() {
            let Some(g) = gpu() else { return };
            let t0 = Instant::now();
            let (mut scenes, mut windows, mut bitmaps) = shown_by_its_scene(&g, t0);
            scenes.frame(SurfaceId(A), frame(3, vec![ground(0x00FF00)]), &mut bitmaps, t0 + ms(16));
            copy(&g, &mut windows, A, 4, COPY);
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16)), [], "copy 4 is newer than frame 3: the scene is not drawn over it");
            assert_eq!(colour(&g, &windows, A, MIDDLE), COPIED, "copy 4 is on screen");
            assert!(!windows.shows_scene(SurfaceId(A)), "the window shows its pixels");
            let told = presented(&mut scenes);
            assert!(told.is_empty() || told == [(A, 3)], "nothing but frame 3 may be told, and that is covered by the copy: {told:?}");
            assert!(!canvas(&scenes, A), "the window's canvas here goes");
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, t0 + ms(32)), [], "nor later");
            assert_eq!(colour(&g, &windows, A, MIDDLE), COPIED, "the pixels stay");
            // The next copy changes its tile alone, as a window's copies do.
            tile(&g, &mut windows, 5);
            let want = |x: u32, y: u32| if x < TILE_AT.w && y < TILE_AT.h { TILED } else { COPIED };
            assert_eq!(first_not(&g, &windows, want), None, "copy 4 with copy 5's tile over it");
        }
    }

    mod t37f {
        //! T37f: the client's motions, a Settings page
        //! turning and the launcher's wave, find their prims by the
        //! positions of the window's list, as the window draws them
        //! (`Win::prims`: a piece this client cannot read and a picture not
        //! here yet are left out, the rest keep their positions, T37d). A
        //! placeholder or a missing picture shifts none of their ranges.
        //! Through the session's scenes as the windows' motions
        //! (`impl Motions for apps::Scenes`); no GPU, time passed in.

        use super::*;
        use nova_paint::hint::{Face, WaveCell};
        use nova_paint::Bitmap;
        use nova_remote_protocol::surface::{AppBody, AppFrame, Hint};

        const ID: SurfaceId = SurfaceId(A);
        /// The window «Программы» or Settings, in logical points.
        const WIN: (f32, f32) = (400.0, 300.0);
        /// Right of Settings' sidebar: the page and its title.
        const AREA: RectF = RectF { x: 120.0, y: 0.0, w: 280.0, h: 300.0 };

        /// Text as wide as its letters.
        struct Mono;

        impl Measure for Mono {
            fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
                text.chars().count() as f32 * style.size * 0.5
            }
        }

        /// The session's scenes after window `ID`'s whole frame `list` with
        /// `hint` on it; the hint lies on it (its range counts the list's
        /// positions, placeholders and pictures among them).
        fn scenes_with(list: &[Lenient<Piece>], hint: Hint) -> apps::Scenes {
            let mut scenes = apps::Scenes::default();
            let body = AppBody::Whole(list.to_vec());
            let frame = AppFrame { id: ID, serial: 1, epoch: 1, at_us: 0, size: WIN, scale: 2.0, motion: true, body, hints: Some(vec![Lenient::Known(hint)]), done: true };
            assert_eq!(scenes.apply(frame), apps::Applied::Changed(vec![]), "the harness: the hint lies on its frame");
            scenes
        }

        /// What the window draws of `list`, as `Win::prims` gives it on the
        /// window's first frame: each prim at its position in the list, a
        /// piece this client cannot read and a picture `have` has not left
        /// out (T37d `t37d_the_hints_see_the_prims_at_their_positions_in_the_list`).
        fn placed(list: &[Lenient<Piece>], have: &mut dyn FnMut(&BitmapRef) -> Option<Bitmap>) -> Vec<(u32, Prim)> {
            list.iter().enumerate().filter_map(|(at, p)| Some((at as u32, p.known()?.prim(&mut *have)?))).collect()
        }

        /// `drawn` in short, for a test's message: a plate by its id and
        /// where, a picture and a text by where, a clip and a fade as they are.
        fn sketch(drawn: &[Prim]) -> Vec<String> {
            drawn
                .iter()
                .map(|p| match p {
                    Prim::Plate { id, rect, .. } => format!("{id}@{},{}", rect.x, rect.y),
                    Prim::Bitmap { rect, .. } => format!("picture@{},{}", rect.x, rect.y),
                    Prim::Text { text, pos, .. } => format!("«{text}»@{},{}", pos.0, pos.1),
                    other => format!("{other:?}"),
                })
                .collect()
        }

        fn prims(placed: Vec<(u32, Prim)>) -> Vec<Prim> {
            placed.into_iter().map(|(_, p)| p).collect()
        }

        fn known(prim: &Lenient<Piece>) -> Prim {
            let Lenient::Known(Piece::Prim(prim)) = prim else { panic!("the harness: a prim") };
            prim.clone()
        }

        // A Settings page turning (`Hint::Turn`).

        /// The plate `id` in `drawn`, drawn once: where.
        fn plate_at(drawn: &[Prim], id: &str) -> RectF {
            let rects: Vec<RectF> = drawn.iter().filter(|p| matches!(p, Prim::Plate { id: plate, .. } if plate == id)).map(place_of).collect();
            assert_eq!(rects.len(), 1, "the plate «{id}» drawn once: {:?}", sketch(drawn));
            rects[0]
        }

        /// Where a plate or a picture is drawn.
        fn place_of(prim: &Prim) -> RectF {
            match prim {
                Prim::Plate { rect, .. } | Prim::Bitmap { rect, .. } => *rect,
                other => panic!("the harness: a plate or a picture, not {other:?}"),
            }
        }

        /// The window's frame drawn by its motions at `now`, from what it
        /// draws of `list` (pictures from `have`).
        fn turned(scenes: &mut apps::Scenes, list: &[Lenient<Piece>], have: &mut dyn FnMut(&BitmapRef) -> Option<Bitmap>, now: Instant) -> Vec<Prim> {
            let mut drawn = placed(list, have);
            <apps::Scenes as Motions>::frame(scenes, ID, &mut drawn, now);
            prims(drawn)
        }

        /// The turn at its start in `drawn`: what lies before the page
        /// (`before`) and after it (`after`) drawn as at rest, first and
        /// last; every prim of the page (`page`, plates and pictures)
        /// drawn once, all of them lower by one and the same distance
        /// (the new page comes from below), not at rest.
        fn page_turns(drawn: &[Prim], before: &[Prim], page: &[Prim], after: &[Prim], what: &str) {
            assert!(drawn.starts_with(before), "{what}: what is before the page drawn as at rest, first: {:?}", sketch(drawn));
            assert!(drawn.ends_with(after), "{what}: what is after the page (its title) drawn as at rest, last: {:?}", sketch(drawn));
            let shifts: Vec<(String, f32, f32)> = page
                .iter()
                .map(|rest| {
                    let at = place_of(rest);
                    let now = match rest {
                        Prim::Plate { id, .. } => plate_at(drawn, id),
                        Prim::Bitmap { bitmap, .. } => {
                            let found: Vec<RectF> = drawn.iter().filter(|p| matches!(p, Prim::Bitmap { bitmap: b, .. } if b == bitmap)).map(place_of).collect();
                            assert_eq!(found.len(), 1, "{what}: the page's picture drawn once: {:?}", sketch(drawn));
                            found[0]
                        }
                        other => panic!("the harness: a plate or a picture, not {other:?}"),
                    };
                    (sketch(std::slice::from_ref(rest)).concat(), now.x - at.x, now.y - at.y)
                })
                .collect();
            let dy = shifts[0].2;
            assert!(dy > 1.0, "{what}: the page comes from below at the turn's start, its first prim lower: {shifts:?} in {:?}", sketch(drawn));
            for (prim, dx, by) in &shifts {
                assert!(dx.abs() < 1e-3 && (by - dy).abs() < 1e-3, "{what}: every prim of the page moves as one ({prim}): {shifts:?} in {:?}", sketch(drawn));
            }
        }

        fn row(id: &str, y: f32) -> Lenient<Piece> {
            plate(id, RectF::new(140.0, y, 240.0, 30.0), 0x336699)
        }

        fn turn(page: (u32, u32)) -> Hint {
            Hint::Turn { event: 1, ago_ms: 0, page, area: AREA, side: 1.0, leaving: vec![] }
        }

        /// The sidebar, then `gap` (a piece this client cannot read, or
        /// nothing), then the new page (two rows and a fade of its own),
        /// then the title strip with its text, as Settings lays them out.
        fn settings(gap: Option<Lenient<Piece>>) -> Vec<Lenient<Piece>> {
            let mut list = vec![plate("side", RectF::new(0.0, 0.0, 120.0, 300.0), 0xEEEEEE)];
            list.extend(gap);
            list.extend([row("row", 100.0), piece(Prim::Opacity(0.5)), row("row-2", 140.0)]);
            list.extend([plate("strip", RectF::new(120.0, 0.0, 280.0, 40.0), 0xDDDDDD), text((140.0, 12.0), "Обои")]);
            list
        }

        /// Acceptance, «заглушка перед страницей»: a piece this client
        /// cannot read lies before the new page. The turn moves the page
        /// and only it: the sidebar and the title strip stay in place, as
        /// at rest, and both rows of the page come from below as one.
        #[test]
        fn t37f_a_placeholder_before_the_page_shifts_nothing() {
            let list = settings(Some(Lenient::Unknown));
            let (side, page, title) = (vec![known(&list[0])], vec![known(&list[2]), known(&list[4])], vec![known(&list[5]), known(&list[6])]);
            let mut scenes = scenes_with(&list, turn((2, 5)));
            let t0 = Instant::now();
            assert!(<apps::Scenes as Motions>::moving(&scenes, ID, t0), "the harness: the page turns");
            let drawn = turned(&mut scenes, &list, &mut |_| None, t0);
            page_turns(&drawn, &side, &page, &title, "a placeholder before the page");
        }

        /// The guard of the test above: the same frame without the
        /// placeholder, its page one position earlier, turns so already.
        #[test]
        fn t37f_guard_a_page_without_a_placeholder_turns() {
            let list = settings(None);
            let (side, page, title) = (vec![known(&list[0])], vec![known(&list[1]), known(&list[3])], vec![known(&list[4]), known(&list[5])]);
            let mut scenes = scenes_with(&list, turn((1, 4)));
            let drawn = turned(&mut scenes, &list, &mut |_| None, Instant::now());
            page_turns(&drawn, &side, &page, &title, "no placeholder");
        }

        /// The sidebar and the page's title, then the new page (a row, the
        /// two wallpapers' miniatures `pictures`, a row), then a note at
        /// the window's foot: Settings' «Обои» shown the first time, the
        /// miniatures not on the Mac yet.
        fn wallpapers(pictures: &[(BitmapRef, Vec<u8>)]) -> Vec<Lenient<Piece>> {
            let mut list = vec![plate("side", RectF::new(0.0, 0.0, 120.0, 300.0), 0xEEEEEE), text((140.0, 12.0), "Обои"), row("row", 60.0)];
            list.extend(pictures.iter().enumerate().map(|(i, (r, _))| image(RectF::new(140.0 + 90.0 * i as f32, 100.0, 80.0, 50.0), r)));
            list.extend([row("row-2", 170.0), text((140.0, 280.0), "Подсказка")]);
            list
        }

        /// Acceptance, «картинка на новой странице ещё не пришла»: the
        /// miniatures of the new page have not come. The turn is there all
        /// the same, over the page's own range: its rows come from below as
        /// one, the sidebar, the title and the note stay in place. Once
        /// the miniatures come they are drawn in their place on the page,
        /// moving with it, the turn going on.
        #[test]
        fn t37f_a_picture_not_come_yet_on_the_new_page_leaves_the_turn() {
            let pictures = [picture([200, 40, 40]), picture([40, 200, 40])];
            let bitmaps: Vec<Bitmap> = pictures.iter().map(|(r, rgba)| Bitmap::new(r.width, r.height, rgba.clone())).collect();
            let list = wallpapers(&pictures);
            let (before, after) = (vec![known(&list[0]), known(&list[1])], vec![known(&list[6])]);
            let mut scenes = scenes_with(&list, turn((2, 6)));
            let t0 = Instant::now();
            let rest = prims(placed(&list, &mut |_| None));
            let drawn = turned(&mut scenes, &list, &mut |_| None, t0);
            assert!(drawn != rest, "the miniatures not here yet: the page turns all the same, not at rest: {:?}", sketch(&drawn));
            page_turns(&drawn, &before, &[known(&list[2]), known(&list[5])], &after, "the miniatures not here yet");
            assert!(<apps::Scenes as Motions>::moving(&scenes, ID, t0), "and goes on");

            let mut have = |r: &BitmapRef| pictures.iter().position(|(p, _)| p == r).map(|i| bitmaps[i].clone());
            let drawn = turned(&mut scenes, &list, &mut have, t0);
            let page: Vec<Prim> = list[2..6].iter().map(|p| p.known().and_then(|p| p.prim(&mut have)).expect("the harness: the page's prims")).collect();
            page_turns(&drawn, &before, &page, &after, "the miniatures came");
        }

        /// The guard of the test above: the miniatures on the Mac already,
        /// the page turns so.
        #[test]
        fn t37f_guard_a_page_with_its_pictures_turns() {
            let pictures = [picture([200, 40, 40]), picture([40, 200, 40])];
            let bitmaps: Vec<Bitmap> = pictures.iter().map(|(r, rgba)| Bitmap::new(r.width, r.height, rgba.clone())).collect();
            let list = wallpapers(&pictures);
            let mut have = |r: &BitmapRef| pictures.iter().position(|(p, _)| p == r).map(|i| bitmaps[i].clone());
            let page: Vec<Prim> = list[2..6].iter().map(|p| p.known().and_then(|p| p.prim(&mut have)).expect("the harness: the page's prims")).collect();
            let mut scenes = scenes_with(&list, turn((2, 6)));
            let drawn = turned(&mut scenes, &list, &mut have, Instant::now());
            page_turns(&drawn, &[known(&list[0]), known(&list[1])], &page, &[known(&list[6])], "the miniatures here");
        }

        // The launcher's wave (`Hint::Wave`).

        /// Cells of «Программы».
        const CELLS: usize = 4;

        /// «Программы» with [`CELLS`] programs of pictures of their own:
        /// the window's ground and title, then each cell (its picture, its
        /// name), then the window's foot. A cell of a picture is two prims
        /// at rest and as the launcher redraws it (`launcher::cell`: the
        /// picture alone), its name after them. The pictures, the cells.
        type Launcher = (Vec<(BitmapRef, Vec<u8>)>, Vec<Lenient<Piece>>, Vec<WaveCell>);

        fn launcher() -> Launcher {
            let pictures: Vec<_> = (0..CELLS).map(|i| picture([40 * i as u8, 90, 200])).collect();
            let mut list = vec![ground(0xF0F0F0), text((10.0, 4.0), "Программы")];
            let mut cells = Vec::new();
            for (i, (r, _)) in pictures.iter().enumerate() {
                let rect = RectF::new(20.0 + 90.0 * i as f32, 40.0, 64.0, 64.0);
                let at = list.len() as u32;
                list.extend([image(rect, r), text((rect.x, 110.0), &name(i))]);
                let face = Face::Picture { blob: r.blob.0, width: r.width, height: r.height };
                cells.push(WaveCell { range: (at, at + 2), row: 0, col: i as u16, rect, id: format!("apps-{i}"), face });
            }
            list.push(plate("foot", RectF::new(0.0, 280.0, 400.0, 20.0), 0xE0E0E0));
            (pictures, list, cells)
        }

        fn name(i: usize) -> String {
            format!("Прога {i}")
        }

        /// What the eye follows in a frame of «Программы»: its texts by
        /// what they say and its pictures by whose they are (`p0`, `p1`…).
        fn marks(drawn: &[Prim], bitmaps: &[Bitmap]) -> Vec<String> {
            drawn
                .iter()
                .filter_map(|p| match p {
                    Prim::Text { text, .. } => Some(text.clone()),
                    Prim::Bitmap { bitmap, .. } => Some(bitmaps.iter().position(|b| b == bitmap).map_or_else(|| "a picture of no cell".into(), |i| format!("p{i}"))),
                    _ => None,
                })
                .collect()
        }

        /// The window's frame drawn by its motions at `now` with the wave's
        /// paint: the pictures `bitmaps` there but those `missing`.
        fn waved(scenes: &mut apps::Scenes, list: &[Lenient<Piece>], pictures: &[(BitmapRef, Vec<u8>)], bitmaps: &[Bitmap], missing: &[usize], now: Instant) -> Vec<Prim> {
            let mut have = |r: &BitmapRef| pictures.iter().position(|(p, _)| p == r).filter(|i| !missing.contains(i)).map(|i| bitmaps[i].clone());
            let mut drawn = placed(list, &mut have);
            let theme = Theme::from_json(include_str!("../../../design/tokens.json")).expect("the theme's tokens");
            let mut paint = Paint { theme: &theme, mode: Mode::Light, size: WIN, m: &mut Mono, bitmap: &mut have };
            <apps::Scenes as Motions>::frame_in(scenes, ID, &mut drawn, now, &mut paint);
            prims(drawn)
        }

        /// Each cell of `cells` in `drawn` waves with its own prims: its
        /// picture under a fade of the wave's, its own name right after it.
        fn own_cells(drawn: &[Prim], bitmaps: &[Bitmap], cells: &[usize], what: &str) {
            for &i in cells {
                let at = drawn.iter().position(|p| matches!(p, Prim::Bitmap { bitmap, .. } if *bitmap == bitmaps[i])).unwrap_or_else(|| panic!("{what}: the picture of cell {i} drawn: {:?}", sketch(drawn)));
                assert!(at > 0 && matches!(drawn[at - 1], Prim::Opacity(_)), "{what}: the picture of cell {i} under the wave's fade: {:?}", sketch(&drawn[at.saturating_sub(1)..]));
                assert!(matches!(&drawn.get(at + 1), Some(Prim::Text { text, .. }) if *text == name(i)), "{what}: the name of cell {i} right after its picture: {:?}", sketch(&drawn[at..]));
            }
        }

        /// Acceptance, «у первой ячейки картинка не пришла»: «Программы»
        /// opened the first time in the session, the first cell's picture
        /// not on the Mac yet. The other cells wave each with its own
        /// picture and its own name: every name drawn once and every
        /// picture there once, in the grid's order, none twice, none lost.
        #[test]
        fn t37f_the_first_cells_picture_not_come_yet_shifts_no_cell() {
            let (pictures, list, cells) = launcher();
            let bitmaps: Vec<Bitmap> = pictures.iter().map(|(r, rgba)| Bitmap::new(r.width, r.height, rgba.clone())).collect();
            let mut scenes = scenes_with(&list, Hint::Wave { event: 1, ago_ms: 0, cells });
            let t0 = Instant::now();
            assert!(<apps::Scenes as Motions>::moving(&scenes, ID, t0), "the harness: the wave runs");
            let want = ["Программы", "Прога 0", "p1", "Прога 1", "p2", "Прога 2", "p3", "Прога 3"];
            for ms in [0, 70] {
                let drawn = waved(&mut scenes, &list, &pictures, &bitmaps, &[0], t0 + Duration::from_millis(ms));
                assert_eq!(marks(&drawn, &bitmaps), want, "{ms} ms: each name and picture once, in order, the first picture not here");
                own_cells(&drawn, &bitmaps, &[1, 2, 3], &format!("{ms} ms, the first picture not here"));
                assert!(drawn.ends_with(&[known(&list[list.len() - 1])]), "{ms} ms: the window's foot in place, last: {:?}", sketch(&drawn));
            }
        }

        /// The guard of the test above: all the pictures on the Mac, every
        /// cell waves with its own prims.
        #[test]
        fn t37f_guard_the_wave_with_all_its_pictures() {
            let (pictures, list, cells) = launcher();
            let bitmaps: Vec<Bitmap> = pictures.iter().map(|(r, rgba)| Bitmap::new(r.width, r.height, rgba.clone())).collect();
            let mut scenes = scenes_with(&list, Hint::Wave { event: 1, ago_ms: 0, cells });
            let t0 = Instant::now();
            let rest = prims(placed(&list, &mut |r| pictures.iter().position(|(p, _)| p == r).map(|i| bitmaps[i].clone())));
            let drawn = waved(&mut scenes, &list, &pictures, &bitmaps, &[], t0);
            assert!(drawn != rest, "the wave is drawn: {:?}", sketch(&drawn));
            assert_eq!(marks(&drawn, &bitmaps), ["Программы", "p0", "Прога 0", "p1", "Прога 1", "p2", "Прога 2", "p3", "Прога 3"]);
            own_cells(&drawn, &bitmaps, &[0, 1, 2, 3], "all the pictures here");
        }
    }

    mod t58 {
        //! T58: a layer surface of a NovaOS program
        //! (Monitoring's widgets on the desktop) comes by its scene as a
        //! window of a NovaOS program does: drawn here into a texture of
        //! its own, which goes where the frame's layer place puts it, in
        //! its slot (`Surfaces::layers`), not at a window's `Content`.

        use super::*;
        use nova_paint::LayerSlot;
        use nova_remote_protocol::scene::LayerPlace;

        /// The widgets' layer surface, named as the server names a surface
        /// that is no window's root.
        const WIDGETS: SurfaceId = SurfaceId((1 << 62) + 5);

        /// What the screen draws in `slot`: each surface's pixels read back
        /// as RGBA, the texture's size, and where it goes.
        fn in_slot(g: &Gpu, windows: &Windows, slot: LayerSlot) -> Vec<(Vec<u8>, (u32, u32), RectF)> {
            windows
                .layers(slot)
                .iter()
                .map(|s| {
                    let texture = s.view.texture();
                    let mut px = offscreen::read(&g.device, &g.queue, texture);
                    if matches!(texture.format(), wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb) {
                        for p in px.chunks_mut(4) {
                            p.swap(0, 2);
                        }
                    }
                    (px, (texture.width(), texture.height()), s.rect)
                })
                .collect()
        }

        #[test]
        fn layers_by_slot() {
            let Some(g) = gpu() else { return };
            let mut scenes = Scenes::new(&g.screen);
            let mut windows = Windows::default();
            let mut bitmaps = Bitmaps::default();
            let place = LayerPlace { slot: LayerSlot::Below, surface: WIDGETS, rect: RectF::new(40.0, 30.0, SIZE.0, SIZE.1) };
            windows.place_layers(&[place]);
            let t0 = Instant::now();
            scenes.frame(WIDGETS, frame(1, vec![ground(0x2080F0)]), &mut bitmaps, t0);
            assert_eq!(scenes.draw(&mut windows, &mut bitmaps, t0), [WIDGETS], "the widgets' first frame is drawn here");

            let below = in_slot(&g, &windows, LayerSlot::Below);
            assert_eq!(below.len(), 1, "the widgets are drawn in the bottom layer, from their scene");
            let (px, size, rect) = &below[0];
            assert_eq!((*size, *rect), (PX, place.rect), "a texture of its size in pixels (size × scale), where the frame puts the layer");
            assert_eq!(at(px, (50.0, 30.0)), rgba(0x2080F0), "what the program laid out, drawn here");
            assert!(windows.layers(LayerSlot::Top).is_empty() && windows.layers(LayerSlot::Overlay).is_empty(), "only in its own slot");
            assert!(windows.window(WindowId(WIDGETS.0)).is_empty(), "a layer is no window");

            // A new frame of the program: the layer is drawn again, in place.
            scenes.frame(WIDGETS, frame(2, vec![ground(0x30C060)]), &mut bitmaps, t0 + ms(16));
            scenes.draw(&mut windows, &mut bitmaps, t0 + ms(16));
            let below = in_slot(&g, &windows, LayerSlot::Below);
            assert_eq!(below.len(), 1);
            assert_eq!(at(&below[0].0, (50.0, 30.0)), rgba(0x30C060), "its next frame shows");
            let presented = scenes.presented();
            assert!(
                presented.contains(&ToServer::Presented { id: WIDGETS, serial: 2 }),
                "the server hears the layer's frame is on the glass, as a window's: {presented:?}"
            );
        }
    }
}
