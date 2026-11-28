// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pixels of other programs' windows (Chrome, GTK, X11 programs).
//! NovaOS's own interface is not sent as pixels: the client draws it from
//! the model. A foreign window is: the server renders it on the CPU (it has
//! no GPU) and sends what changed in each commit as tiles, each window on
//! a stream of its own.
//!
//! A commit's changes go as one or more [`SurfaceUpdate`]s, the last with
//! `done`; the client shows a commit only when all of it has arrived, so a
//! window never shows half of one. It then says [`ToServer::Presented`],
//! and only then does the server let the program draw its next frame (its
//! frame callback), so a program draws no faster than the client shows it.
//! A window the client does not show (minimized, behind others, on another
//! desk) is [`ToServer::Visible`] `false`: the server stops encoding it and
//! the program gets no frame callbacks, as on a local NovaOS.

use crate::scene::{Delta, Lenient, Piece};
use serde::{Deserialize, Serialize};

/// A hint as it goes on the wire: the page left of a turn in the form of a
/// frame's body, a picture by the hash of its pixels.
pub type Hint = nova_paint::hint::Hint<Vec<Lenient<Piece>>>;

/// A window's surface, stable while the window lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SurfaceId(pub u64);

/// A rectangle in the surface's buffer pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// Pixels in the rectangle.
    pub fn area(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    /// Whether it lies inside a buffer of `width` × `height`.
    pub fn fits(&self, width: u32, height: u32) -> bool {
        self.x.checked_add(self.w).is_some_and(|r| r <= width) && self.y.checked_add(self.h).is_some_and(|b| b <= height)
    }
}

/// The side of a tile: the server cuts damage on this grid, so that an
/// unchanged tile can be recognised and a small change sends little.
pub const TILE: u32 = 64;

/// The most tile bytes in one [`SurfaceUpdate`]: a commit with more is cut
/// into several updates, so that one big window does not hold a stream
/// longer than a frame at a modest link (4 MiB is ~33 ms at 1 Gbit/s) and
/// stays well under [`crate::wire::MAX_FRAME`].
pub const BATCH_BYTES: usize = 4 << 20;
const _: () = assert!(BATCH_BYTES * 2 < crate::wire::MAX_FRAME);

/// How a tile's pixels are packed. Pixels are always 8-bit BGRA with
/// premultiplied alpha, row after row (what `wl_shm` ARGB8888 is in memory).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    Raw,
    /// zstd: text and interface, the usual case.
    Zstd,
    /// LZ4: faster and bigger, for a fast link and a busy server.
    Lz4,
}

/// What changes in one rectangle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tile {
    /// New pixels.
    Pixels {
        rect: Rect,
        encoding: Encoding,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// One colour over the whole rectangle (BGRA, premultiplied).
    Solid { rect: Rect, color: [u8; 4] },
    /// Pixels this surface already shows, moved: what scrolling is. `rect`
    /// is where they go, `from` where its top-left corner was before this
    /// commit. Applied before the commit's other tiles.
    Moved { rect: Rect, from: (u32, u32) },
    /// A JPEG of the rectangle (opaque), only to a client with
    /// `Codec::Jpeg` in `Peer.decodes`: a client before it cannot read it.
    Jpeg {
        rect: Rect,
        quality: u8,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// Frame `seq` of the region's H.264 stream `stream`, only to a client
    /// with `Codec::H264` in `Peer.decodes`: a client before it cannot read
    /// it. A key frame starts a stream (`seq` 0) and carries `sps` and `pps`;
    /// the other frames leave them empty. `data`: the frame's NAL units,
    /// each with a 4-byte big-endian length ahead (AVCC).
    H264 {
        rect: Rect,
        stream: u32,
        seq: u32,
        #[serde(with = "serde_bytes")]
        sps: Vec<u8>,
        #[serde(with = "serde_bytes")]
        pps: Vec<u8>,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
}

impl Tile {
    pub fn rect(&self) -> Rect {
        match self {
            Tile::Pixels { rect, .. } | Tile::Solid { rect, .. } | Tile::Moved { rect, .. } | Tile::Jpeg { rect, .. } | Tile::H264 { rect, .. } => *rect,
        }
    }
}

/// Server → client, on the surface's stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToClient {
    /// The surface's buffer has this size from now on (sent before the
    /// first update and when the program resizes): what the client had
    /// is dropped and the next update covers the whole buffer.
    Size {
        id: SurfaceId,
        width: u32,
        height: u32,
        /// Buffer pixels per logical point.
        scale: f64,
    },
    Update(SurfaceUpdate),
    /// The surface is gone: the client frees its pixels.
    Gone { id: SurfaceId },
    /// An app's frame as its scene (only to a client with `Draws.apps`).
    Scene(AppFrame),
}

/// Part or all of one commit of a surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceUpdate {
    pub id: SurfaceId,
    /// The commit, growing by one per commit the server sends.
    pub serial: u64,
    pub tiles: Vec<Tile>,
    /// The last part of this commit: the client may show it.
    pub done: bool,
    /// When the program drew the commit, microseconds of the producer's
    /// clock; 0 from an older server.
    #[serde(default)]
    pub at_us: u64,
}

