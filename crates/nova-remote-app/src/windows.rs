// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Other programs' windows on the GPU: one texture per window the server
//! streams, updated where a commit changed it, and drawn where the scene
//! places it ([`nova_render_wgpu::Surfaces`]). The scene names windows by
//! `WindowId` and the pixels come by `SurfaceId`; the scene's places join
//! the two. A window can have several places, in the order they are drawn:
//! its own surface and subsurfaces bottom to top, then each popup's.
//!
//! When the client draws the windows itself, it places their pixels too
//! ([`Windows::local`]), and a window that went keeps its pixels while
//! its frame here still fades out ([`GRAVE`]).
//!
//! A window of NovaOS's own apps may come by its scene instead, drawn
//! here into a texture of its own ([`crate::scenes`]): that texture takes
//! the place of its pixels ([`Windows::scene`]) and goes where they would.
//! Its pixels stay under it: a copy of them, which the daemon sends as the
//! tiles that changed since, brings the window back to them.
//!
//! A window that drew and starts at a new size keeps its old texture under
//! [`old_size`] for the client's morph to draw, until nothing places it.

use nova_core::WindowId;
use nova_paint::LayerSlot;
use nova_remote_protocol::scene::{LayerPlace, Place};
use nova_remote_client::local::windows::old_size;
use nova_remote_protocol::surface::{Rect, SurfaceId, Tile};
use nova_remote_tiles::Canvas;
use nova_render_wgpu::{Surface, Surfaces, TabMask};
use nova_shell_live::windows::tab_reveal::{Cut, Side};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a window that went may keep its pixels for its fade-out here:
/// past any closing motion (a few hundred ms), so a window the client
/// never stops placing still lets its texture go.
const GRAVE: Duration = Duration::from_secs(2);

/// How long a window's texture of its old size stays, not yet placed, after
/// it starts at a new one: the scene that starts the morph may come a frame
/// or two after the new size (a fast app answers first). A lifetime of a
/// texture, not a motion: no number of the shell's.
const HOLD: Duration = Duration::from_micros(200_000);

/// Bytes of the textures of windows not shown now (minimized, on another
/// desktop) kept for when they show again: a minimized window flies back
/// out of the Dock with its last pixels. Over it, those hidden longest go
/// first, drawn from their scenes or not; the textures of windows shown
/// never go. Counted with the
/// textures of windows shown: 256 MiB holds eight 4K windows, or some
/// sixty of 1280 × 800, and is a small share of a Mac's memory.
pub const BUDGET: u64 = 256 << 20;

/// The pixels' format: what the server sends (BGRA, premultiplied).
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// What a commit changes in a window's texture, in this order: regions
/// moved within it (scrolling: `(to, from)`, `from` the top-left corner the
/// pixels of `to` come from, copied on the GPU), then the pixels of new
/// tiles (BGRA, premultiplied, rows packed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Upload {
    pub moves: Vec<(Rect, (u32, u32))>,
    pub rects: Vec<(Rect, Vec<u8>)>,
}

/// The tiles applied to a window's [`Canvas`] since its texture last had
/// them: what the next [`Upload`] brings over.
#[derive(Debug, Default)]
pub struct Pending {
    moves: Vec<(Rect, (u32, u32))>,
    /// Where the canvas has pixels the texture, its moves done, lacks.
    stale: Vec<Rect>,
}

impl Pending {
    /// A tile the canvas took.
    pub fn note(&mut self, tile: &Tile) {
        match tile {
            Tile::Moved { rect, from } => {
                // A stale part of the source arrives stale where it moves
                // to (the texture moves its old pixels there). The stale
                // rectangle itself stays: cut from the canvas later, it is
                // right either way.
                let source = Rect::new(from.0, from.1, rect.w, rect.h);
                let carried: Vec<Rect> = self
                    .stale
                    .iter()
                    .filter_map(|r| intersect(*r, source))
                    .map(|r| Rect::new(r.x - from.0 + rect.x, r.y - from.1 + rect.y, r.w, r.h))
                    .collect();
                self.stale.extend(carried);
                self.moves.push((*rect, *from));
            }
            other => self.stale.push(other.rect()),
        }
    }

    /// What brings the texture to `canvas` (the tiles noted, applied), and
    /// nothing pending after.
    pub fn take(&mut self, canvas: &Canvas) -> Upload {
        let stale = merge(std::mem::take(&mut self.stale), canvas.width, canvas.height);
        Upload { moves: std::mem::take(&mut self.moves), rects: cut(canvas, &stale) }
    }
}

/// Where `a` and `b` overlap, if they do.
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = a.x.saturating_add(a.w).min(b.x.saturating_add(b.w));
    let y1 = a.y.saturating_add(a.h).min(b.y.saturating_add(b.h));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// The rectangles to upload for `rects`: their bounds when they cover most
/// of it (one upload instead of many), each on its own otherwise.
pub(crate) fn merge(rects: Vec<Rect>, width: u32, height: u32) -> Vec<Rect> {
    let Some(first) = rects.first().copied() else { return rects };
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x + first.w, first.y + first.h);
    let mut area = 0u64;
    for r in &rects {
        (x0, y0) = (x0.min(r.x), y0.min(r.y));
        (x1, y1) = (x1.max(r.x + r.w), y1.max(r.y + r.h));
        area += u64::from(r.w) * u64::from(r.h);
    }
    let (x1, y1) = (x1.min(width), y1.min(height));
    let bounds = Rect::new(x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0));
    if area * 2 >= u64::from(bounds.w) * u64::from(bounds.h) || rects.len() > 64 {
        vec![bounds]
    } else {
        rects
    }
}

/// The pixels of `rects` in `canvas`, rows packed.
pub(crate) fn cut(canvas: &Canvas, rects: &[Rect]) -> Vec<(Rect, Vec<u8>)> {
    let stride = canvas.width as usize * 4;
    rects
        .iter()
        .filter(|r| r.w > 0 && r.h > 0 && r.fits(canvas.width, canvas.height))
        .map(|r| {
            let mut px = Vec::with_capacity(r.w as usize * r.h as usize * 4);
            for y in r.y..r.y + r.h {
                let start = y as usize * stride + r.x as usize * 4;
                px.extend_from_slice(&canvas.pixels[start..start + r.w as usize * 4]);
            }
            (*r, px)
        })
        .collect()
}

struct Window {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
    /// Changes with every commit applied: the renderer draws it again then.
    serial: u64,
    /// A commit came since it (re)started: it has pixels to show.
    drawn: bool,
    /// The number of the copy of its pixels applied last (`Committed`),
    /// counted with the app's scene frames.
    copy: Option<u64>,
    /// Since when no side places it (minimized, on another desktop); none while placed.
    hidden: Option<Instant>,
    /// Drawn here from the app's scene: pixels that come late are not its.
    scene: bool,
    /// Under the texture of its scene, the window with its pixels as they
    /// were, for a copy of them to lay over.
    under: Option<Box<Window>>,
}

impl Window {
    fn bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * 4 + self.under.as_ref().map_or(0, |u| u.bytes())
    }
}

/// The windows the server streams, and where the last scene put them.
pub struct Windows {
    windows: HashMap<SurfaceId, Window>,
    places: HashMap<WindowId, Vec<Place>>,
    /// Where the scene puts other programs' layer surfaces, in the
    /// frame's order (`Frame.layers`).
    layers: Vec<LayerPlace>,
    serial: u64,
    /// A dragged window drawn ahead of its places, by this much.
    shift: Option<(WindowId, (f32, f32))>,
    /// Where the client puts windows' pixels, when it draws the windows:
    /// in place of the scene's places.
    local: Option<HashMap<WindowId, Vec<Place>>>,
    /// The pixels of windows that went, still placed here (fading out),
    /// each since it went.
    graves: HashMap<SurfaceId, (Window, Instant)>,
    /// Where a move's pixels wait between the two copies (a copy within
    /// one texture may not overlap itself); kept, grown when too small.
    scratch: Option<wgpu::Texture>,
    /// The bytes all textures may take while some window is hidden ([`BUDGET`]).
    budget: u64,
    /// The windows whose textures went over the budget, by their size:
    /// their pixels come again whole into a new texture of that size.
    evicted: HashMap<SurfaceId, (u32, u32)>,
    /// Those of them not told yet ([`Windows::dropped`]).
    dropped: Vec<SurfaceId>,
    /// The textures of the old size of windows that started at a new one,
    /// by the window's id: placed as [`old_size`] of it while it morphs.
    olds: HashMap<SurfaceId, Old>,
    /// The circle a new tab's screen opens in, cutting the pictures it
    /// cuts now, by surface ([`Windows::cut`]).
    masks: HashMap<SurfaceId, TabMask>,
}

/// A window's texture of its old size ([`Windows::olds`]).
struct Old {
    window: Window,
    /// Since when it waits, not placed yet, for a morph ([`HOLD`]).
    since: Option<Instant>,
    /// The client placed it: it goes once it does not.
    placed: bool,
}

