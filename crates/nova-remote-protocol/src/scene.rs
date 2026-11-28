// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The interface itself: what the server's shell draws on each of the
//! client's screens, sent as the shell's scene (`nova_paint::Prim`s), not
//! as pixels. The server's compositor lays the scene out exactly as a local
//! NovaOS does (`nova_shell_ui::build`), so every feature of the shell is
//! there at once; the client draws it on its own GPU at its own scale.
//!
//! A frame sends only what changed since the frame before it on the same
//! stream ([`Delta`]): what the two lists share at the start and at the end
//! is kept, the middle is sent. Pixels a scene shows ([`Prim::Bitmap`]: app
//! icons, covers) go once, by hash, on the blob channel ([`BitmapRef`]).
//! Windows of other programs are [`Prim::Content`] in the scene; where
//! their pixels go is [`Place`], the pixels come on their surface's stream.
//!
//! A piece of a kind the client does not know (a newer server) stays in
//! the list as [`Lenient::Unknown`], so the deltas after it still line up,
//! and is not drawn.

pub mod local;

use crate::blob::BlobId;
use crate::surface::SurfaceId;
use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{Bitmap, LayerSlot, Prim, WallpaperLook};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A [`Prim`] on the wire: the prim itself, but a bitmap named by the hash
/// of its pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // a piece is a prim's size, as in the scene's own Vec<Prim>; a box would allocate per piece
pub enum Piece {
    /// Any prim but [`Prim::Bitmap`].
    Prim(Prim),
    Bitmap { rect: RectF, bitmap: BitmapRef, src: Option<RectF> },
}

/// A bitmap by the hash of its pixels (premultiplied RGBA rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitmapRef {
    pub width: u32,
    pub height: u32,
    pub blob: BlobId,
}

impl Piece {
    /// `prim` for the wire; `blob_of` names a bitmap's pixels (the server
    /// keeps the hash of each bitmap it has seen, since a bitmap never
    /// changes, and offers the pixels on the blob channel).
    pub fn of(prim: &Prim, blob_of: &mut dyn FnMut(&Bitmap) -> BlobId) -> Self {
        match prim {
            Prim::Bitmap { rect, bitmap, src } => {
                let blob = blob_of(bitmap);
                Piece::Bitmap { rect: *rect, bitmap: BitmapRef { width: bitmap.width, height: bitmap.height, blob }, src: *src }
            }
            other => Piece::Prim(other.clone()),
        }
    }

    /// The [`Prim`] to draw; `bitmap_of` gives the bitmap of a hash the
    /// client has (the same [`Bitmap`] every time, so its texture is
    /// kept). `None`: a bitmap that has not arrived yet, drawn when it has.
    pub fn prim(&self, bitmap_of: &mut dyn FnMut(&BitmapRef) -> Option<Bitmap>) -> Option<Prim> {
        match self {
            Piece::Prim(prim) => Some(prim.clone()),
            Piece::Bitmap { rect, bitmap, src } => Some(Prim::Bitmap { rect: *rect, bitmap: bitmap_of(bitmap)?, src: *src }),
        }
    }
}

/// An element of a list read leniently: one this side cannot read is
/// [`Lenient::Unknown`] and the rest of the list still reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lenient<T> {
    Known(T),
    Unknown,
}

impl<T> Lenient<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Lenient::Known(t) => Some(t),
            Lenient::Unknown => None,
        }
    }
}

impl<T: Serialize> Serialize for Lenient<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Lenient::Known(t) => t.serialize(s),
            Lenient::Unknown => s.serialize_unit(),
        }
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Lenient<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = ciborium::Value::deserialize(d)?;
        Ok(value.deserialized().map_or(Lenient::Unknown, Lenient::Known))
    }
}

/// How one list becomes the next: keep `front` elements at the start and
/// `back` at the end of the old list, put `middle` between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub front: u32,
    pub back: u32,
    pub middle: Vec<Lenient<Piece>>,
}

/// The [`Delta`] from `old` to `new`.
pub fn diff(old: &[Piece], new: &[Piece]) -> Delta {
    let front = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - front;
    let back = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    let middle = new[front..new.len() - back].iter().cloned().map(Lenient::Known).collect();
    Delta { front: front as u32, back: back as u32, middle }
}

/// A delta that does not fit the list it is applied to: the client and
/// the server disagree, and the client asks for the whole scene again.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("a delta keeps {front} + {back} pieces of a list of {len}")]
pub struct Mismatch {
    pub front: u32,
    pub back: u32,
    pub len: usize,
}

impl Delta {
    /// The whole of `list`: what a first frame, or one after a resync, sends.
    pub fn whole(list: &[Piece]) -> Self {
        diff(&[], list)
    }

    /// `list` made into the next one.
    pub fn apply(self, list: &mut Vec<Lenient<Piece>>) -> Result<(), Mismatch> {
        let (front, back) = (self.front as usize, self.back as usize);
        if front.checked_add(back).is_none_or(|kept| kept > list.len()) {
            return Err(Mismatch { front: self.front, back: self.back, len: list.len() });
        }
        list.splice(front..list.len() - back, self.middle);
        Ok(())
    }
}