/// One frame of one of NovaOS's own apps, sent as its scene, not its
/// pixels; a big one is cut into several, the last with `done`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppFrame {
    pub id: SurfaceId,
    /// The window's frame number, from the compositor (as `SurfaceUpdate::serial`).
    pub serial: u64,
    /// The generation: each whole frame starts a new, higher one.
    #[serde(default)]
    pub epoch: u64,
    /// When the app laid it out, microseconds of the producer's clock.
    #[serde(default)]
    pub at_us: u64,
    /// The window in logical points.
    pub size: (f32, f32),
    /// Buffer pixels per logical point.
    pub scale: f64,
    /// Things move («Меньше движения» is off).
    #[serde(default = "moves")]
    pub motion: bool,
    pub body: AppBody,
    /// The hints, only when they changed: `None` keeps the last.
    #[serde(default)]
    pub hints: Option<Vec<Lenient<Hint>>>,
    /// The last part of this frame: the client may show it.
    pub done: bool,
}

/// Things move unless a frame says otherwise.
fn moves() -> bool {
    true
}

/// What an [`AppFrame`] carries of the app's list of prims.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AppBody {
    Whole(Vec<Lenient<Piece>>),
    Delta(Delta),
    /// The CBOR of a `Whole` or a `Delta`, packed with zstd: the next bytes
    /// of the window stream's one zstd frame, flushed at the end of each
    /// message (only to a client with `takes.packed`). The client unpacks
    /// it on arrival, in order, with one decoder per window's stream.
    Packed(#[serde(with = "serde_bytes")] Vec<u8>),
}