impl Default for Windows {
    fn default() -> Self {
        Self::with_budget(BUDGET)
    }
}

impl Windows {
    /// No windows, the textures of hidden ones kept up to `budget` bytes
    /// ([`BUDGET`]).
    pub fn with_budget(budget: u64) -> Self {
        Self {
            windows: HashMap::new(),
            places: HashMap::new(),
            layers: Vec::new(),
            serial: 0,
            shift: None,
            local: None,
            graves: HashMap::new(),
            scratch: None,
            budget,
            evicted: HashMap::new(),
            dropped: Vec::new(),
            olds: HashMap::new(),
            masks: HashMap::new(),
        }
    }

    /// The windows whose textures went over the budget since last asked,
    /// each once: the server is to send each whole when it shows again
    /// (`surface::ToServer::Resend`).
    pub fn dropped(&mut self) -> Vec<SurfaceId> {
        std::mem::take(&mut self.dropped)
    }

    /// The textures within the budget: while they take more, the hidden
    /// window hidden longest lets its texture go; the shown keep theirs.
    fn keep(&mut self, now: Instant) {
        let places = self.places.values().chain(self.local.iter().flat_map(|l| l.values()));
        let placed: Vec<SurfaceId> = places.flatten().map(|p| p.surface).chain(self.layers.iter().map(|l| l.surface)).collect();
        for (id, w) in &mut self.windows {
            w.hidden = if placed.contains(id) { None } else { Some(w.hidden.unwrap_or(now)) };
        }
        let mut total: u64 = self.windows.values().map(Window::bytes).sum();
        while total > self.budget {
            // Shown again, a window gets a new whole frame, of its scene or of its pixels.
            let hidden = self.windows.iter().filter_map(|(id, w)| Some((*id, w.hidden?)));
            let Some(id) = hidden.min_by_key(|(_, at)| *at).map(|(id, _)| id) else { break };
            let Some(w) = self.windows.remove(&id) else { break };
            total -= w.bytes();
            tracing::debug!(?id, bytes = w.bytes(), scene = w.scene, budget = self.budget, "remote: a hidden window's texture let go over the budget");
            self.evicted.insert(id, w.under.as_ref().map_or(w.size, |u| u.size));
            self.dropped.push(id);
        }
    }

    /// A window (re)starts at `width` × `height`: transparent until its
    /// first commit.
    pub fn size(&mut self, device: &wgpu::Device, id: SurfaceId, width: u32, height: u32) {
        let (w, h) = (width.max(1), height.max(1));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("remote window"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        self.serial += 1;
        self.graves.remove(&id);
        self.evicted.remove(&id);
        let new = Window { texture, view, size: (w, h), serial: self.serial, drawn: false, copy: None, hidden: None, scene: false, under: None };
        // Its pixels of the old size stay for a morph; a window that has
        // not drawn the size it was at keeps the old texture it had.
        if let Some(old) = self.windows.insert(id, new).filter(|o| o.drawn && !o.scene && o.size != (w, h)) {
            self.olds.insert(id, Old { window: old, since: None, placed: false });
        }
    }

    /// Window `id` shows `texture`, drawn here from its scene, in place of
    /// its pixels, until it (re)starts at a size of pixels ([`Windows::size`]).
    /// Its serial changes: the screen draws it again.
    pub fn scene(&mut self, id: SurfaceId, texture: &wgpu::Texture) {
        let view = texture.create_view(&Default::default());
        self.serial += 1;
        self.graves.remove(&id);
        self.evicted.remove(&id);
        self.dropped.retain(|d| *d != id);
        let old = self.windows.remove(&id);
        let hidden = old.as_ref().and_then(|w| w.hidden);
        let under = old.and_then(|w| if w.scene { w.under } else { Some(Box::new(w)) });
        let size = (texture.width(), texture.height());
        self.windows.insert(id, Window { texture: texture.clone(), view, size, serial: self.serial, drawn: true, copy: None, hidden, scene: true, under });
    }

    /// Window `id` shows its pixels now: a commit of them came, and no
    /// scene took their place.
    #[cfg(test)]
    pub fn shows_pixels(&self, id: SurfaceId) -> bool {
        self.pixels_serial(id).is_some()
    }

    /// The serial of the pixels window `id` shows now, if it shows them.
    pub fn pixels_serial(&self, id: SurfaceId) -> Option<u64> {
        self.windows.get(&id).filter(|w| w.drawn && !w.scene).map(|w| w.serial)
    }

    /// The number of the copy of its pixels window `id` shows now, if it
    /// shows pixels of a copy.
    pub fn copy(&self, id: SurfaceId) -> Option<u64> {
        self.windows.get(&id).filter(|w| !w.scene).and_then(|w| w.copy)
    }

    /// Window `id` shows the texture of its scene now.
    pub fn shows_scene(&self, id: SurfaceId) -> bool {
        self.windows.get(&id).is_some_and(|w| w.scene)
    }

    /// A copy of the pixels of window `id`, drawn from its scene: the
    /// window with its pixels back under it, if the copy fits them. A copy
    /// that does not leaves the scene, and the server is asked for the
    /// window whole (`Resend`). Whether it is back.
    fn unscene(&mut self, id: SurfaceId, upload: &Upload) -> bool {
        let Some(window) = self.windows.get_mut(&id) else { return false };
        let fits = window.under.as_ref().is_some_and(|under| {
            let (w, h) = under.size;
            let moves = upload.moves.iter().all(|(r, from)| r.fits(w, h) && Rect::new(from.0, from.1, r.w, r.h).fits(w, h));
            moves && upload.rects.iter().all(|(r, px)| r.fits(w, h) && px.len() == r.w as usize * r.h as usize * 4)
        });
        let under = if fits { window.under.take() } else { None };
        let Some(mut under) = under else {
            let size = window.under.as_ref().map(|u| u.size);
            let (moves, rects) = (upload.moves.len(), upload.rects.len());
            tracing::warn!(?id, ?size, moves, rects, "remote: a copy of pixels that does not fit a window drawn from its scene, kept; asked again whole");
            self.dropped.push(id);
            return false;
        };
        under.hidden = window.hidden;
        tracing::info!(?id, size = ?under.size, "remote: a window drawn from its scene is pixels again");
        self.windows.insert(id, *under);
        true
    }

    /// A commit: its changed rectangles uploaded.
    pub fn commit(&mut self, queue: &wgpu::Queue, id: SurfaceId, rects: &[(Rect, Vec<u8>)]) {
        let Some(window) = self.windows.get_mut(&id) else { return };
        if window.scene {
            // A copy of pixels on its way as the scene took over (T35b).
            tracing::debug!(?id, "remote: pixels of a window drawn from its scene, skipped");
            return;
        }
        for (r, px) in rects {
            if r.w == 0 || r.h == 0 || !r.fits(window.size.0, window.size.1) || px.len() != r.w as usize * r.h as usize * 4 {
                tracing::warn!(?id, ?r, bytes = px.len(), "remote: pixels that do not fit the window, skipped");
                continue;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &window.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: r.x, y: r.y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                px,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(r.w * 4), rows_per_image: Some(r.h) },
                wgpu::Extent3d { width: r.w, height: r.h, depth_or_array_layers: 1 },
            );
        }
        self.serial += 1;
        window.serial = self.serial;
        window.drawn = true;
    }

