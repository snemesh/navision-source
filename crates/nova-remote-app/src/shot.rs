// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--shot PATH`: a session's picture drawn once with no window, on any GPU
//! adapter (a software one included), for checks that hold it against the
//! server's own screenshot (`scripts/check-remote-app`). The session is the
//! window's ([`Live`]); only the loop is this one: it waits for the scene
//! and every window's pixels, lets the stream settle and what the client
//! draws itself come to rest (a panel it opens, on its own clock), draws
//! and writes the PNG.

use crate::live::{Live, Wake, Waker};
use crate::scenes::Scenes;
use nova_remote_client::State;
use nova_remote_protocol::hello::Attach;
use nova_shell_live::FRAME;
use nova_render_wgpu::{offscreen, Desktop, Renderer, Scene, SystemRaster, Wall};
use std::path::Path;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// After the scene and every window it places came, how long the stream
/// goes on before the picture is taken: the frames that follow the first
/// (pictures the scene asked for, the window's next commits) come within a
/// few of the server's frames even on llvmpipe.
const SETTLE: Duration = Duration::from_secs(2);

/// Connect to what `nova-remote attach` printed at `host`, with a screen of
/// `size` points, and write the picture to `out`. Returns a JSON line: the
/// picture's size and where the scene put the windows' pixels (they move
/// on their own; a check may leave them out).
pub fn run(attach: Attach, host: String, size: (u32, u32), out: &Path) -> Result<String, String> {
    let mut shot = Shot::new(attach, host, size)?;
    shot.settle()?;
    shot.picture(out)
}