/// Client → server, on the surface channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToServer {
    /// The client showed this commit on screen.
    Presented { id: SurfaceId, serial: u64 },
    /// Whether the client shows the surface at all.
    Visible { id: SurfaceId, visible: bool },
    /// The client has lost what it had (after a reconnect, say): send the
    /// whole surface again.
    Resend { id: SurfaceId },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn a_rect_fits_only_inside_the_buffer() {
        assert!(Rect::new(0, 0, 64, 64).fits(64, 64));
        assert!(!Rect::new(1, 0, 64, 64).fits(64, 64));
        assert!(!Rect::new(u32::MAX, 0, 2, 1).fits(u32::MAX, 1), "no overflow");
        assert_eq!(Rect::new(0, 0, 3840, 2160).area(), 8_294_400);
    }

    #[test]
    fn tile_bytes_go_as_a_byte_string() {
        let data = vec![200_u8; 1000];
        let update = ToClient::Update(SurfaceUpdate {
            id: SurfaceId(3),
            serial: 9,
            tiles: vec![
                Tile::Pixels { rect: Rect::new(0, 0, 16, 16), encoding: Encoding::Raw, data: data.clone() },
                Tile::Solid { rect: Rect::new(16, 0, 64, 64), color: [255, 255, 255, 255] },
                Tile::Moved { rect: Rect::new(0, 0, 64, 600), from: (0, 40) },
            ],
            done: true,
            at_us: 0,
        });
        let bytes = wire::encode(&update).unwrap();
        assert!(bytes.len() < data.len() + 300, "pixels are not an array of numbers: {} bytes", bytes.len());
        assert_eq!(wire::decode::<ToClient>(&bytes).unwrap(), update);
    }

    #[test]
    fn client_messages_cross_the_wire() {
        for msg in [
            ToServer::Presented { id: SurfaceId(1), serial: 2 },
            ToServer::Visible { id: SurfaceId(1), visible: false },
            ToServer::Resend { id: SurfaceId(4) },
        ] {
            assert_eq!(wire::decode::<ToServer>(&wire::encode(&msg).unwrap()).unwrap(), msg);
        }
    }

    // T9: an app's frame as its scene ([`AppFrame`]) and the time of a
    // frame of pixels (`SurfaceUpdate.at_us`, looked at on the wire, so
    // that these tests are the same before and after the field is added).

    use crate::blob::BlobId;
    use crate::scene::{BitmapRef, Delta, Lenient, Piece};
    use nova_anim::RectF;
    use nova_paint::hint::{Axis, Face, WaveCell};
    use nova_paint::{Glass, Ground, Prim, Tint};
    use nova_theme::{Color, Mode, Theme};

    fn glass() -> Glass {
        let theme = Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        Glass::button(32.0, Tint::Accent(Color::rgba(0.0, 0.48, 1.0, 1.0)), &Ground::new(theme.palette(Mode::Light), false))
    }

    fn every_hint() -> Vec<Lenient<Hint>> {
        let r = RectF::new(10.0, 20.0, 80.0, 32.0);
        let leaving = vec![Lenient::Known(Piece::Prim(Prim::Content { window: nova_core::WindowId(2) }))];
        let cells = vec![
            WaveCell { range: (0, 4), row: 0, col: 0, rect: r, id: "apps-0".into(), face: Face::Picture { blob: BlobId::of(b"icon").0, width: 64, height: 64 } },
            WaveCell { range: (4, 8), row: 0, col: 1, rect: r, id: "apps-1".into(), face: Face::Own { icon: nova_paint::Icon::Lock, fill: [Color::WHITE, Color::TRANSPARENT], fg: Color::TRANSPARENT } },
            WaveCell { range: (8, 12), row: 1, col: 0, rect: r, id: "apps-2".into(), face: Face::Letter { letter: "Ф".into(), fill: [Color::WHITE; 2] } },
        ];
        [
            Hint::Press { id: "save".into(), rect: r, glass: glass() },
            Hint::Segment { id: "mode".into(), glass: glass(), rects: vec![r, RectF::new(90.0, 20.0, 80.0, 32.0)], chosen: 1 },
            Hint::Scroll { key: "files".into(), axis: Axis::Vertical, range: (3, 40), view: r, laid: 120.5, max: 900.0, serial: 7, stiff: false },
            Hint::Scroll { key: "picture".into(), axis: Axis::Horizontal, range: (1, 2), view: r, laid: 0.0, max: 40.0, serial: 0, stiff: true },
            Hint::Turn { event: 2, ago_ms: 16, page: (5, 30), area: r, side: -1.0, leaving },
            Hint::Wave { event: 1, ago_ms: 0, cells },
        ]
        .into_iter()
        .map(Lenient::Known)
        .collect()
    }

    fn app_frame(body: AppBody, hints: Option<Vec<Lenient<Hint>>>) -> AppFrame {
        AppFrame { id: SurfaceId(5), serial: 41, epoch: 3, at_us: 1_234_567, size: (800.0, 600.0), scale: 2.0, motion: false, body, hints, done: true }
    }

    fn pieces() -> Vec<Lenient<Piece>> {
        vec![
            Lenient::Known(Piece::Prim(Prim::Content { window: nova_core::WindowId(1) })),
            Lenient::Known(Piece::Bitmap { rect: RectF::new(0.0, 0.0, 16.0, 16.0), bitmap: BitmapRef { width: 16, height: 16, blob: BlobId::of(&[1, 2, 3]) }, src: None }),
        ]
    }

    #[test]
    fn an_app_frame_crosses_the_wire_with_every_hint() {
        for frame in [
            app_frame(AppBody::Whole(pieces()), Some(every_hint())),
            app_frame(AppBody::Delta(Delta { front: 3, back: 1, middle: pieces() }), None),
            app_frame(AppBody::Whole(vec![]), Some(vec![])),
        ] {
            let back: AppFrame = wire::decode(&wire::encode(&frame).unwrap()).expect("an app frame reads");
            assert_eq!(back, frame);
        }
    }

    #[test]
    fn glass_crosses_the_wire() {
        let glass = glass();
        let back: Glass = wire::decode(&wire::encode(&glass).unwrap()).unwrap();
        assert_eq!(back, glass, "every field, the ones it keeps to itself too");
    }

    #[test]
    fn an_app_frame_of_a_sender_without_the_optional_fields_reads() {
        // The least a sender must say: no generation, no time, no motion, no hints.
        #[derive(Serialize)]
        struct Least {
            id: SurfaceId,
            serial: u64,
            size: (f32, f32),
            scale: f64,
            body: AppBody,
            done: bool,
        }
        let least = Least { id: SurfaceId(5), serial: 9, size: (320.0, 200.0), scale: 1.0, body: AppBody::Whole(vec![]), done: true };
        let frame: AppFrame = wire::decode(&wire::encode(&least).unwrap()).expect("epoch, at_us, motion and hints have defaults");
        assert_eq!((frame.epoch, frame.at_us, frame.hints), (0, 0, None), "no generation, no time, the last hints");
        assert!(frame.motion, "things move unless the frame says otherwise, as in `Look`");
    }

    #[test]
    fn a_hint_this_build_does_not_know_is_unknown_and_the_frame_still_reads() {
        // A later build with a sixth kind of hint.
        #[derive(Serialize)]
        enum LaterHint {
            Pinch { key: String, scale: f32 },
            // Boxed only for the size of the enum: on the wire it is the glass itself.
            Press { id: String, rect: RectF, glass: Box<Glass> },
        }
        #[derive(Serialize)]
        struct LaterFrame {
            id: SurfaceId,
            serial: u64,
            epoch: u64,
            at_us: u64,
            size: (f32, f32),
            scale: f64,
            motion: bool,
            body: AppBody,
            hints: Option<Vec<LaterHint>>,
            done: bool,
            later_field: u32,
        }
        let r = RectF::new(0.0, 0.0, 10.0, 10.0);
        let later = LaterFrame {
            id: SurfaceId(5),
            serial: 2,
            epoch: 1,
            at_us: 0,
            size: (10.0, 10.0),
            scale: 2.0,
            motion: true,
            body: AppBody::Whole(vec![]),
            hints: Some(vec![LaterHint::Pinch { key: "map".into(), scale: 2.0 }, LaterHint::Press { id: "ok".into(), rect: r, glass: Box::new(glass()) }]),
            done: true,
            later_field: 9,
        };
        let frame: AppFrame = wire::decode(&wire::encode(&later).unwrap()).expect("a later frame reads");
        assert_eq!(frame.hints, Some(vec![Lenient::Unknown, Lenient::Known(Hint::Press { id: "ok".into(), rect: r, glass: glass() })]));
    }

    /// `SurfaceUpdate` of a build before `at_us`.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct UpdateBeforeTime {
        id: SurfaceId,
        serial: u64,
        tiles: Vec<Tile>,
        done: bool,
    }

    /// `SurfaceUpdate` of a build with it.
    #[derive(Debug, Serialize)]
    struct UpdateWithTime {
        id: SurfaceId,
        serial: u64,
        tiles: Vec<Tile>,
        done: bool,
        at_us: u64,
    }

    /// `at_us` of `update` as this build would send it on; `None` if it does not.
    fn sent_at_us(update: &SurfaceUpdate) -> Option<u64> {
        let value = ciborium::Value::serialized(update).unwrap();
        let ciborium::Value::Map(fields) = value else { panic!("an update is a map: {value:?}") };
        fields.into_iter().find(|(k, _)| k.as_text() == Some("at_us")).map(|(_, v)| v.deserialized().unwrap())
    }

    fn tiles() -> Vec<Tile> {
        vec![Tile::Solid { rect: Rect::new(0, 0, 64, 64), color: [1, 2, 3, 255] }]
    }

    #[test]
    fn an_update_carries_the_time_of_its_frame() {
        let new = UpdateWithTime { id: SurfaceId(3), serial: 9, tiles: tiles(), done: true, at_us: 5_000_123 };
        let update: SurfaceUpdate = wire::decode(&wire::encode(&new).unwrap()).unwrap();
        assert_eq!((update.id, update.serial, update.done), (SurfaceId(3), 9, true));
        assert_eq!(sent_at_us(&update), Some(5_000_123), "the producer's time of the frame goes on");
    }

    #[test]
    fn an_update_of_an_older_server_reads_with_no_time() {
        let old = UpdateBeforeTime { id: SurfaceId(3), serial: 9, tiles: tiles(), done: false };
        let update: SurfaceUpdate = wire::decode(&wire::encode(&old).unwrap()).unwrap();
        assert_eq!(update.tiles, tiles());
        assert_eq!(sent_at_us(&update), Some(0), "an older server's frame has no time: 0");
    }

    #[test]
    fn an_older_client_reads_an_update_with_its_time() {
        let new = UpdateWithTime { id: SurfaceId(3), serial: 9, tiles: tiles(), done: true, at_us: 7 };
        let old: UpdateBeforeTime = wire::decode(&wire::encode(&new).unwrap()).unwrap();
        assert_eq!(old, UpdateBeforeTime { id: SurfaceId(3), serial: 9, tiles: tiles(), done: true });
    }

    // T15: an app's frame goes on its window's stream as its own message
    // (`ToClient::Scene`). Looked at on the wire, so that this builds
    // before and after the variant is added.

    /// `ToClient::Scene` as the wire has it.
    #[derive(Serialize)]
    enum SceneMsg<'a> {
        Scene(&'a AppFrame),
    }

    /// `ToClient` as it was before T15: what an older client reads.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum ToClientBefore {
        Size { id: SurfaceId, width: u32, height: u32, scale: f64 },
        Update(SurfaceUpdate),
        Gone { id: SurfaceId },
    }

    #[test]
    fn an_app_frame_goes_as_its_own_message_on_the_window_s_stream() {
        for frame in [app_frame(AppBody::Whole(pieces()), Some(every_hint())), app_frame(AppBody::Delta(Delta { front: 1, back: 0, middle: vec![] }), None)] {
            let bytes = wire::encode(&SceneMsg::Scene(&frame)).unwrap();
            let msg: ToClient = wire::decode(&bytes).expect("this build has surface::ToClient::Scene(AppFrame)");
            assert_eq!(wire::encode(&msg).unwrap(), bytes, "goes on as it came");
            // Not a lenient list: a client of the build before it cannot
            // read the message at all, so the server sends it only to a
            // client with `Draws.apps`.
            assert!(wire::decode::<ToClientBefore>(&bytes).is_err(), "an older client cannot read Scene");
        }
        let update = SurfaceUpdate { id: SurfaceId(5), serial: 2, tiles: tiles(), done: true, at_us: 0 };
        for msg in [ToClient::Size { id: SurfaceId(5), width: 64, height: 32, scale: 2.0 }, ToClient::Update(update), ToClient::Gone { id: SurfaceId(5) }] {
            let bytes = wire::encode(&msg).unwrap();
            let old: ToClientBefore = wire::decode(&bytes).unwrap_or_else(|e| panic!("an older client reads {msg:?}: {e}"));
            assert_eq!(wire::encode(&old).unwrap(), bytes, "{msg:?} keeps its shape");
        }
    }

    // ---- T60 ----
    //
    // `Tile::Jpeg { rect, quality, data }` on the wire: its bytes as a byte
    // string, its rectangle as the other tiles'. A client of the build
    // before it cannot read an update with one at all (an enum, not a
    // lenient list), so the server sends it only to a client with
    // `Codec::Jpeg` in `Peer.decodes`; the old tiles still read as before.

    /// `Tile` of a build before `Jpeg`: what an older client reads.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum TileBeforeJpeg {
        Pixels {
            rect: Rect,
            encoding: Encoding,
            #[serde(with = "serde_bytes")]
            data: Vec<u8>,
        },
        Solid {
            rect: Rect,
            color: [u8; 4],
        },
        Moved {
            rect: Rect,
            from: (u32, u32),
        },
    }

    /// `SurfaceUpdate` of a build before `Jpeg`.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct UpdateBeforeJpeg {
        id: SurfaceId,
        serial: u64,
        tiles: Vec<TileBeforeJpeg>,
        done: bool,
        #[serde(default)]
        at_us: u64,
    }

    fn jpeg(rect: Rect, quality: u8, len: usize) -> Tile {
        Tile::Jpeg { rect, quality, data: (0..len).map(|i| i as u8).collect() }
    }

    #[test]
    fn a_jpeg_tile_crosses_the_wire_as_a_byte_string() {
        let tile = jpeg(Rect::new(128, 64, 256, 144), 70, 4000);
        let update = ToClient::Update(SurfaceUpdate { id: SurfaceId(7), serial: 3, tiles: vec![tile.clone()], done: true, at_us: 11 });
        let bytes = wire::encode(&update).unwrap();
        assert!(bytes.len() < 4000 + 300, "the JPEG's bytes are not an array of numbers: {} bytes", bytes.len());
        assert_eq!(wire::decode::<ToClient>(&bytes).unwrap(), update, "rect, quality and data come back as sent");
        for quality in [0, 1, 100, 255] {
            let t = jpeg(Rect::new(0, 0, 64, 64), quality, 10);
            assert_eq!(wire::decode::<Tile>(&wire::encode(&t).unwrap()).unwrap(), t, "quality {quality}");
        }
    }

    #[test]
    fn a_jpeg_tile_has_its_rect() {
        let rect = Rect::new(64, 128, 320, 192);
        assert_eq!(jpeg(rect, 80, 1).rect(), rect, "the client checks and draws where the JPEG goes by `rect()`");
    }

    #[test]
    fn an_older_client_cannot_read_a_jpeg_tile_so_it_gets_none() {
        let old_tiles = tiles();
        let with_jpeg = SurfaceUpdate { id: SurfaceId(7), serial: 3, tiles: vec![old_tiles[0].clone(), jpeg(Rect::new(0, 0, 64, 64), 75, 32)], done: true, at_us: 0 };
        let bytes = wire::encode(&with_jpeg).unwrap();
        assert!(wire::decode::<UpdateBeforeJpeg>(&bytes).is_err(), "a client before T60 cannot read Tile::Jpeg: the server must not send it one");
        assert_eq!(wire::decode::<SurfaceUpdate>(&bytes).unwrap(), with_jpeg, "this build reads it");

        // Without a JPEG the update is what it was: an older client reads it.
        let plain = SurfaceUpdate { id: SurfaceId(7), serial: 4, tiles: old_tiles, done: true, at_us: 5 };
        let bytes = wire::encode(&plain).unwrap();
        let old: UpdateBeforeJpeg = wire::decode(&bytes).expect("an older client reads an update of the old tiles");
        assert_eq!(wire::encode(&old).unwrap(), bytes, "the old tiles keep their shape");
    }

    // ---- У3a ----
    //
    // `Tile::H264 { rect, stream, seq, sps, pps, data }`: one frame of a
    // region's H.264 stream, its bytes as byte strings. A key frame is the
    // one whose `sps` and `pps` are not empty; the others leave them empty.
    // A client before it cannot read an update with one (an enum, as
    // `Tile::Jpeg`), so the server sends it only to a client with
    // `Codec::H264` in `Peer.decodes`.

    fn h264(rect: Rect, stream: u32, seq: u32, key: bool, len: usize) -> Tile {
        let (sps, pps) = if key { (vec![0x67, 0x42, 0xC0, 0x1E, 0xAB], vec![0x68, 0xCE, 0x3C, 0x80]) } else { (vec![], vec![]) };
        Tile::H264 { rect, stream, seq, sps, pps, data: (0..len).map(|i| (i * 7) as u8).collect() }
    }

    #[test]
    fn h264_tile_roundtrip() {
        let rect = Rect::new(128, 64, 1280, 720);
        let key = h264(rect, 3, 0, true, 6000);
        let p = h264(rect, 3, 1, false, 900);
        let update = ToClient::Update(SurfaceUpdate {
            id: SurfaceId(7),
            serial: 12,
            tiles: vec![Tile::Solid { rect: Rect::new(0, 0, 64, 64), color: [1, 2, 3, 255] }, key.clone()],
            done: true,
            at_us: 99,
        });
        let bytes = wire::encode(&update).unwrap();
        assert!(bytes.len() < 6000 + 9 + 300, "SPS, PPS and the frame's NALs are byte strings, not arrays of numbers: {} bytes", bytes.len());
        assert_eq!(wire::decode::<ToClient>(&bytes).unwrap(), update, "rect, stream, seq, sps, pps and data come back as sent");
        for tile in [key, p, h264(rect, u32::MAX, u32::MAX, false, 0)] {
            assert_eq!(wire::decode::<Tile>(&wire::encode(&tile).unwrap()).unwrap(), tile, "{tile:?}");
            assert_eq!(tile.rect(), rect, "the client checks and draws where the frame goes by `rect()`");
        }
        let Tile::H264 { sps, pps, .. } = h264(rect, 3, 1, false, 10) else { unreachable!() };
        assert!(sps.is_empty() && pps.is_empty(), "a frame that is not a key carries no SPS/PPS");
    }

    /// `Tile` of a build before `H264` (with `Jpeg`): what a client before У3 reads.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum TileBeforeH264 {
        Pixels {
            rect: Rect,
            encoding: Encoding,
            #[serde(with = "serde_bytes")]
            data: Vec<u8>,
        },
        Solid {
            rect: Rect,
            color: [u8; 4],
        },
        Moved {
            rect: Rect,
            from: (u32, u32),
        },
        Jpeg {
            rect: Rect,
            quality: u8,
            #[serde(with = "serde_bytes")]
            data: Vec<u8>,
        },
    }

    /// `SurfaceUpdate` of a build before `H264`.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct UpdateBeforeH264 {
        id: SurfaceId,
        serial: u64,
        tiles: Vec<TileBeforeH264>,
        done: bool,
        #[serde(default)]
        at_us: u64,
    }

    #[test]
    fn client_before_h264_cannot_read_it() {
        let rect = Rect::new(0, 0, 256, 144);
        for frame in [h264(rect, 1, 0, true, 64), h264(rect, 1, 1, false, 64)] {
            let with_h264 = SurfaceUpdate { id: SurfaceId(7), serial: 3, tiles: vec![jpeg(Rect::new(256, 0, 64, 64), 75, 32), frame], done: true, at_us: 0 };
            let bytes = wire::encode(&with_h264).unwrap();
            assert!(wire::decode::<UpdateBeforeH264>(&bytes).is_err(), "a client before У3 cannot read Tile::H264: the server must not send it one");
            assert_eq!(wire::decode::<SurfaceUpdate>(&bytes).unwrap(), with_h264, "this build reads it");
        }

        // Without H.264 the update is what it was: a client before У3 reads its JPEG and the old tiles.
        let mut plain_tiles = tiles();
        plain_tiles.push(jpeg(Rect::new(0, 0, 64, 64), 75, 32));
        let plain = SurfaceUpdate { id: SurfaceId(7), serial: 4, tiles: plain_tiles, done: true, at_us: 5 };
        let bytes = wire::encode(&plain).unwrap();
        let old: UpdateBeforeH264 = wire::decode(&bytes).expect("a client before У3 reads an update of the tiles it knows");
        assert_eq!(wire::encode(&old).unwrap(), bytes, "the tiles before H.264 keep their shape");
    }
}