    /// A commit as an [`Upload`]: its moves copied within the texture on
    /// the GPU, then its new pixels written. `serial` is the copy's number
    /// (`Committed`), counted with the app's scene frames ([`Windows::copy`]).
    pub fn update(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: SurfaceId, serial: u64, upload: &Upload) {
        // Pixels of a texture let go over the budget come again: a new texture for them.
        if let Some((w, h)) = self.evicted.get(&id).copied() {
            self.size(device, id, w, h);
        }
        if self.shows_scene(id) && !self.unscene(id, upload) {
            return;
        }
        let Some((w, h)) = self.windows.get(&id).map(|window| window.size) else { return };
        let moves: Vec<(Rect, (u32, u32))> = upload
            .moves
            .iter()
            .copied()
            .filter(|(rect, from)| {
                let fits = rect.w > 0 && rect.h > 0 && rect.fits(w, h) && Rect::new(from.0, from.1, rect.w, rect.h).fits(w, h);
                if !fits {
                    tracing::warn!(?id, ?rect, ?from, size = ?(w, h), "remote: a move outside the window, skipped");
                }
                fits
            })
            .collect();
        if !moves.is_empty() {
            let (mw, mh) = moves.iter().fold((1, 1), |(mw, mh), (r, _)| (r.w.max(mw), r.h.max(mh)));
            let scratch = self.scratch(device, mw, mh);
            let texture = &self.windows[&id].texture;
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("remote window move") });
            for (rect, from) in &moves {
                let at = |texture, x, y| wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                };
                let extent = wgpu::Extent3d { width: rect.w, height: rect.h, depth_or_array_layers: 1 };
                encoder.copy_texture_to_texture(at(texture, from.0, from.1), at(&scratch, 0, 0), extent);
                encoder.copy_texture_to_texture(at(&scratch, 0, 0), at(texture, rect.x, rect.y), extent);
            }
            // Before the pixels: a write goes ahead of the next submit, and
            // the moves must not carry the new pixels away.
            queue.submit([encoder.finish()]);
        }
        self.commit(queue, id, &upload.rects);
        if let Some(window) = self.windows.get_mut(&id) {
            window.copy = Some(serial);
        }
    }

    /// The scratch texture, at least `width` × `height`.
    fn scratch(&mut self, device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
        if let Some(t) = self.scratch.as_ref().filter(|t| t.width() >= width && t.height() >= height) {
            return t.clone();
        }
        let (width, height) = self.scratch.as_ref().map_or((width, height), |t| (t.width().max(width), t.height().max(height)));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("remote window move scratch"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.scratch = Some(texture.clone());
        texture
    }

    /// A window went: its pixels go, unless this side still places them
    /// (its frame fades out here).
    pub fn gone(&mut self, id: SurfaceId, now: Instant) {
        self.evicted.remove(&id);
        self.dropped.retain(|d| *d != id);
        self.olds.remove(&id);
        let Some(window) = self.windows.remove(&id) else { return };
        let placed = self.local.iter().flat_map(|l| l.values().flatten()).any(|p| p.surface == id);
        if placed {
            self.graves.insert(id, (window, now));
        }
    }

    /// Where the scene puts windows now.
    pub fn place(&mut self, places: &[Place]) {
        self.places.clear();
        for p in places {
            self.places.entry(p.window).or_default().push(*p);
        }
    }

    /// Where the scene puts other programs' layer surfaces now (a panel,
    /// Monitoring's widgets): each slot's bottom first (`Frame.layers`).
    pub fn place_layers(&mut self, layers: &[LayerPlace]) {
        self.layers = layers.to_vec();
    }

    /// The pictures a new tab's circle cuts now (logical points, as the
    /// places): the renderer cuts them on the GPU.
    pub fn cut(&mut self, masks: &[(SurfaceId, Cut)]) {
        let mask = |c: &Cut| TabMask { x: c.circle.x, y: c.circle.y, radius: c.circle.radius, inside: c.side == Side::Inside };
        self.masks = masks.iter().map(|(id, c)| (*id, mask(c))).collect();
    }

    /// Where the client puts windows' pixels (`None`: where the scene
    /// does); the pixels of windows that went and are no longer placed, or
    /// went too long ago, go.
    pub fn local(&mut self, places: Option<Vec<Place>>, now: Instant) {
        self.local = places.map(|places| {
            let mut by: HashMap<WindowId, Vec<Place>> = HashMap::new();
            for p in places {
                by.entry(p.window).or_default().push(p);
            }
            by
        });
        let local = &self.local;
        self.graves.retain(|id, (_, at)| {
            now.saturating_duration_since(*at) < GRAVE && local.iter().flat_map(|l| l.values().flatten()).any(|p| p.surface == *id)
        });
        // An old size's texture goes once the client does not place it, or,
        // never placed, once the hold is over.
        let placed: Vec<SurfaceId> = local.iter().flat_map(|l| l.values().flatten()).map(|p| p.surface).collect();
        self.olds.retain(|id, old| {
            if placed.contains(&old_size(*id)) {
                old.placed = true;
                return true;
            }
            let since = *old.since.get_or_insert(now);
            !old.placed && now.saturating_duration_since(since) < HOLD
        });
        for p in local.iter().flat_map(|l| l.values().flatten()) {
            if p.surface.0 & old_size(SurfaceId(0)).0 != 0 && !self.olds.keys().any(|id| old_size(*id) == p.surface) {
                tracing::debug!(window = ?p.window, surface = ?p.surface, "remote: an old size's texture placed that is no longer here, not drawn");
            }
        }
        self.keep(now);
    }

    /// Where windows' pixels go now: the client's places, or the scene's.
    fn placed(&self) -> &HashMap<WindowId, Vec<Place>> {
        self.local.as_ref().unwrap_or(&self.places)
    }

    /// Draw `window`'s pixels this far from where the scene places them
    /// (the pointer drags it ahead of the server's frame), or none.
    pub fn shift(&mut self, shift: Option<(WindowId, (f32, f32))>) {
        self.shift = shift;
    }

    /// The streams that are on screen, and those that are not (the server
    /// stops encoding a window nobody sees).
    /// Either side's places count: the client may not have posed a window
    /// the scene just brought yet.
    pub fn shown(&self) -> impl Iterator<Item = (SurfaceId, bool)> + '_ {
        let places = self.places.values().chain(self.local.iter().flat_map(|l| l.values()));
        let placed: Vec<SurfaceId> = places.flatten().map(|p| p.surface).chain(self.layers.iter().map(|l| l.surface)).collect();
        // Its old picture placed stands for the window: the server goes on sending it.
        self.windows.keys().chain(self.evicted.keys()).map(move |id| (*id, placed.contains(id) || placed.contains(&old_size(*id))))
    }

    /// Where the scene puts windows' pixels (logical points).
    pub fn rects(&self) -> Vec<nova_anim::RectF> {
        self.placed().values().flatten().map(|p| p.rect).collect()
    }

    /// The windows whose pixels are here: a commit came since their
    /// texture (re)started.
    pub fn have(&self) -> Vec<SurfaceId> {
        let olds = self.olds.keys().map(|id| old_size(*id));
        self.windows.iter().filter(|(_, w)| w.drawn).map(|(id, _)| *id).chain(olds).collect()
    }

    /// Every window the scene places has had its pixels.
    pub fn all_drawn(&self) -> bool {
        let mut surfaces = self.placed().values().flatten().map(|p| p.surface).chain(self.layers.iter().map(|l| l.surface));
        surfaces.all(|id| self.pixels(id).is_some_and(|w| w.drawn))
    }

    /// No connection: nothing streams any more.
    pub fn clear(&mut self) {
        self.windows.clear();
        self.places.clear();
        self.layers.clear();
        self.shift = None;
        self.local = None;
        self.graves.clear();
        self.evicted.clear();
        self.dropped.clear();
        self.olds.clear();
        self.masks.clear();
    }

    /// A window's pixels, or those it left as it went.
    fn pixels(&self, id: SurfaceId) -> Option<&Window> {
        let old = || self.olds.iter().find(|(w, _)| old_size(**w) == id).map(|(_, o)| &o.window);
        self.windows.get(&id).or_else(|| self.graves.get(&id).map(|(w, _)| w)).or_else(old)
    }
}

