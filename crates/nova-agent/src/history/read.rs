// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The two ends of a session file as JSON lines: the start, where a
//! session says where and how it began, and the end, where it keeps its
//! latest name. The middle — a session of hours, hundreds of megabytes —
//! is never read.

use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

/// How much of each end is read: 64 KiB, as Claude Code's own session
/// list reads (head and tail, `listSessions`), so we name a session as it
/// does.
/// - Why: a session file grows for as long as it runs (2.7 GB over 486
///   sessions here); reading whole files to list them would read gigabytes.
/// - What it cuts: a first message past the first 64 KiB (a session that
///   began with a huge paste) is not found; its title falls back to the
///   name or the last prompt kept at the end, else the session shows
///   without one. Nothing is lost: it still lists and continues.
/// - Big work: the cost is two reads per changed file whatever its size.
/// - Who sees it: the user, as a session without a title in the sidebar.
pub const END: u64 = 64 * 1024;

/// The JSON lines whole in the first [`END`] bytes of `path`.
pub fn head(path: &Path) -> Vec<Value> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    let mut buf = Vec::new();
    // A byte past the window tells a file of exactly [`END`] bytes, all in,
    // from a longer one.
    if (&mut f).take(END + 1).read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    // The last line may be cut by the window: only lines that end count,
    // unless the whole file is in.
    let whole = (buf.len() as u64) <= END;
    buf.truncate(END as usize);
    lines(&buf, !whole)
}

/// The JSON lines whole in the last [`END`] bytes of `path`, in order.
pub fn tail(path: &Path) -> Vec<Value> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    let Ok(len) = f.seek(SeekFrom::End(0)) else { return Vec::new() };
    let from = len.saturating_sub(END);
    // The byte before the window too: whether the window starts a line.
    if f.seek(SeekFrom::Start(from.saturating_sub(1))).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    // A window that starts mid-file starts mid-line, unless the byte before
    // it ends one: the piece up to the first line break is dropped.
    let start = if from > 0 { buf.iter().position(|&b| b == b'\n').map_or(buf.len(), |i| i + 1) } else { 0 };
    lines(&buf[start..], false)
}

/// Every line of `reader` that is text, in order: a line that is not UTF-8
/// (a byte broken on the disk) is passed over, not the end of the rest. A
/// read that fails ends them: what follows cannot be read.
pub fn stream(reader: impl Read) -> impl Iterator<Item = String> {
    BufReader::new(reader).split(b'\n').map_while(Result::ok).filter_map(|mut l| {
        if l.last() == Some(&b'\r') {
            l.pop();
        }
        String::from_utf8(l).ok()
    })
}

/// The lines of `buf` that read as JSON; `cut_last`: the bytes after the
/// last line break are a piece, not a line.
fn lines(buf: &[u8], cut_last: bool) -> Vec<Value> {
    let end = if cut_last { buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1) } else { buf.len() };
    buf[..end].split(|&b| b == b'\n').filter(|l| !l.is_empty()).filter_map(|l| serde_json::from_slice(l).ok()).collect()
}

/// `v[key]` as text.
pub fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_keep_whole_lines_only_and_skip_what_is_not_json() {
        let dir = std::env::temp_dir().join(format!("nova-history-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.jsonl");
        std::fs::write(&small, "{\"a\":1}\nnot json\n{\"a\":2}").unwrap();
        assert_eq!(head(&small).len(), 2, "a file shorter than the window is all in, its last line too");
        assert_eq!(tail(&small).len(), 2);
        let big = dir.join("big.jsonl");
        let filler = format!("{{\"pad\":\"{}\"}}\n", "x".repeat(1000));
        let mut body = String::from("{\"first\":true}\n");
        while (body.len() as u64) < 3 * END {
            body.push_str(&filler);
        }
        body.push_str("{\"last\":true}\n");
        std::fs::write(&big, &body).unwrap();
        let h = head(&big);
        assert!(h[0]["first"].as_bool().unwrap() && h.iter().all(|v| v.get("last").is_none()));
        let t = tail(&big);
        assert!(t.last().unwrap()["last"].as_bool().unwrap() && t.iter().all(|v| v.get("first").is_none()));
        assert!(t.iter().all(|v| v.get("pad").is_none_or(|p| p.as_str().unwrap().len() == 1000)), "the cut line at the window's start is dropped");
        assert!(head(&dir.join("missing")).is_empty() && tail(&dir.join("missing")).is_empty());
        // #493: a file of exactly the window, no line break at its end, is all in.
        let exact = dir.join("exact.jsonl");
        let last = "{\"last\":true}";
        let mut body = String::from("{\"first\":true}\n");
        body.push_str(&format!("{{\"pad\":\"{}\"}}\n", "x".repeat(END as usize - body.len() - last.len() - 11)));
        body.push_str(last);
        assert_eq!(body.len() as u64, END);
        std::fs::write(&exact, &body).unwrap();
        assert!(head(&exact).last().unwrap()["last"].as_bool().unwrap(), "the last line of a file the window holds whole");
        // #493: a window that starts right at a line keeps that line.
        let edge = dir.join("edge.jsonl");
        let tail_part = format!("{{\"name\":\"{}\"}}\n", "n".repeat(END as usize - 12));
        assert_eq!(tail_part.len() as u64, END);
        std::fs::write(&edge, format!("{{\"a\":1}}\n{tail_part}")).unwrap();
        assert_eq!(stream(&b"a\r\n\xff\xfe\nb"[..]).collect::<Vec<_>>(), ["a", "b"], "a line that is no UTF-8 is passed over");
        assert!(tail(&edge).first().is_some_and(|v| v.get("name").is_some()), "the line the window starts with");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