/// `--shots`: the session of [`run`], held open. Once it has settled it
/// prints `ready`; then the loop draws a frame every refresh, as a 60 Hz
/// screen does, and each line on stdin is a path the frame drawn at that
/// moment goes to, in motion or not (`scripts/check-remote-app --motion`
/// catches the client's own motions midway): a JSON line per picture, as
/// [`run`]'s. It ends when stdin does.
pub fn many(attach: Attach, host: String, size: (u32, u32)) -> Result<(), String> {
    let mut shot = Shot::new(attach, host, size)?;
    shot.settle()?;
    let (tx, paths) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines() {
            match line {
                Ok(path) => {
                    if tx.send(path).is_err() {
                        return;
                    }
                }
                Err(why) => return tracing::warn!("--shots: stdin: {why}"),
            }
        }
    });
    println!("ready");
    loop {
        let next = Instant::now() + FRAME;
        loop {
            match paths.try_recv() {
                Ok(path) => println!("{}", shot.picture(Path::new(path.trim()))?),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        shot.step(Some(next.saturating_duration_since(Instant::now())))?;
    }
}

/// A session drawn with no window: what [`run`] and [`many`] share.
struct Shot {
    device: wgpu::Device,
    queue: wgpu::Queue,
    rx: mpsc::Receiver<Wake>,
    live: Live,
    renderer: Renderer,
    shaper: nova_raster::text::TextShaper,
}

impl Shot {
    fn new(attach: Attach, host: String, size: (u32, u32)) -> Result<Self, String> {
        let (device, queue) = offscreen::headless().ok_or("no GPU adapter, not even a software one")?;
        let (tx, rx) = mpsc::channel::<Wake>();
        let waker: Waker = Arc::new(move |w| {
            // The loop has ended: nothing waits for it any more.
            let _ = tx.send(w);
        });
        let mut live = Live::new(waker);
        live.resized(size.0, size.1, 1.0);
        live.direct(attach, host, Instant::now());
        let theme = crate::app::theme();
        let renderer = renderer(&device, &queue, &mut live);
        // The dock is laid out here, its text measured as the window's is.
        let shaper = nova_raster::text::TextShaper::new(&theme.fonts.ui, &theme.fonts.mono);
        Ok(Self { device, queue, rx, live, renderer, shaper })
    }

    /// Until the scene and every window's pixels came, the stream went on
    /// for [`SETTLE`] and what the client draws itself came to rest.
    fn settle(&mut self) -> Result<(), String> {
        let mut ready_at: Option<Instant> = None;
        let mut moving = false;
        loop {
            // While a part the client draws itself moves, the loop steps it as a
            // 60 Hz screen would; a part that never rests is bounded by the
            // caller's own limit, as the wait for the session is.
            let wait = if moving { Some(FRAME) } else { ready_at.map(|at| at.saturating_duration_since(Instant::now())) };
            moving = self.step(wait)?;
            if ready_at.is_none() && self.live.screen_scene().is_some() && self.live.windows.all_drawn() {
                ready_at = Some(Instant::now() + SETTLE);
            }
            if !moving && ready_at.is_some_and(|at| Instant::now() >= at) {
                return Ok(());
            }
        }
    }

    /// One wake of the loop (`wait`: at most that long; `None`: until
    /// something comes), and a frame drawn once the scene is there:
    /// whether anything the client draws itself still moves.
    fn step(&mut self, wait: Option<Duration>) -> Result<bool, String> {
        let wake = match wait {
            Some(wait) => match self.rx.recv_timeout(wait) {
                Ok(w) => Some(w),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the session ended".into()),
            },
            // Until the session is there it is all that can happen: the
            // caller bounds the wait (a check's own limit).
            None => Some(self.rx.recv().map_err(|_| "the session ended".to_string())?),
        };
        let now = Instant::now();
        match wake {
            Some(Wake::Net) => {
                self.live.read(Some((&self.device, &self.queue)), now);
            }
            Some(Wake::Ssh(result, host, run)) => self.live.ssh(result, host, run, now),
            // No pages here: nothing deploys.
            Some(Wake::Redraw | Wake::Deploy(_) | Wake::Language) | None => {}
        }
        if let State::Failed(why) = self.live.state() {
            return Err(why.clone());
        }
        if self.live.screen_scene().is_none() {
            return Ok(false);
        }
        let moving = self.live.tick(now);
        draw(&mut self.renderer, &mut self.live, &mut self.shaper);
        Ok(moving)
    }

    /// The frame drawn now, written to `out`; the JSON line of [`run`].
    fn picture(&mut self, out: &Path) -> Result<String, String> {
        self.live.tick(Instant::now());
        let px = draw(&mut self.renderer, &mut self.live, &mut self.shaper);
        let rgba = shown(&self.device, &self.queue, &mut self.renderer).ok_or("nothing was drawn")?;
        let size = nova_raster::tiny_skia::IntSize::from_wh(px.0, px.1).ok_or("an empty picture")?;
        let pixmap = nova_raster::tiny_skia::Pixmap::from_vec(rgba, size).ok_or("the picture's bytes do not fit its size")?;
        pixmap.save_png(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let live = &self.live;
        let windows: Vec<[f32; 4]> = live.windows.rects().iter().map(|r| [r.x, r.y, r.w, r.h]).collect();
        let adapter = offscreen::adapter();
        let own = live.own_parts();
        Ok(serde_json::json!({ "size": [px.0, px.1], "windows": windows, "own_dock": live.own_dock(), "own": own, "adapter": adapter }).to_string())
    }
}

/// The renderer the picture is drawn with, and the session's app windows
/// drawn with what it draws with ([`Live::scenes`]), so that the picture
/// shows them as the window does.
pub(crate) fn renderer(device: &wgpu::Device, queue: &wgpu::Queue, live: &mut Live) -> Renderer {
    let theme = crate::app::theme();
    let raster = SystemRaster::new(&theme.fonts.ui, &theme.fonts.mono);
    let renderer = Renderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(raster));
    live.scenes(Scenes::new(&renderer));
    renderer
}

/// The picture as the window's screen shows it: the canvas presented, with
/// the frame before a theme change drawn over it while the theme opens
/// ([`Renderer::present`]); none before the first frame.
fn shown(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer) -> Option<Vec<u8>> {
    let canvas = renderer.canvas()?;
    let size = wgpu::Extent3d { width: canvas.width(), height: canvas.height(), depth_or_array_layers: 1 };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nova shot"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    renderer.present(&texture.create_view(&Default::default()), format);
    Some(offscreen::read(device, queue, &texture))
}

/// The session's frame drawn as the window draws it; the canvas's size.
fn draw(renderer: &mut Renderer, live: &mut Live, shaper: &mut nova_raster::text::TextShaper) -> (u32, u32) {
    let Some(((w, h), wall)) = live.screen_scene() else { return (0, 0) };
    let now = Instant::now();
    let wall = wall.map(|w| Wall { look: w.look, phase: w.phase, dust: w.dust, time: w.time });
    let (under, beneath) = live.dissolve(now);
    let wall = wall.map(|wall| Desktop { wall, under, beneath });
    let prims = live.prims(shaper, now).to_vec();
    // A theme opens over the frame drawn last, as the window opens it.
    let (keep, uncover) = live.opening((w, h), 1.0, now);
    if keep {
        renderer.keep_old();
    }
    renderer.uncover(uncover);
    let scene = Scene { size: (w, h), scale: 1.0, wall, prims: &prims, surfaces: &live.windows };
    let px = scene.px();
    renderer.render(&scene);
    // What the screen and the app windows draw with ages once a frame.
    renderer.end_frame();
    live.shown();
    px
}

/// T37b: the picture shows NovaOS's apps' windows drawn from
/// their scenes, and what all the targets share ages once a frame. On a
/// real (or software) GPU; skipped without an adapter (the macOS sandbox
/// of an agent hides Metal). Nothing here waits.
#[cfg(test)]
mod t37b {
    use super::*;
    use crate::live::testkit::{arrive, frame, hear, welcomed, wired};
    use crate::net::FromNet;
    use nova_anim::RectF;
    use nova_core::WindowId;
    use nova_paint::{PlateStyle, Prim, TextStyle};
    use nova_raster::text::TextShaper;
    use nova_remote_protocol::hello::Offers;
    use nova_remote_protocol::scene::{Delta, Lenient, Piece, Place};
    use nova_remote_protocol::surface::{AppBody, AppFrame, SurfaceId};
    use nova_theme::Color;

    /// The screen: 320 × 200 points, drawn at scale 1.
    const SCREEN: (f32, f32) = (320.0, 200.0);
    const A: SurfaceId = SurfaceId(5);
    /// Where the scene puts app window A.
    const AT: RectF = RectF { x: 40.0, y: 30.0, w: 100.0, h: 60.0 };

    struct Shot {
        device: wgpu::Device,
        queue: wgpu::Queue,
        live: Live,
        renderer: Renderer,
        shaper: TextShaper,
    }

    /// A live session and the picture's renderer, made as `run` makes them.
    fn shot(now: Instant) -> Option<Shot> {
        let (device, queue) = offscreen::for_test()?;
        let (mut live, _) = wired();
        let renderer = renderer(&device, &queue, &mut live);
        welcomed(&mut live, Offers::default(), now);
        let theme = crate::app::theme();
        let shaper = TextShaper::new(&theme.fonts.ui, &theme.fonts.mono);
        Some(Shot { device, queue, live, renderer, shaper })
    }

    /// Frame `serial` of the screen: `list`, the scene putting window A at [`AT`].
    fn screen(serial: u64, list: Vec<Piece>) -> nova_remote_protocol::scene::Frame {
        let mut f = frame(serial, &[], vec![]);
        f.size = SCREEN;
        f.prims = Delta::whole(&list);
        f.places = vec![Place { window: WindowId(A.0), surface: A, rect: AT, radius: 0.0, alpha: 1.0 }];
        f
    }

    fn content() -> Piece {
        Piece::Prim(Prim::Content { window: WindowId(A.0) })
    }

    /// The colour of the picture at point `(x, y)` of the screen.
    fn at(s: &Shot, (x, y): (u32, u32)) -> [u8; 4] {
        let canvas = s.renderer.canvas().expect("the picture was drawn");
        let px = offscreen::read(&s.device, &s.queue, canvas);
        let i = ((y * canvas.width() + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    /// Acceptance (3): the picture `--shot` takes shows an app window drawn
    /// from its scene where the scene puts it, as the window does.
    #[test]
    fn the_shot_draws_an_apps_window_from_its_scene() {
        let now = Instant::now();
        let Some(mut s) = shot(now) else { return };
        arrive(&mut s.live, screen(1, vec![content()]), now);
        let red = Color::hex(0xFF0000);
        let ground = Prim::Plate { id: "ground".into(), rect: RectF::new(0.0, 0.0, AT.w, AT.h), style: PlateStyle::fill(0.0, red, red) };
        let body = AppBody::Whole(vec![Lenient::Known(Piece::Prim(ground))]);
        let app = AppFrame { id: A, serial: 1, epoch: 1, at_us: 0, size: (AT.w, AT.h), scale: 1.0, motion: true, body, hints: None, done: true };
        hear(&mut s.live, FromNet::Scene(Box::new(app)), None, now);
        assert!(s.live.session.scenes().window(A).is_some(), "the harness: the session has A's frame");
        let px = draw(&mut s.renderer, &mut s.live, &mut s.shaper);
        assert_eq!(px, (SCREEN.0 as u32, SCREEN.1 as u32), "the harness: the picture of the screen's size");
        let middle = ((AT.x + AT.w / 2.0) as u32, (AT.y + AT.h / 2.0) as u32);
        assert_eq!(at(&s, middle), [255, 0, 0, 255], "the app window drawn from its scene is in the picture, where the scene puts it");
    }

    /// Acceptance (3): what every target draws with (here, text) ages once
    /// a frame of the picture: a text drawn once and then no more is let
    /// go after its age of frames (`TEXT_FRAMES` of nova-render-wgpu, 600),
    /// not kept for ever.
    #[test]
    fn the_shot_ages_the_shared_caches_once_a_frame() {
        let now = Instant::now();
        let Some(mut s) = shot(now) else { return };
        let style = TextStyle { size: 12.0, weight: 400, color: Color::hex(0xFFFFFF), mono: false, read: 0, tracking: 0.0, italic: false };
        let text = Piece::Prim(Prim::Text { pos: (10.0, 150.0), text: "Файлы".into(), style });
        arrive(&mut s.live, screen(1, vec![content(), text]), now);
        draw(&mut s.renderer, &mut s.live, &mut s.shaper);
        assert_eq!(s.renderer.stats().texts, 1, "the harness: the text is kept for the next frames");
        arrive(&mut s.live, screen(2, vec![content()]), now);
        // More frames than the text's age: 600, and a few.
        for _ in 0..620 {
            draw(&mut s.renderer, &mut s.live, &mut s.shaper);
        }
        assert_eq!(s.renderer.stats().texts, 0, "a text drawn by no frame for 620 frames of the picture is let go: the caches age once a frame");
    }
}

/// T64a: the picture `--shots` takes while a theme opens is NovaOS's: the
/// frame before the change kept and drawn over the new one outside the
/// circle it opens through, as the window draws it (`app.rs`), not the new
/// theme all at once (`check-remote-app --motion-only`, Theme). On a GPU;
/// skipped without one.
#[cfg(test)]
mod t64a {
    use super::*;
    use crate::live::testkit::{arrive, frame, welcomed, wired};
    use nova_anim::RectF;
    use nova_paint::{PlateStyle, Prim};
    use nova_raster::text::TextShaper;
    use nova_remote_protocol::hello::Offers;
    use nova_remote_protocol::scene::local::RevealModel;
    use nova_remote_protocol::scene::{Delta, Piece};
    use nova_theme::Color;

    const SCREEN: (f32, f32) = (320.0, 200.0);

    /// Frame `serial` of the screen: one plate of `color` over all of it.
    fn painted(serial: u64, color: u32) -> nova_remote_protocol::scene::Frame {
        let mut f = frame(serial, &[], vec![]);
        f.size = SCREEN;
        let c = Color::hex(color);
        f.prims = Delta::whole(&[Piece::Prim(Prim::Plate { id: "ground".into(), rect: RectF::new(0.0, 0.0, SCREEN.0, SCREEN.1), style: PlateStyle::fill(0.0, c, c) })]);
        f
    }

    #[test]
    fn a_theme_opens_over_the_frame_before_it_through_a_circle() {
        let now = Instant::now();
        let Some((device, queue)) = offscreen::for_test() else {
            return;
        };
        let (mut live, _) = wired();
        let mut renderer = renderer(&device, &queue, &mut live);
        welcomed(&mut live, Offers::default(), now);
        let theme = crate::app::theme();
        let mut shaper = TextShaper::new(&theme.fonts.ui, &theme.fonts.mono);
        arrive(&mut live, painted(1, 0xFF0000), now);
        draw(&mut renderer, &mut live, &mut shaper);
        let canvas = offscreen::read(&device, &queue, renderer.canvas().expect("the picture was drawn"));
        assert!(shown(&device, &queue, &mut renderer) == Some(canvas), "with no theme opening the picture is the canvas as it is");
        let mut next = painted(2, 0x00FF00);
        next.reveal = Some(RevealModel { serial: 1, x: 160.0, y: 100.0, r0: 20.0, secs: 0.9, ago_ms: 0 });
        arrive(&mut live, next, now);
        draw(&mut renderer, &mut live, &mut shaper);
        let px = shown(&device, &queue, &mut renderer).expect("the picture was drawn");
        let at = |x: u32, y: u32| {
            let i = ((y * SCREEN.0 as u32 + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2]]
        };
        assert_eq!(at(160, 100), [0, 255, 0], "the new theme inside the circle, where it opens from");
        assert_eq!(at(4, 4), [255, 0, 0], "the frame before it outside the circle: the theme opens, it does not change at once");
    }
}
