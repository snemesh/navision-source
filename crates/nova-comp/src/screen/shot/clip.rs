// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture from a file onto the clipboard, owned by the compositor: the
//! markup editor (`nova-shot`) copies its result this way, and the copy
//! outlives the editor's window and process.

use super::*;
use std::path::Path;

/// Larger than any screenshot; a file past it is not a picture to paste.
const MAX_PNG: u64 = 128 << 20;

/// A file read for the clipboard: for the control socket's client.
pub(super) struct Loaded {
    /// Who hears that it is there: a control socket's client, or nobody
    /// (the thumbnail's «Копировать»).
    pub client: Option<u64>,
    pub clip: Result<Clip, String>,
}

impl NovaState {
    /// Read the PNG at `path` off the main thread, then put it on the
    /// clipboard; the client hears once it is there. `file`: the file
    /// stays, so it is offered as a file too.
    pub fn shot_copy_file(&mut self, client: u64, path: &str, text: Option<String>, file: bool) -> Result<(), String> {
        self.shot_copy(Some(client), path, text, file)
    }

    pub(super) fn shot_copy(&mut self, client: Option<u64>, path: &str, text: Option<String>, file: bool) -> Result<(), String> {
        let sender = self.shot.loaded.clone().ok_or("the clipboard is unavailable")?;
        let path = Path::new(path).to_owned();
        if !path.is_absolute() {
            return Err(format!("{}: the path must be absolute", path.display()));
        }
        nova_panic::spawn("nova-clipboard", move || {
            let clip = read_png(&path).map(|png| clip(png, text, file.then_some(path.as_path())));
            let _ = sender.send(Loaded { client, clip });
        })
            .map(|_| ())
            .map_err(|e| format!("copy_image: {e}"))
    }

    pub(super) fn shot_loaded(&mut self, loaded: Loaded) {
        let reply = match loaded.clip {
            Ok(clip) => {
                set_data_device_selection(&self.dh, &self.seat, clip.mime_types(), Arc::new(clip));
                Message::Ok
            }
            Err(message) => Message::Error { message },
        };
        match loaded.client {
            Some(client) => self.ipc_reply(client, reply),
            None => {
                if let Message::Error { message } = reply {
                    tracing::warn!(message, "screenshot: not copied");
                }
            }
        }
    }
}

/// What goes on the clipboard: the picture alone, or with words — then
/// also as HTML, and as the file when it stays (`text/uri-list`, one line
/// ended by CRLF as RFC 2483 asks).
fn clip(png: Vec<u8>, text: Option<String>, file: Option<&Path>) -> Clip {
    match text {
        Some(text) => Clip::Rich { html: html(&png, &text), png, text, uri: file.map(|f| format!("{}\r\n", nova_paths::uri::file_uri(f))) },
        None => Clip::Png(png),
    }
}

/// The picture and the text as HTML: documents and mail paste both.
fn html(png: &[u8], text: &str) -> String {
    use base64::Engine;
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let paragraphs: String = text.split("\n\n").filter(|p| !p.trim().is_empty()).map(|p| format!("<p>{}</p>", escape(p.trim()).replace('\n', "<br>"))).collect();
    format!("<img src=\"data:image/png;base64,{}\" alt=\"Снимок экрана\">{paragraphs}", base64::engine::general_purpose::STANDARD.encode(png))
}

