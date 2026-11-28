// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Content-addressed blobs: icons, fonts, wallpapers and pictures the
//! interface shows. The model names a blob by the hash of its bytes; the
//! client asks for one it does not have and keeps it in a bounded cache on
//! disk, so a reconnect sends only what changed and an icon is sent once
//! however many windows show it.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A blob by the BLAKE3 hash of its bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlobId(#[serde(with = "serde_bytes")] pub [u8; 32]);

impl BlobId {
    /// The id of these bytes.
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// Whether `bytes` are this blob: the client checks what it receives
    /// before it caches it.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        Self::of(bytes) == *self
    }

    /// Lowercase hex, a file name in the client's cache.
    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobId({}…)", &self.hex()[..12])
    }
}

/// Client → server on the blob channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Want {
    Blobs(Vec<BlobId>),
}

/// Server → client on the blob channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blob {
    Bytes {
        id: BlobId,
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// The server no longer has it (the model changed since it was named).
    Missing(BlobId),
    /// Part `part` of `of` of a blob too big for one message, named by the
    /// hash of the whole (only to a client that joins them).
    Part {
        hash: BlobId,
        part: u32,
        of: u32,
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn the_id_is_the_hash_of_the_bytes() {
        let id = BlobId::of(b"icon");
        assert!(id.matches(b"icon"));
        assert!(!id.matches(b"icon!"));
        assert_ne!(id, BlobId::of(b"other"));
        assert_eq!(id.hex().len(), 64);
    }

    #[test]
    fn a_blob_crosses_the_wire_as_bytes() {
        let blob = Blob::Bytes { id: BlobId::of(b"x"), bytes: vec![1; 300] };
        let bytes = wire::encode(&blob).unwrap();
        assert!(bytes.len() < 300 + 64, "{}", bytes.len());
        assert_eq!(wire::decode::<Blob>(&bytes).unwrap(), blob);
        let want = Want::Blobs(vec![BlobId::of(b"a")]);
        assert_eq!(wire::decode::<Want>(&wire::encode(&want).unwrap()).unwrap(), want);
    }

    // T15: a blob too big for one message goes in parts (`Blob::Part`), each
    // named by the hash of the whole blob, its number and how many there
    // are. Looked at on the wire, so that this builds before and after the
    // variant is added.

    /// `Blob::Part` as the wire has it.
    #[derive(Debug, Serialize)]
    enum PartMsg {
        Part {
            hash: BlobId,
            part: u32,
            of: u32,
            #[serde(with = "serde_bytes")]
            bytes: Vec<u8>,
        },
    }

    /// `Blob` as it was before T15: what an older client reads.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum BlobBefore {
        Bytes {
            id: BlobId,
            #[serde(with = "serde_bytes")]
            bytes: Vec<u8>,
        },
        Missing(BlobId),
    }

    #[test]
    fn a_big_blob_goes_in_parts_each_a_byte_string() {
        let whole: Vec<u8> = (0..900_u32).map(|i| (i % 253) as u8).collect();
        let hash = BlobId::of(&whole);
        for (n, chunk) in whole.chunks(300).enumerate() {
            let sent = PartMsg::Part { hash, part: n as u32, of: 3, bytes: chunk.to_vec() };
            let bytes = wire::encode(&sent).unwrap();
            let blob: Blob = wire::decode(&bytes).unwrap_or_else(|e| panic!("this build has Blob::Part {{ hash, part, of, bytes }}: {e}"));
            assert_eq!(wire::encode(&blob).unwrap(), bytes, "goes on as it came: {sent:?}");
            assert!(bytes.len() < chunk.len() + 64 + 16, "bytes are not an array of numbers: {}", bytes.len());
            // Not a lenient list: an older client cannot read the message
            // at all, so parts go only to a client that joins them.
            assert!(wire::decode::<BlobBefore>(&bytes).is_err(), "an older client cannot read a part");
        }
        for blob in [Blob::Bytes { id: hash, bytes: whole.clone() }, Blob::Missing(hash)] {
            let bytes = wire::encode(&blob).unwrap();
            let old: BlobBefore = wire::decode(&bytes).unwrap_or_else(|e| panic!("an older client reads {blob:?}: {e}"));
            assert_eq!(wire::encode(&old).unwrap(), bytes, "keeps its shape");
        }
    }
}
