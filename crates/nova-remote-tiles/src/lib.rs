// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's pixels as tiles and back, for Remote Navision
//! (`docs/REMOTE.md`): the server turns each commit of a foreign window
//! (Chrome, GTK, an X11 program) into [`Tile`]s of
//! [`nova_remote_protocol::surface`], and the client applies them to its
//! copy of the window. Pure code: no networking, no Wayland, no GPU; the
//! server's adapter hands it the `wl_shm` bytes and the commit's damage.
//!
//! What the server side ([`Encoder`]) does with a commit:
//!
//! 1. The damage is snapped to the grid of [`TILE`]-sized tiles; nothing
//!    outside it is looked at.
//! 2. Each row of a tile is hashed (xxh3, one hash per 64-pixel row
//!    segment), and a tile whose rows hash as the client's copy does is not
//!    sent at all: a program that redraws a whole window to blink a cursor
//!    costs one tile. The encoder keeps only these hashes and the same of
//!    the window's pixel columns (step 3), 1/16 of the window's bytes,
//!    never a second copy of its pixels.
//! 3. For each damaged rectangle (and for the whole damage when its tiles
//!    fill one rectangle) it looks for a move of its content against the
//!    client's copy, as scrolling is: first up or down by the rows' hashes,
//!    then sideways by the columns' hashes. A row (or column) whose hash
//!    appears once in the old ones votes for its shift. The best shift is
//!    taken only if it leaves fewer tiles to send ([`Tile::Moved`]); a
//!    rectangle reaching a tile an earlier move reached is left alone.
//! 4. A tile of one colour goes as [`Tile::Solid`]; neighbours in a row are
//!    joined into one rectangle, and pixel runs are compressed with zstd or
//!    LZ4 (raw when that does not help), on several threads if allowed.
//! 5. The tiles are cut into batches of at most
//!    [`nova_remote_protocol::surface::BATCH_BYTES`].
//!
//! Where this comes from: per-row hashes to find scrolling are xpra's
//! (`xpra/server/window/motion.pyx`, which matches row CRCs between frames),
//! diffing a shared-memory buffer against what the other side has and
//! compressing the changes with LZ4 or zstd is what waypipe does for
//! `wl_shm` (`shadow.c`), and solid rectangles and 64-pixel tiles are VNC's
//! (Hextile, Tight). The difference: only hashes are kept, not a shadow copy.

mod apply;
mod encode;
mod frame;
#[cfg(feature = "h264-test")]
pub mod h264;
mod hash;
mod pack;
mod scroll;

pub use apply::{ApplyError, Canvas, FrameDecoder, StreamState};
pub use encode::{Commit, Config, Encoder, Stats};
pub use frame::{Frame, FrameError};
pub use pack::Codec;
pub use nova_remote_protocol::surface::{Encoding, Rect, Tile, TILE};