impl Surfaces for Windows {
    fn window(&self, window: WindowId) -> Vec<Surface<'_>> {
        let Some(places) = self.placed().get(&window) else { return Vec::new() };
        let (dx, dy) = self.shift.filter(|(w, _)| *w == window).map_or((0.0, 0.0), |(_, by)| by);
        places
            .iter()
            .filter_map(|place| {
                let w = self.pixels(place.surface)?;
                let mask = self.masks.get(&place.surface).map(|m| TabMask { x: m.x + dx, y: m.y + dy, ..*m });
                Some(Surface {
                    view: &w.view,
                    rect: nova_anim::RectF::new(place.rect.x + dx, place.rect.y + dy, place.rect.w, place.rect.h),
                    radius: place.radius,
                    alpha: place.alpha,
                    opaque: false,
                    serial: w.serial,
                    mask,
                })
            })
            .collect()
    }

    fn layers(&self, slot: LayerSlot) -> Vec<Surface<'_>> {
        self.layers
            .iter()
            .filter(|l| l.slot == slot)
            .filter_map(|l| {
                let w = self.windows.get(&l.surface).filter(|w| w.drawn)?;
                Some(Surface { view: &w.view, rect: l.rect, radius: 0.0, alpha: 1.0, opaque: false, serial: w.serial, mask: None })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    //! Scrolling a window of another program (T4): a `Moved` is copied
    //! within the texture on the GPU, only new tiles' pixels go up, and the
    //! texture read back is the canvas, bit for bit.

    use super::*;
    use nova_remote_protocol::surface::Encoding;
    use nova_remote_tiles::{Config, Encoder, Frame};
    use nova_render_wgpu::offscreen;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    const ID: SurfaceId = SurfaceId(7);

    /// Pixels that differ at every place and with `seed`: a copy from the
    /// wrong place, or one that overlaps itself, shows.
    fn pattern(w: u32, h: u32, seed: u32) -> Vec<u8> {
        (0..h)
            .flat_map(|y| {
                (0..w).flat_map(move |x| {
                    let v = (x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b) ^ seed.wrapping_mul(0xc2b2_ae35)).wrapping_mul(0x27d4_eb2d);
                    (v ^ (v >> 15)).to_le_bytes()
                })
            })
            .collect()
    }

    fn pixels(rect: Rect, seed: u32) -> Tile {
        Tile::Pixels { rect, encoding: Encoding::Raw, data: pattern(rect.w, rect.h, seed) }
    }

    fn moved(rect: Rect, from: (u32, u32)) -> Tile {
        Tile::Moved { rect, from }
    }

    /// A window's first commit, whole.
    fn first(w: u32, h: u32) -> Canvas {
        let mut canvas = Canvas::new(w, h);
        canvas.apply(&pixels(Rect::new(0, 0, w, h), 1)).unwrap();
        canvas
    }

    /// A GPU and a window on it whose texture holds `canvas` through the
    /// path that works today. `None` with no adapter at all, not even a
    /// software one (the macOS sandbox of an agent hides Metal).
    fn gpu(canvas: &Canvas) -> Option<(wgpu::Device, wgpu::Queue, Windows)> {
        let (device, queue) = offscreen::for_test()?;
        let (w, h) = (canvas.width, canvas.height);
        let mut windows = Windows::default();
        windows.size(&device, ID, w, h);
        windows.commit(&queue, ID, &[(Rect::new(0, 0, w, h), canvas.pixels.clone())]);
        assert!(texture(&device, &queue, &windows) == canvas.pixels, "the harness: a whole first commit reads back as the canvas");
        Some((device, queue, windows))
    }

    fn window(w: u32, h: u32) -> Option<(wgpu::Device, wgpu::Queue, Windows, Canvas)> {
        let canvas = first(w, h);
        let (device, queue, windows) = gpu(&canvas)?;
        Some((device, queue, windows, canvas))
    }

    /// The texture's twin on the CPU: `before` with the upload's moves,
    /// then its pixels.
    fn twin(before: &Canvas, upload: &Upload) -> Canvas {
        let mut twin = before.clone();
        for (rect, from) in &upload.moves {
            twin.apply(&Tile::Moved { rect: *rect, from: *from }).unwrap_or_else(|e| panic!("the upload's move does not fit: {e}"));
        }
        for (r, px) in &upload.rects {
            twin.apply(&Tile::Pixels { rect: *r, encoding: Encoding::Raw, data: px.clone() }).unwrap_or_else(|e| panic!("the upload's pixels do not fit: {e}"));
        }
        twin
    }

    fn texture(device: &wgpu::Device, queue: &wgpu::Queue, windows: &Windows) -> Vec<u8> {
        offscreen::read(device, queue, &windows.windows[&ID].texture)
    }

    /// One commit as the connection has it: the tiles applied to the
    /// canvas and noted, then what goes to the GPU.
    fn commit(canvas: &mut Canvas, tiles: &[Tile]) -> Upload {
        let mut pending = Pending::default();
        for tile in tiles {
            canvas.apply(tile).unwrap();
            pending.note(tile);
        }
        pending.take(canvas)
    }

    /// The first place where `got` differs from `want`, as (x, y).
    fn first_difference(got: &[u8], want: &[u8], width: u32) -> Option<(usize, usize)> {
        if got.len() != want.len() {
            return Some((usize::MAX, usize::MAX));
        }
        let i = got.chunks(4).zip(want.chunks(4)).position(|(a, b)| a != b)?;
        Some((i % width as usize, i / width as usize))
    }

    /// Each step a commit: the upload must bring the texture to the
    /// canvas, on the CPU twin always and on the GPU when there is one.
    fn replay(steps: &[(&str, Vec<Tile>)], w: u32, h: u32) {
        let mut canvas = first(w, h);
        let mut gpu = gpu(&canvas);
        for (n, (name, tiles)) in steps.iter().enumerate() {
            let before = canvas.clone();
            let upload = commit(&mut canvas, tiles);
            let cpu = twin(&before, &upload);
            assert!(
                cpu.pixels == canvas.pixels,
                "after «{name}» the upload does not bring the texture to the canvas, first at {:?}; upload: {} moves, {} rects",
                first_difference(&cpu.pixels, &canvas.pixels, w),
                upload.moves.len(),
                upload.rects.len()
            );
            if let Some((device, queue, windows)) = gpu.as_mut() {
                windows.update(device, queue, ID, n as u64 + 2, &upload);
                let got = texture(device, queue, windows);
                assert!(
                    got == canvas.pixels,
                    "after «{name}» the texture differs from the canvas, first at {:?}",
                    first_difference(&got, &canvas.pixels, w)
                );
            }
        }
    }

    #[test]
    fn moved_copies_on_the_gpu_and_matches_the_canvas() {
        let (w, h) = (300, 200);
        replay(
            &[
                ("up 40 rows", vec![moved(Rect::new(0, 0, w, h - 40), (0, 40)), pixels(Rect::new(0, h - 40, w, 40), 2)]),
                ("down 24 rows", vec![moved(Rect::new(0, 24, w, h - 24), (0, 0)), pixels(Rect::new(0, 0, w, 24), 3)]),
                ("one pane up 20", vec![moved(Rect::new(50, 10, 100, 150), (50, 30)), pixels(Rect::new(50, 160, 100, 20), 4)]),
                // A tile before the move that carries it: the move takes
                // the new pixels along.
                (
                    "pixels, then a move over them",
                    vec![pixels(Rect::new(0, 100, w, 16), 5), moved(Rect::new(0, 0, w, h - 8), (0, 8)), pixels(Rect::new(0, h - 8, w, 8), 6)],
                ),
                (
                    "two moves in one commit",
                    vec![
                        moved(Rect::new(0, 0, w, h - 10), (0, 10)),
                        moved(Rect::new(0, 0, w, h - 30), (0, 20)),
                        pixels(Rect::new(0, h - 30, w, 30), 7),
                    ],
                ),
            ],
            w,
            h,
        );
    }

    #[test]
    fn moved_sideways() {
        let (w, h) = (257, 130);
        replay(
            &[
                ("left 33", vec![moved(Rect::new(0, 0, w - 33, h), (33, 0)), pixels(Rect::new(w - 33, 0, 33, h), 2)]),
                ("right 50", vec![moved(Rect::new(50, 0, w - 50, h), (0, 0)), pixels(Rect::new(0, 0, 50, h), 3)]),
                (
                    "down and right",
                    vec![moved(Rect::new(10, 7, w - 10, h - 7), (0, 0)), pixels(Rect::new(0, 0, w, 7), 4), pixels(Rect::new(0, 7, 10, h - 7), 5)],
                ),
                (
                    "up and left",
                    vec![moved(Rect::new(0, 0, w - 3, h - 5), (3, 5)), pixels(Rect::new(0, h - 5, w, 5), 6), pixels(Rect::new(w - 3, 0, 3, h - 5), 7)],
                ),
            ],
            w,
            h,
        );
    }

    /// A program's window: `line` is the row of its content at the top, so
    /// scrolling by `n` rows is `line + n`. Rows differ from each other
    /// (text does), cells of 16 pixels repeat a colour (zstd has work).
    fn content(w: u32, h: u32, line: u32) -> Vec<u8> {
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            let n = y + line;
            for x in 0..w {
                let v = ((x / 16).wrapping_mul(0x9e37_79b9) ^ n.wrapping_mul(0x85eb_ca6b)).wrapping_mul(0x27d4_eb2d);
                px.extend_from_slice(&[v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]);
            }
        }
        px
    }

    fn encode(enc: &mut Encoder, w: u32, h: u32, line: u32) -> Vec<Tile> {
        let px = content(w, h, line);
        let frame = Frame::new(w, h, w as usize * 4, false, &px).unwrap();
        let commit = enc.encode(&frame, &[Rect::new(0, 0, w, h)]).unwrap();
        commit.updates(ID, 1).into_iter().flat_map(|u| u.tiles).collect()
    }

    fn covers(rects: &[Rect], tile: Rect) -> bool {
        (tile.y..tile.y + tile.h).all(|y| {
            (tile.x..tile.x + tile.w).all(|x| rects.iter().any(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y)))
        })
    }

    #[test]
    fn moved_uploads_only_new_tiles() {
        let (w, h) = (2560, 1440);
        let mut enc = Encoder::new(Config::default());
        let mut canvas = Canvas::new(w, h);
        commit(&mut canvas, &encode(&mut enc, w, h, 0));
        let before = canvas.clone();

        // 40 rows of scrolling: the program redraws the whole window.
        let tiles = encode(&mut enc, w, h, 40);
        let moves: Vec<(Rect, (u32, u32))> = tiles.iter().filter_map(|t| if let Tile::Moved { rect, from } = t { Some((*rect, *from)) } else { None }).collect();
        assert_eq!(moves.len(), 1, "the encoder sends the scroll as one move: {moves:?}");
        let new: Vec<Rect> = tiles.iter().filter(|t| !matches!(t, Tile::Moved { .. })).map(Tile::rect).collect();
        let new_area: u64 = new.iter().map(Rect::area).sum();
        assert!(new_area > 0 && new_area * 4 < moves[0].0.area(), "the new tiles are a strip: {new_area} px");

        let upload = commit(&mut canvas, &tiles);
        let bytes: u64 = upload.rects.iter().map(|(_, px)| px.len() as u64).sum();
        eprintln!("scroll by 40 rows of {w}x{h}: {bytes} bytes up; new tiles {} bytes; the moved rectangle {} bytes", new_area * 4, moves[0].0.area() * 4);

        assert_eq!(upload.moves, moves, "the move goes to the GPU as a copy");
        let up: Vec<Rect> = upload.rects.iter().map(|(r, _)| *r).collect();
        for tile in &new {
            assert!(covers(&up, *tile), "the new tile {tile:?} is not uploaded: {up:?}");
        }
        assert!(bytes <= new_area * 4, "{bytes} bytes up, more than the new tiles' {} bytes", new_area * 4);
        for (r, px) in &upload.rects {
            assert_eq!(px.len() as u64, r.area() * 4, "{r:?}: its pixels, rows packed");
        }

        let twin = twin(&before, &upload);
        assert!(twin.pixels == canvas.pixels, "the upload does not bring the texture to the canvas, first at {:?}", first_difference(&twin.pixels, &canvas.pixels, w));
    }

    #[test]
    fn a_move_alone_redraws_the_window() {
        let Some((device, queue, mut windows, mut canvas)) = window(128, 96) else { return };
        let serial = windows.windows[&ID].serial;
        let upload = commit(&mut canvas, &[moved(Rect::new(0, 0, 128, 90), (0, 6)), moved(Rect::new(0, 6, 128, 90), (0, 0))]);
        windows.update(&device, &queue, ID, 2, &upload);
        assert!(windows.windows[&ID].serial > serial, "the renderer must draw the window again after a move");
        assert!(texture(&device, &queue, &windows) == canvas.pixels);
    }

    // T29: the textures of windows not shown (minimized, on another
    // desktop) are kept for when they show again, a minimized one flying
    // back out of the Dock with its last pixels, within one ceiling.

    #[test]
    fn minimized_texture_kept_within_budget() {
        let (w4k, h4k) = (3840u64, 2160u64);
        assert!(BUDGET >= w4k * h4k * 4, "a minimized 4K window keeps its pixels: {BUDGET} bytes");
        const { assert!(BUDGET <= 1 << 30, "the hidden windows' textures stay within a GiB") };
        let Some((device, queue)) = offscreen::for_test() else {
            return;
        };
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        // Each window 100 × 100: 40 000 bytes.
        let open = |windows: &mut Windows, id: u64| {
            windows.size(&device, SurfaceId(id), 100, 100);
            windows.commit(&queue, SurfaceId(id), &[(Rect::new(0, 0, 100, 100), pattern(100, 100, id as u32))]);
        };
        let placed = |ids: &[u64]| -> Vec<Place> {
            ids.iter()
                .map(|&id| Place { window: WindowId(id), surface: SurfaceId(id), rect: nova_anim::RectF::new(0.0, 0.0, 100.0, 100.0), radius: 0.0, alpha: 1.0 })
                .collect()
        };
        let kept = |windows: &Windows| -> Vec<u64> {
            let mut ids: Vec<u64> = windows.windows.keys().map(|id| id.0).collect();
            ids.sort_unstable();
            ids
        };

        // Room for three and a bit.
        let mut windows = Windows::with_budget(130_000);
        for id in 1..=3 {
            open(&mut windows, id);
        }
        windows.local(Some(placed(&[1, 2, 3])), at(0));
        // Window 1 minimized, then 2: no longer placed, kept (120 000 bytes in all).
        windows.local(Some(placed(&[2, 3])), at(1));
        windows.local(Some(placed(&[3])), at(2));
        assert_eq!(kept(&windows), [1, 2, 3], "hidden, within the budget: kept");
        assert_eq!(windows.dropped(), [], "nothing went");
        // Window 4 opens: 160 000 bytes, over. The one hidden longest goes.
        open(&mut windows, 4);
        windows.local(Some(placed(&[3, 4])), at(3));
        assert_eq!(kept(&windows), [2, 3, 4], "window 1, hidden longest, let go; window 2 kept");
        assert_eq!(windows.dropped(), [SurfaceId(1)], "the server is to send window 1 whole when it shows again");
        assert_eq!(windows.dropped(), [], "told once");
        // Window 2 restored: it flies out with the pixels it kept.
        windows.local(Some(placed(&[2, 3, 4])), at(4));
        assert_eq!(windows.window(WindowId(2)).len(), 1, "a kept texture is drawn at once");
        // Window 1 restored: its pixels are asked for again, not left out.
        windows.local(Some(placed(&[1, 2, 3, 4])), at(5));
        assert!(windows.window(WindowId(1)).is_empty(), "no pixels until they come again");
        let shown: Vec<(SurfaceId, bool)> = windows.shown().collect();
        assert!(shown.contains(&(SurfaceId(1), true)), "the server hears it is shown again (Visible): {shown:?}");

        // The windows shown keep their pixels whatever the budget: only hidden ones go.
        let mut tight = Windows::with_budget(50_000);
        for id in 1..=3 {
            open(&mut tight, id);
        }
        tight.local(Some(placed(&[1, 2, 3])), at(0));
        assert_eq!(kept(&tight), [1, 2, 3], "all shown: none goes, over the budget or not");
        tight.local(Some(placed(&[2, 3])), at(1));
        assert_eq!(kept(&tight), [2, 3], "the hidden one goes; the shown stay");
        assert_eq!(tight.dropped(), [SurfaceId(1)]);

        // A window that went (Gone) is no texture kept: it counts for nothing.
        let mut gone = Windows::with_budget(90_000);
        for id in 1..=2 {
            open(&mut gone, id);
        }
        gone.local(Some(placed(&[1, 2])), at(0));
        gone.local(Some(placed(&[])), at(1));
        gone.gone(SurfaceId(2), at(2));
        open(&mut gone, 3);
        gone.local(Some(placed(&[3])), at(2));
        assert_eq!(kept(&gone), [1, 3], "window 1, hidden, kept: window 2's texture went with it");
        assert_eq!(gone.dropped(), []);
    }

    /// Log lines written while `f` runs.
    fn logged(f: impl FnOnce()) -> String {
        #[derive(Clone)]
        struct Lines(Arc<Mutex<Vec<u8>>>);
        impl Write for Lines {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines = Lines(Arc::default());
        let out = lines.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_max_level(tracing::Level::DEBUG).with_writer(move || out.clone()).finish();
        tracing::subscriber::with_default(subscriber, f);
        let bytes = lines.0.lock().unwrap().clone();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn a_move_outside_the_texture_is_refused_and_logged() {
        let Some((device, queue, mut windows, canvas)) = window(64, 64) else { return };
        // A broken or hostile server: what the canvas refuses never comes
        // here, but the texture must not trust the connection either (wgpu
        // panics on a copy out of bounds).
        let bad = Upload {
            moves: vec![(Rect::new(0, 0, 64, 64), (10, 0)), (Rect::new(32, 32, 64, 64), (0, 0)), (Rect::new(u32::MAX, 0, 2, 2), (0, 0))],
            rects: Vec::new(),
        };
        let log = logged(|| windows.update(&device, &queue, ID, 2, &bad));
        assert!(texture(&device, &queue, &windows) == canvas.pixels, "a refused move changes nothing");
        assert!(log.contains("WARN"), "a refused move is a warning in the log, got: {log:?}");

        // Nor does a move for a window that is not there (it went while
        // its commit was on the way).
        windows.update(&device, &queue, SurfaceId(99), 2, &Upload { moves: vec![(Rect::new(0, 0, 8, 8), (0, 1))], rects: Vec::new() });
        assert!(texture(&device, &queue, &windows) == canvas.pixels);
    }

    mod t37c {
        //! T37c: a window drawn from its scene comes back to
        //! its pixels by a whole copy without `Size`, and the textures of
        //! hidden scene windows go within the one ceiling as pixel ones do.

        use super::*;

        /// The window's pixels: 200 × 120; its scene's texture another
        /// size (a scale that does not round to the buffer), so that the
        /// size the pixels come back at is the pixels', not the scene's.
        const PX: (u32, u32) = (200, 120);
        const SCENE: (u32, u32) = (160, 100);
        const BLUE: [u8; 4] = [255, 0, 0, 255];
        const RED: [u8; 4] = [0, 0, 255, 255];
        const GREEN: [u8; 4] = [0, 200, 0, 255];

        /// A texture as a scene's target is: drawn into, read by the screen.
        fn scene_texture(device: &wgpu::Device, queue: &wgpu::Queue, (w, h): (u32, u32), bgra: [u8; 4]) -> wgpu::Texture {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("test scene"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &bgra.repeat((w * h) as usize),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            texture
        }

        fn place(id: u64) -> Place {
            Place { window: WindowId(id), surface: SurfaceId(id), rect: nova_anim::RectF::new(0.0, 0.0, 100.0, 60.0), radius: 0.0, alpha: 1.0 }
        }

        /// What the screen draws for window `id`: its one surface's pixels
        /// (BGRA), their size and serial; `None` when nothing is drawn.
        fn drawn(device: &wgpu::Device, queue: &wgpu::Queue, windows: &Windows, id: u64) -> Option<(Vec<u8>, (u32, u32), u64)> {
            let surfaces = windows.window(WindowId(id));
            assert!(surfaces.len() <= 1, "window {id} is one surface: {} drawn", surfaces.len());
            let s = surfaces.first()?;
            let texture = s.view.texture();
            Some((offscreen::read(device, queue, texture), (texture.width(), texture.height()), s.serial))
        }

        /// A window that came by its pixels (blue) and then by its scene (red).
        fn scene_window(device: &wgpu::Device, queue: &wgpu::Queue) -> Windows {
            let mut windows = Windows::default();
            windows.place(&[place(ID.0)]);
            windows.size(device, ID, PX.0, PX.1);
            windows.commit(queue, ID, &[(Rect::new(0, 0, PX.0, PX.1), BLUE.repeat((PX.0 * PX.1) as usize))]);
            windows.scene(ID, &scene_texture(device, queue, SCENE, RED));
            let (px, size, _) = drawn(device, queue, &windows, ID.0).expect("the harness: the scene is drawn");
            assert!(size == SCENE && px.chunks(4).all(|p| p == RED), "the harness: the window shows its scene");
            assert!(!windows.shows_pixels(ID), "the harness: drawn from its scene");
            windows
        }

        /// Acceptance T37c (1): the daemon refused the scene, or the app
        /// closed it, at the same size: no `Size` comes, only a whole copy
        /// of the pixels. It is shown at the size the pixels had, every
        /// point of it, and the commits after it go on as a window's do.
        #[test]
        fn a_whole_copy_brings_a_scene_window_back_to_its_pixels() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let mut windows = scene_window(&device, &queue);
            let (_, _, before) = drawn(&device, &queue, &windows, ID.0).unwrap();

            let copy = Upload { moves: Vec::new(), rects: vec![(Rect::new(0, 0, PX.0, PX.1), GREEN.repeat((PX.0 * PX.1) as usize))] };
            windows.update(&device, &queue, ID, 2, &copy);
            assert!(windows.shows_pixels(ID), "a copy of pixels for a window drawn from its scene: it shows its pixels again");
            let Some((px, size, serial)) = drawn(&device, &queue, &windows, ID.0) else { panic!("the window is drawn") };
            assert_eq!(size, PX, "a texture of the size the pixels had, not the scene's");
            assert!(px.chunks(4).all(|p| p == GREEN), "every point of it the copy's: the copy is shown whole");
            assert_ne!(serial, before, "the screen draws it again");
            assert!(windows.have().contains(&ID), "its pixels are here");

            // The next commit lays over the copy as a window's commits do.
            let tile = Rect::new(10, 10, 20, 20);
            let dot = pattern(tile.w, tile.h, 3);
            windows.update(&device, &queue, ID, 3, &Upload { moves: Vec::new(), rects: vec![(tile, dot.clone())] });
            let (px, _, _) = drawn(&device, &queue, &windows, ID.0).unwrap();
            let mut want = GREEN.repeat((PX.0 * PX.1) as usize);
            for y in 0..tile.h {
                let at = (((tile.y + y) * PX.0 + tile.x) * 4) as usize;
                let row = (y * tile.w * 4) as usize;
                want[at..at + (tile.w * 4) as usize].copy_from_slice(&dot[row..row + (tile.w * 4) as usize]);
            }
            assert!(px == want, "the commit after the copy changes its tile alone, first difference at {:?}", first_difference(&px, &want, PX.0));
        }

        /// Acceptance T37c (1), the way wrong: a copy that does not fit the
        /// pixels' size lays nothing; the window keeps its scene, never
        /// transparent, and the refusal is a warning in the log.
        #[test]
        fn a_copy_that_does_not_fit_leaves_the_scene_and_is_logged() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let mut windows = scene_window(&device, &queue);
            let bad = Upload { moves: Vec::new(), rects: vec![(Rect::new(0, 0, PX.0 + 40, PX.1 + 40), GREEN.repeat(((PX.0 + 40) * (PX.1 + 40)) as usize))] };
            let log = logged(|| windows.update(&device, &queue, ID, 2, &bad));
            let Some((px, _, _)) = drawn(&device, &queue, &windows, ID.0) else { panic!("the window is still drawn") };
            assert!(px.chunks(4).all(|p| p[3] == 255), "no point of the window is transparent");
            assert!(px.chunks(4).all(|p| p == RED), "nothing of the copy laid: the scene stays");
            assert!(log.contains("WARN"), "a copy refused is a warning in the log, got: {log:?}");
        }

        /// Acceptance T37c (2): the textures of hidden windows drawn from
        /// their scenes count in the one ceiling and go as hidden pixel
        /// windows' do, those hidden longest first whatever they are
        /// drawn from; shown ones never go. The server is told, to send it
        /// whole when it shows again; until a new frame, nothing is drawn.
        #[test]
        fn hidden_scene_windows_go_within_the_budget_hidden_longest_first() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let t0 = Instant::now();
            let at = |s: u64| t0 + Duration::from_secs(s);
            // Each window 100 × 100: 40 000 bytes.
            let scene = |windows: &mut Windows, id: u64| windows.scene(SurfaceId(id), &scene_texture(&device, &queue, (100, 100), RED));
            let pixels = |windows: &mut Windows, id: u64| {
                windows.size(&device, SurfaceId(id), 100, 100);
                windows.commit(&queue, SurfaceId(id), &[(Rect::new(0, 0, 100, 100), BLUE.repeat(100 * 100))]);
            };
            let placed = |ids: &[u64]| -> Vec<Place> { ids.iter().map(|&id| place(id)).collect() };
            let kept = |windows: &Windows| -> Vec<u64> {
                let mut ids: Vec<u64> = windows.windows.keys().map(|id| id.0).collect();
                ids.sort_unstable();
                ids
            };
            let bytes = |windows: &Windows| -> u64 { windows.windows.values().map(Window::bytes).sum() };

            // Scene windows 1, 3 and 4, pixel window 2: room for four and a bit.
            let mut windows = Windows::with_budget(170_000);
            scene(&mut windows, 1);
            pixels(&mut windows, 2);
            scene(&mut windows, 3);
            scene(&mut windows, 4);
            windows.local(Some(placed(&[1, 2, 3, 4])), at(0));
            // 1 hidden first, then 2, then 3: within the budget, all kept.
            windows.local(Some(placed(&[2, 3, 4])), at(1));
            windows.local(Some(placed(&[3, 4])), at(2));
            windows.local(Some(placed(&[4])), at(3));
            assert_eq!(kept(&windows), [1, 2, 3, 4], "hidden, within the budget: kept");
            assert_eq!(windows.dropped(), [], "nothing went");
            // Window 5 opens: 200 000 bytes, over. The one hidden longest goes, a scene window or not.
            pixels(&mut windows, 5);
            windows.local(Some(placed(&[4, 5])), at(4));
            assert_eq!(kept(&windows), [2, 3, 4, 5], "scene window 1, hidden longest, let go before pixel window 2");
            assert!(bytes(&windows) <= 170_000, "within the budget: {} bytes", bytes(&windows));
            assert_eq!(windows.dropped(), [SurfaceId(1)], "the server is to send window 1 whole when it shows again");

            // Window 1 shows again: nothing drawn until its new frame, and the server hears it is shown.
            windows.local(Some(placed(&[1, 4, 5])), at(5));
            assert!(windows.window(WindowId(1)).is_empty(), "no texture until a new frame");
            let shown: Vec<(SurfaceId, bool)> = windows.shown().collect();
            assert!(shown.contains(&(SurfaceId(1), true)), "the server hears it is shown again (Visible): {shown:?}");
            scene(&mut windows, 1);
            let Some((px, _, _)) = drawn(&device, &queue, &windows, 1) else { panic!("its new frame is drawn") };
            assert!(px.chunks(4).all(|p| p == RED));
            assert_eq!(windows.dropped(), [], "told once");

            // Only scene windows, all hidden, over the budget: the budget holds.
            let mut all = Windows::with_budget(90_000);
            for id in 1..=3 {
                scene(&mut all, id);
            }
            all.local(Some(placed(&[1, 2, 3])), at(0));
            assert_eq!(kept(&all), [1, 2, 3], "shown scene windows never go, over the budget or not");
            all.local(Some(placed(&[2, 3])), at(1));
            all.local(Some(placed(&[3])), at(2));
            all.local(Some(placed(&[])), at(3));
            assert!(bytes(&all) <= 90_000, "all hidden: the textures within the budget, {} bytes", bytes(&all));
            assert_eq!(kept(&all), [2, 3], "window 1, hidden longest, let go; 2 and 3 fit");
            assert_eq!(all.dropped(), [SurfaceId(1)]);
        }
    }

    mod t52 {
        //! T52: a window NovaOS gives another size morphs on
        //! the Mac as in NovaOS, its picture of the old size stretched to
        //! its frame and the new one fading in over it. The app keeps the
        //! texture of the old size when the window starts at a new one,
        //! under its own id ([`old_size`]), for the client to place as the
        //! old picture; it lets it go once nothing places it.

        use super::*;
        use nova_remote_client::local::windows::old_size;

        const OLD: (u32, u32) = (200, 120);
        const NEW: (u32, u32) = (320, 200);
        const BLUE: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 200, 0, 255];
        const WIN: WindowId = WindowId(7);

        fn place(surface: SurfaceId, alpha: f32) -> Place {
            Place { window: WIN, surface, rect: nova_anim::RectF::new(0.0, 0.0, 100.0, 60.0), radius: 0.0, alpha }
        }

        fn paint(windows: &mut Windows, queue: &wgpu::Queue, (w, h): (u32, u32), bgra: [u8; 4]) {
            windows.commit(queue, ID, &[(Rect::new(0, 0, w, h), bgra.repeat((w * h) as usize))]);
        }

        /// What the screen draws for the window, bottom first: each
        /// texture's size, whether every point of it is `bgra`, how opaque.
        fn drawn(device: &wgpu::Device, queue: &wgpu::Queue, windows: &Windows) -> Vec<((u32, u32), [u8; 4], f32)> {
            windows
                .window(WIN)
                .iter()
                .map(|s| {
                    let texture = s.view.texture();
                    let px = offscreen::read(device, queue, texture);
                    let first: [u8; 4] = px[..4].try_into().unwrap();
                    assert!(px.chunks(4).all(|p| p == first), "a texture of one colour: every point of it");
                    ((texture.width(), texture.height()), first, s.alpha)
                })
                .collect()
        }

        #[test]
        fn old_size_texture_kept_for_morph() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            let mut windows = Windows::default();
            windows.local(Some(vec![place(ID, 1.0)]), at(0));
            windows.size(&device, ID, OLD.0, OLD.1);
            paint(&mut windows, &queue, OLD, BLUE);
            windows.local(Some(vec![place(ID, 1.0)]), at(0));
            assert!(!windows.have().contains(&old_size(ID)), "at one size, nothing kept apart");

            // Maximized: the app starts at its new size; its pixels of the old one stay.
            windows.size(&device, ID, NEW.0, NEW.1);
            let have = windows.have();
            assert!(have.contains(&old_size(ID)), "its pixels of the old size are kept for the morph: {have:?}");
            assert!(!have.contains(&ID), "its new size not drawn yet: {have:?}");
            windows.local(Some(vec![place(old_size(ID), 1.0)]), at(16));
            assert_eq!(drawn(&device, &queue, &windows), [(OLD, BLUE, 1.0)], "the old picture, of the old size, where the client puts it");
            let shown: Vec<(SurfaceId, bool)> = windows.shown().collect();
            assert!(shown.contains(&(ID, true)), "the server keeps sending the window while its old picture stands for it: {shown:?}");
            assert!(shown.iter().all(|(id, _)| *id != old_size(ID)), "the old texture is no stream of the server's: {shown:?}");

            // Its app drew the new size: the new fades in over the old.
            paint(&mut windows, &queue, NEW, GREEN);
            let have = windows.have();
            assert!(have.contains(&ID) && have.contains(&old_size(ID)), "both here: {have:?}");
            windows.local(Some(vec![place(old_size(ID), 1.0), place(ID, 0.5)]), at(100));
            assert_eq!(drawn(&device, &queue, &windows), [(OLD, BLUE, 1.0), (NEW, GREEN, 0.5)], "old under, new half in over it");

            // The morph ended: the window is itself again and the old texture goes.
            windows.local(Some(vec![place(ID, 1.0)]), at(400));
            assert!(!windows.have().contains(&old_size(ID)), "let go once nothing places it");
            assert_eq!(drawn(&device, &queue, &windows), [(NEW, GREEN, 1.0)]);
            let mut none = Vec::new();
            let log = logged(|| {
                windows.local(Some(vec![place(old_size(ID), 1.0)]), at(416));
                none = drawn(&device, &queue, &windows);
            });
            assert!(none.is_empty(), "an old picture let go is drawn no more");
            assert!(!log.is_empty(), "an old picture asked for and not here is in the log");
            assert_eq!(windows.dropped(), [], "and the server is asked for nothing");
        }

        /// T52b: how long after a window starts at a new size
        /// its old texture stays though nothing places it yet, and when it
        /// must be gone. The scene that starts the morph may come a frame
        /// after the new size (a fast app answers first): ~200 ms.
        const HELD: u64 = 150;
        const PAST: u64 = 250;

        #[test]
        fn a_new_size_nobody_morphs_lets_go_after_the_hold() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            // Resized by its edge on the Mac: the client places the window itself only.
            let mut windows = Windows::default();
            windows.size(&device, ID, OLD.0, OLD.1);
            paint(&mut windows, &queue, OLD, BLUE);
            windows.local(Some(vec![place(ID, 1.0)]), at(0));
            windows.size(&device, ID, NEW.0, NEW.1);
            windows.local(Some(vec![place(ID, 1.0)]), at(16));
            assert!(windows.have().contains(&old_size(ID)), "not placed yet: kept a frame, a morph may still start");
            windows.local(Some(vec![place(ID, 1.0)]), at(16 + HELD));
            assert!(windows.have().contains(&old_size(ID)), "not placed: still kept within the hold");
            windows.local(Some(vec![place(ID, 1.0)]), at(16 + PAST));
            assert!(!windows.have().contains(&old_size(ID)), "never placed: let go once the hold is over");
            windows.local(Some(vec![place(old_size(ID), 1.0)]), at(16 + PAST + 16));
            assert!(drawn(&device, &queue, &windows).is_empty(), "an old picture let go after the hold is drawn no more");
            // A window that never drew has no picture of its old size to keep.
            let mut fresh = Windows::default();
            fresh.size(&device, ID, OLD.0, OLD.1);
            fresh.size(&device, ID, NEW.0, NEW.1);
            fresh.local(Some(vec![place(ID, 1.0)]), at(16));
            assert!(!fresh.have().contains(&old_size(ID)), "nothing drawn, nothing kept");
        }

        #[test]
        fn a_new_size_before_the_morph_keeps_the_old_picture() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            let mut windows = Windows::default();
            windows.size(&device, ID, OLD.0, OLD.1);
            paint(&mut windows, &queue, OLD, BLUE);
            windows.local(Some(vec![place(ID, 1.0)]), at(0));

            // Maximized; the terminal answers at the new size before the
            // scene that starts the morph: this frame the client still
            // places the window itself.
            windows.size(&device, ID, NEW.0, NEW.1);
            windows.local(Some(vec![place(ID, 1.0)]), at(16));
            paint(&mut windows, &queue, NEW, GREEN);
            windows.local(Some(vec![place(ID, 1.0)]), at(33));
            let have = windows.have();
            assert!(have.contains(&old_size(ID)) && have.contains(&ID), "both sizes here when the morph starts: {have:?}");

            // The morph starts a frame or two later: the old picture is drawn.
            windows.local(Some(vec![place(old_size(ID), 1.0), place(ID, 0.1)]), at(50));
            assert_eq!(drawn(&device, &queue, &windows), [(OLD, BLUE, 1.0), (NEW, GREEN, 0.1)], "the old picture under the new, as in NovaOS");
            windows.local(Some(vec![place(old_size(ID), 1.0), place(ID, 0.5)]), at(150));
            assert_eq!(drawn(&device, &queue, &windows), [(OLD, BLUE, 1.0), (NEW, GREEN, 0.5)], "placed, it stays past the hold's start");

            // Placed, it stays as long as the morph places it, past the hold.
            windows.local(Some(vec![place(old_size(ID), 1.0), place(ID, 0.9)]), at(16 + PAST + 50));
            assert_eq!(drawn(&device, &queue, &windows), [(OLD, BLUE, 1.0), (NEW, GREEN, 0.9)], "a morph longer than the hold keeps its old picture");
            windows.local(Some(vec![place(ID, 1.0)]), at(16 + PAST + 66));
            assert!(!windows.have().contains(&old_size(ID)), "the morph ended past the hold: let go");
        }

        #[test]
        fn a_window_gone_within_the_hold_lets_its_old_picture_go() {
            let Some((device, queue)) = offscreen::for_test() else {
                return;
            };
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            let mut windows = Windows::default();
            windows.size(&device, ID, OLD.0, OLD.1);
            paint(&mut windows, &queue, OLD, BLUE);
            windows.local(Some(vec![place(ID, 1.0)]), at(0));
            windows.size(&device, ID, NEW.0, NEW.1);
            windows.local(Some(vec![]), at(16));
            windows.gone(ID, at(20));
            windows.local(Some(vec![]), at(33));
            assert!(!windows.have().contains(&old_size(ID)), "gone: its old picture goes at once, hold or not");
            assert!(windows.pixels(old_size(ID)).is_none(), "and no texture of it stays");
        }
    }

    mod t58 {
        //! T58: other programs' layer surfaces (Monitoring's
        //! widgets on the desktop, a panel) come with the frame's layer
        //! places (`Frame.layers`): the screen draws each in its slot
        //! (`Surfaces::layers`), bottom first, where the frame puts it; the
        //! server hears it is shown, and its texture is no hidden one.

        use super::*;
        use nova_anim::RectF;

        /// Layer surfaces, named as the server names surfaces that are no
        /// window's root: in a range window ids never reach.
        const WIDGETS: SurfaceId = SurfaceId((1 << 62) + 5);
        const CLOCK: SurfaceId = SurfaceId((1 << 62) + 6);
        const PANEL: SurfaceId = SurfaceId((1 << 62) + 7);
        const PX: (u32, u32) = (120, 80);
        const BLUE: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 200, 0, 255];
        const RED: [u8; 4] = [0, 0, 255, 255];

        fn layer(slot: LayerSlot, surface: SurfaceId, x: f32) -> LayerPlace {
            LayerPlace { slot, surface, rect: RectF::new(x, 10.0, 60.0, 40.0) }
        }

        /// Surface `id`'s pixels as the server streams them: all `bgra`.
        fn paint(windows: &mut Windows, device: &wgpu::Device, queue: &wgpu::Queue, id: SurfaceId, bgra: [u8; 4]) {
            windows.size(device, id, PX.0, PX.1);
            windows.commit(queue, id, &[(Rect::new(0, 0, PX.0, PX.1), bgra.repeat((PX.0 * PX.1) as usize))]);
        }

        /// What the screen draws in `slot`, bottom first: each texture's
        /// one colour, and where it goes.
        fn drawn(device: &wgpu::Device, queue: &wgpu::Queue, windows: &Windows, slot: LayerSlot) -> Vec<([u8; 4], RectF)> {
            windows
                .layers(slot)
                .iter()
                .map(|s| {
                    let px = offscreen::read(device, queue, s.view.texture());
                    let first: [u8; 4] = px[..4].try_into().unwrap();
                    assert!(px.chunks(4).all(|p| p == first), "the harness: a texture of one colour");
                    (first, s.rect)
                })
                .collect()
        }

        fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
                        offscreen::for_test()
        }

        /// Acceptance T58: the client gives the frame's layer surfaces to
        /// the screen by their slot (`surfaces.layers(slot)`), in the
        /// frame's order, where the frame puts them; a layer is no window,
        /// and the windows' places and the layers' do not undo each other.
        #[test]
        fn layers_by_slot() {
            let Some((device, queue)) = gpu() else { return };
            let mut windows = Windows::default();
            paint(&mut windows, &device, &queue, WIDGETS, BLUE);
            paint(&mut windows, &device, &queue, CLOCK, RED);
            paint(&mut windows, &device, &queue, PANEL, GREEN);
            let below = [layer(LayerSlot::Below, WIDGETS, 0.0), layer(LayerSlot::Below, CLOCK, 200.0)];
            let top = layer(LayerSlot::Top, PANEL, 0.0);
            windows.place_layers(&[below[0], top, below[1]]);

            assert_eq!(
                drawn(&device, &queue, &windows, LayerSlot::Below),
                [(BLUE, below[0].rect), (RED, below[1].rect)],
                "the widgets, then the clock over them: the bottom layer's surfaces in the frame's order, where it puts them"
            );
            assert_eq!(drawn(&device, &queue, &windows, LayerSlot::Top), [(GREEN, top.rect)], "the panel in the top layer, alone");
            assert!(windows.layers(LayerSlot::Overlay).is_empty(), "no surface of the overlay layer: none drawn there");
            for id in [WIDGETS, CLOCK, PANEL] {
                assert!(windows.window(WindowId(id.0)).is_empty(), "a layer surface is no window: drawn at its slot, not at a Content");
            }

            // The windows' places of the next frame leave the layers where they are.
            paint(&mut windows, &device, &queue, ID, BLUE);
            windows.place(&[Place { window: WindowId(ID.0), surface: ID, rect: RectF::new(0.0, 0.0, 100.0, 60.0), radius: 0.0, alpha: 1.0 }]);
            assert_eq!(drawn(&device, &queue, &windows, LayerSlot::Below).len(), 2, "placing windows keeps the layers");

            // The widgets moved: drawn where the new frame puts them.
            let moved = layer(LayerSlot::Below, WIDGETS, 300.0);
            windows.place_layers(&[moved]);
            assert_eq!(drawn(&device, &queue, &windows, LayerSlot::Below), [(BLUE, moved.rect)], "only what the frame places, where it does now");
            assert!(windows.layers(LayerSlot::Top).is_empty(), "the panel the frame no longer places is not drawn");
            assert_eq!(windows.window(WindowId(ID.0)).len(), 1, "placing layers keeps the windows");

            // No connection: nothing streams, nothing is placed any more.
            windows.clear();
            paint(&mut windows, &device, &queue, WIDGETS, BLUE);
            assert!(windows.layers(LayerSlot::Below).is_empty(), "after clear no old layer place draws a new surface of that name");
        }

        /// The session hands each frame's layer places to the windows, as
        /// it does the windows' places (`live/screens.rs`); without it the
        /// layers above are never placed on the Mac.
        #[test]
        fn t58_the_frame_of_this_screen_places_its_layers() {
            let text = include_str!("live/screens.rs");
            let code = text.split("#[cfg(test)]").next().unwrap_or(text);
            assert!(code.contains("place_layers("), "the frame's layer places go to the windows (`Windows::place_layers`)");
            assert!(code.contains(".layers"), "from the frame (`Frame.layers`)");
        }

        /// The frame may place a layer whose pixels have not come yet (the
        /// first frame after the widgets open): nothing is drawn for it,
        /// and once its pixels come it is drawn without a new frame.
        #[test]
        fn t58_a_layer_is_drawn_once_its_pixels_come() {
            let Some((device, queue)) = gpu() else { return };
            let mut windows = Windows::default();
            let at = layer(LayerSlot::Below, WIDGETS, 0.0);
            windows.place_layers(&[at]);
            assert!(windows.layers(LayerSlot::Below).is_empty(), "no pixels yet: nothing drawn for it");
            paint(&mut windows, &device, &queue, WIDGETS, BLUE);
            assert_eq!(drawn(&device, &queue, &windows, LayerSlot::Below), [(BLUE, at.rect)], "its pixels came: drawn where the last frame put it");
            assert!(windows.all_drawn(), "a placed layer with its pixels counts as drawn");
        }

        /// The server stops encoding a surface nobody sees (`Visible`):
        /// a layer surface the frame places is seen, though no window's
        /// place names it, and one it no longer places is not.
        #[test]
        fn t58_a_placed_layer_is_shown_to_the_server() {
            let Some((device, queue)) = gpu() else { return };
            let mut windows = Windows::default();
            paint(&mut windows, &device, &queue, WIDGETS, BLUE);
            windows.place_layers(&[layer(LayerSlot::Below, WIDGETS, 0.0)]);
            let shown: Vec<(SurfaceId, bool)> = windows.shown().collect();
            assert!(
                shown.contains(&(WIDGETS, true)),
                "the widgets are on screen: told Visible{{true}}, or the server stops sending their pixels: {shown:?}"
            );
            windows.place_layers(&[]);
            let shown: Vec<(SurfaceId, bool)> = windows.shown().collect();
            assert!(shown.contains(&(WIDGETS, false)), "no longer placed: not seen: {shown:?}");
        }

        /// A layer on screen keeps its texture whatever the budget, as a
        /// shown window does: only textures of what is hidden go over it.
        #[test]
        fn t58_a_shown_layer_keeps_its_texture_over_the_budget() {
            let Some((device, queue)) = gpu() else { return };
            let t0 = Instant::now();
            // Each texture 120 × 80: 38 400 bytes; room for one and a bit.
            let mut windows = Windows::with_budget(50_000);
            paint(&mut windows, &device, &queue, WIDGETS, BLUE);
            paint(&mut windows, &device, &queue, PANEL, GREEN);
            paint(&mut windows, &device, &queue, ID, RED);
            windows.place_layers(&[layer(LayerSlot::Below, WIDGETS, 0.0), layer(LayerSlot::Top, PANEL, 0.0)]);
            // The window minimized: placed by nobody.
            windows.local(Some(vec![]), t0);
            assert_eq!(windows.dropped(), [ID], "over the budget the hidden window goes, not a layer on screen");
            assert_eq!(windows.layers(LayerSlot::Below).len() + windows.layers(LayerSlot::Top).len(), 2, "both layers keep their textures");
        }
    }
}