/// The file's bytes when it is a PNG of a sane size. Only a regular file:
/// a device such as `/dev/zero` reports no length and never ends, a pipe
/// may never be written to; and no more than the limit is read even when
/// the file grows meanwhile.
fn read_png(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let shown = path.display();
    let file = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let meta = file.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown}: not a file"));
    }
    if meta.len() > MAX_PNG {
        return Err(format!("{shown}: too large for the clipboard"));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_PNG + 1).read_to_end(&mut bytes).map_err(|e| format!("{shown}: {e}"))?;
    if bytes.len() as u64 > MAX_PNG {
        return Err(format!("{shown}: too large for the clipboard"));
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(format!("{shown}: not a PNG"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_with_text_is_offered_three_ways() {
        let page = html(b"PNG", "Кнопка <съехала>.\nСильно.\n\nЕщё одно.");
        assert!(page.starts_with("<img src=\"data:image/png;base64,UE5H\""), "{page}");
        assert!(page.contains("<p>Кнопка &lt;съехала&gt;.<br>Сильно.</p><p>Ещё одно.</p>"), "{page}");
        let clip = Clip::Rich { png: b"PNG".to_vec(), text: "t".into(), html: page, uri: None };
        assert_eq!(clip.mime_types()[..2], ["image/png".to_string(), "text/html".to_string()]);
        assert_eq!(clip.bytes("image/png"), b"PNG");
        assert_eq!(clip.bytes("text/plain;charset=utf-8"), b"t");
        assert!(clip.bytes("text/html").starts_with(b"<img"));
    }

    /// «Копировать» in Разметка's AI card: one copy carries the picture,
    /// the prompt and the file, and each app pastes the type it can.
    #[test]
    fn the_answer_is_copied_with_the_picture_and_its_file() {
        let words = "Кнопка съехала.\n\nСнимок: /home/u/Снимки/a b.png".to_owned();
        let clip = clip(b"PNG".to_vec(), Some(words.clone()), Some(Path::new("/home/u/Снимки/a b.png")));
        let types = clip.mime_types();
        for mime in ["image/png", "text/html", "text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "text/uri-list"] {
            assert!(types.iter().any(|t| t == mime), "{mime} not offered: {types:?}");
        }
        assert_eq!(types[0], "image/png", "an image target takes the picture first");
        assert_eq!(clip.bytes("image/png"), b"PNG");
        assert_eq!(clip.bytes("image/jpeg"), b"PNG", "any image type gets the same picture");
        assert_eq!(clip.bytes("text/plain"), words.as_bytes());
        assert_eq!(clip.bytes("text/plain;charset=utf-8"), words.as_bytes());
        assert_eq!(clip.bytes("UTF8_STRING"), words.as_bytes());
        let page = String::from_utf8(clip.bytes("text/html").to_vec()).unwrap();
        assert!(page.starts_with("<img src=\"data:image/png;base64,UE5H\"") && page.contains("<p>Кнопка съехала.</p>"), "{page}");
        let uri = std::str::from_utf8(clip.bytes("text/uri-list")).unwrap();
        assert_eq!(uri, "file:///home/u/%D0%A1%D0%BD%D0%B8%D0%BC%D0%BA%D0%B8/a%20b.png\r\n");
        assert_eq!(nova_paths::uri::file_path(uri.trim_end()).as_deref(), Some(Path::new("/home/u/Снимки/a b.png")));
    }

    #[test]
    fn a_copy_made_only_for_the_clipboard_is_not_offered_as_a_file() {
        let clip = clip(b"PNG".to_vec(), Some("t".into()), None);
        assert!(!clip.mime_types().iter().any(|t| t == "text/uri-list"), "the file is gone once the clipboard has it");
        assert!(clip.mime_types().iter().any(|t| t == "text/plain"));
        let alone = super::clip(b"PNG".to_vec(), None, Some(Path::new("/a.png")));
        assert_eq!(alone.mime_types(), ["image/png"], "a picture without words stays a picture");
    }

    #[test]
    fn only_pngs_go_to_the_clipboard() {
        let dir = std::env::temp_dir().join(format!("nova-clip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        assert_eq!(read_png(&png).unwrap().len(), 12);
        let txt = dir.join("a.txt");
        std::fs::write(&txt, b"hello").unwrap();
        assert!(read_png(&txt).unwrap_err().contains("not a PNG"));
        assert!(read_png(&dir.join("none.png")).is_err());
        assert!(read_png(&dir).unwrap_err().contains("not a file"));
        assert!(read_png(Path::new("/dev/zero")).unwrap_err().contains("not a file"), "a device never ends");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
