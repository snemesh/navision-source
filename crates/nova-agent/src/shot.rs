// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pictures a tool call gave back — an MCP tool's `image` content (NovaOS's
//! `screenshot`, a browser's shot), whichever CLI ran it — as the chat
//! keeps them: files beside the session's journal ([`Event::Shots`]).
//!
//! The CLI hands them over inline, base64 in the tool's result. The
//! adapter reads them here into bytes ([`of_blocks`]); the service writes
//! the bytes out before it journals the event, so the journal holds only
//! paths and never base64 (the bytes are never serialized at all).
//!
//! [`Event::Shots`]: crate::Event::Shots

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One picture a tool gave back.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Shot {
    /// The file it is kept in: empty until the service wrote it.
    #[serde(default)]
    pub path: String,
    /// One of [`crate::PICTURE_TYPES`], told by the bytes themselves.
    #[serde(default)]
    pub media_type: String,
    /// Its bytes as the tool gave them, until the service writes them out.
    /// Never journaled, never sent to a window.
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

/// The most bytes one picture may decode to; a larger one is left out.
///
/// - Why: a tool's result is read whole into memory; a shot of a 4K screen
///   as PNG is a few MB.
/// - What it cuts: a picture past it is not kept for the chat (the agent
///   still saw it); a line in the log says so.
/// - Who sees it: the user, as a shot missing from the chat.
pub const SHOT_BYTES_MAX: usize = 24 << 20;

/// The pictures among the blocks of a tool's result: Claude's
/// `{"type":"image","source":{"type":"base64","media_type","data"}}`, MCP's
/// `{"type":"image","data","mimeType"}`. Only pictures the agents take
/// (PNG, JPEG, WebP, GIF, told by their first bytes); anything else, or
/// what does not decode, is left out.
pub fn of_blocks(content: &Value) -> Vec<Shot> {
    let Some(blocks) = content.as_array() else { return Vec::new() };
    blocks.iter().filter(|b| b["type"].as_str() == Some("image")).filter_map(picture).collect()
}

fn picture(block: &Value) -> Option<Shot> {
    let data = block["source"]["data"].as_str().or_else(|| block["data"].as_str())?;
    // base64 grows by a third: a longer text decodes past the limit.
    if data.len() / 4 * 3 > SHOT_BYTES_MAX {
        tracing::info!(bytes = data.len(), "a tool's picture is too big to keep for the chat");
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()?;
    let media_type = crate::sniff(&bytes)?;
    Some(Shot { path: String::new(), media_type: media_type.into(), bytes })
}

/// The shots' event for tool call `id`, when its result had any.
pub fn event(id: &str, content: &Value) -> Option<crate::Event> {
    let shots = of_blocks(content);
    (!shots.is_empty()).then(|| crate::Event::Shots { id: id.into(), shots })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PNG: [u8; 12] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn pictures_are_read_from_both_shapes_and_nothing_else() {
        let content = json!([
            {"type": "text", "text": "Window 12, 1280×720"},
            {"type": "image", "data": b64(&PNG), "mimeType": "image/png"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b64(&[0xFF, 0xD8, 0xFF, 1])}},
            {"type": "image", "data": b64(b"not a picture"), "mimeType": "image/png"},
            {"type": "image", "data": "%%%"},
        ]);
        let shots = of_blocks(&content);
        let kinds: Vec<&str> = shots.iter().map(|s| s.media_type.as_str()).collect();
        assert_eq!(kinds, ["image/png", "image/jpeg"], "told by their bytes; the rest left out");
        assert_eq!(shots[0].bytes, PNG);
        assert!(of_blocks(&json!("only text")).is_empty());
        assert_eq!(event("t1", &json!([])), None);
    }

    #[test]
    fn the_bytes_are_never_written_out() {
        let shot = Shot { path: "/s/7/shots/t1-1.png".into(), media_type: "image/png".into(), bytes: PNG.to_vec() };
        let line = serde_json::to_string(&crate::Event::Shots { id: "t1".into(), shots: vec![shot] }).unwrap();
        assert!(!line.contains("bytes") && !line.contains(&b64(&PNG)), "{line}");
        let back: crate::Event = serde_json::from_str(&line).unwrap();
        let crate::Event::Shots { shots, .. } = back else { panic!() };
        assert_eq!((shots[0].path.as_str(), shots[0].bytes.len()), ("/s/7/shots/t1-1.png", 0));
    }
}