/// The desktop's wallpaper under everything, drawn by the client's own
/// wallpaper shader.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub look: WallpaperLook,
    /// Where the satin's slow drift is (`ambient` phase of the server).
    pub phase: f32,
    /// The star dust is on (the server's setting).
    #[serde(default)]
    pub dust: bool,
    /// Where the dust's twinkle is (`ambient` time of the server): it moves
    /// only while the server would twinkle it on its own screen.
    #[serde(default)]
    pub time: f32,
    /// For a client that runs the wallpaper's clock itself
    /// ([`local::Draws::wall`]): what may move on this screen now. The
    /// client ticks it on its own clock (`nova_shell_live::ambient`) and
    /// holds it still while its own user is away or busy; `phase` and
    /// `time` are then where to start from.
    #[serde(default)]
    pub runs: Runs,
    /// One more per change of the wallpaper; 0 from an older server.
    #[serde(default)]
    pub change: u64,
    /// The look the wallpaper dissolves from, with a change.
    #[serde(default)]
    pub before: Option<WallpaperLook>,
    /// How long ago the change began when sent (T51),
    /// in motion time (`nova_anim::clock::span`), while it dissolves; 0 from
    /// an older server.
    #[serde(default)]
    pub ago_ms: u32,
}

/// What of a wallpaper may move now, as the server plans it: someone sees
/// its stars, or the open desktop for its waves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Runs {
    /// The star dust twinkles.
    pub twinkle: bool,
    /// The waves drift (while the user's input is quiet).
    pub drift: bool,
}

/// Where a window's pixels go: the frame's [`Prim::Content`] of `window`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub window: WindowId,
    pub surface: SurfaceId,
    /// Logical points of the screen, after the window's own motion (it
    /// grows in as it opens, say).
    pub rect: RectF,
    /// Its corners are cut round to the frame's.
    pub radius: f32,
    pub alpha: f32,
}

/// Where another program's panel or wallpaper (wlr-layer-shell) goes: the
/// frame's [`Prim::Layers`] of `slot`, bottom first.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerPlace {
    pub slot: LayerSlot,
    pub surface: SurfaceId,
    pub rect: RectF,
}

/// What the pointer looks like: the client's own cursor takes the shape,
/// so it moves with no delay at all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cursor {
    /// A shape by its CSS name (`default`, `pointer`, `text`, `ew-resize`).
    Named(String),
    /// A program's own cursor picture: `hotspot` in its pixels, `scale`
    /// of its pixels to a logical point.
    Image { bitmap: BitmapRef, hotspot: (u32, u32), scale: f64 },
    Hidden,
}

/// One frame of one screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// The client's screen ([`crate::hello::Screen::id`]).
    pub screen: String,
    /// Grows by one per frame of this screen.
    pub serial: u64,
    /// The frame's generation: each whole frame of a screen starts a new,
    /// higher one, and the deltas after it keep it. The client drops a
    /// frame of a generation older than its list's, and after `Resync`
    /// waits for a whole frame of a newer one. 0 is a server that does not
    /// count them (absent on the wire).
    #[serde(default)]
    pub epoch: u64,
    /// The screen in logical points.
    pub size: (f32, f32),
    pub wall: Option<Wall>,
    pub prims: Delta,
    #[serde(default)]
    pub places: Vec<Place>,
    #[serde(default)]
    pub layers: Vec<LayerPlace>,
    /// Only when it changed.
    #[serde(default)]
    pub cursor: Option<Cursor>,
    /// The dock, when the client draws it itself ([`local`]).
    #[serde(default)]
    pub dock: Option<local::Dock>,
    /// The look the client's own parts take: with the first frame and when it changed.
    #[serde(default)]
    pub look: Option<Box<local::Look>>,
    /// The window the pointer drags, when the client moves it itself.
    #[serde(default)]
    pub moving: Option<local::Moving>,
    /// Where the other parts the client draws itself go ([`local::Part`]).
    #[serde(default)]
    pub slots: Vec<local::Slot>,
    /// What they show, those that changed.
    #[serde(default)]
    pub models: Vec<local::Model>,
    /// A new theme opens with this frame ([`local::Draws::reveal`]).
    #[serde(default)]
    pub reveal: Option<local::RevealModel>,
    /// Where the agent's pointer is ([`local::Draws::halo`]).
    #[serde(default)]
    pub agent_pointer: Option<AgentPointer>,
}

/// The agent's pointer: where it is, the event by its number, how long
/// ago it began and how long it has left when sent.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentPointer {
    pub pos: (f32, f32),
    pub event: u32,
    pub ago_ms: u32,
    pub left_ms: u32,
}

/// Server → client on the model channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // a frame goes as it is built and is read once: a box would allocate per frame
pub enum ToClient {
    Frame(Frame),
    /// The model stream packed with zstd (`takes.packed`): the bytes of one message.
    Packed(#[serde(with = "serde_bytes")] Vec<u8>),
}

/// Client → server on the model channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToServer {
    /// The client showed this frame: the server lays out the next one only
    /// now, so a screen gets no more frames than it can show and nothing
    /// is laid out while nothing changes.
    Shown { screen: String, serial: u64 },
    /// The client lost track of this screen's list ([`Mismatch`]): the
    /// next frame sends it whole.
    Resync { screen: String },
}

#[cfg(test)]
mod tests;
