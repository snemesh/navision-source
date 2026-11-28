// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A `multipart/form-data` body: text fields and one file, as uploads of a
//! voice sample take them. The boundary is drawn so it cannot be inside
//! the file.

/// A body being built.
pub struct Form {
    boundary: String,
    body: Vec<u8>,
}

impl Form {
    /// A form whose boundary is not in `file` (the data it will carry).
    pub fn new(file: &[u8]) -> Self {
        let mut seed = std::process::id() as u64 ^ 0x9E37_79B9_7F4A_7C15;
        loop {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let boundary = format!("nova-voxd-{seed:016x}");
            if !file.windows(boundary.len()).any(|w| w == boundary.as_bytes()) {
                return Self { boundary, body: Vec::new() };
            }
        }
    }

    pub fn text(mut self, name: &str, value: &str) -> Self {
        self.body.extend_from_slice(format!("--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n", self.boundary, quote(name)).as_bytes());
        self.body.extend_from_slice(value.as_bytes());
        self.body.extend_from_slice(b"\r\n");
        self
    }

    pub fn file(mut self, name: &str, filename: &str, content_type: &str, data: &[u8]) -> Self {
        self.body.extend_from_slice(
            format!("--{}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {content_type}\r\n\r\n", self.boundary, quote(name), quote(filename)).as_bytes(),
        );
        self.body.extend_from_slice(data);
        self.body.extend_from_slice(b"\r\n");
        self
    }

    /// The body's `Content-Type`, and the body.
    pub fn finish(mut self) -> (String, Vec<u8>) {
        self.body.extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        (format!("multipart/form-data; boundary={}", self.boundary), self.body)
    }
}

/// A name inside quotes: quotes, backslashes and line breaks would break out.
fn quote(name: &str) -> String {
    name.chars().map(|c| if matches!(c, '"' | '\\' | '\r' | '\n') { '_' } else { c }).collect()
}

/// The type of an audio file by its extension.
pub fn audio_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("m4a" | "aac") => "audio/mp4",
        Some("webm") => "audio/webm",
        _ => "audio/wav",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_carries_its_fields_and_file_between_boundaries() {
        let data = b"RIFF\x00\x01data";
        let (kind, body) = Form::new(data).text("name", "Мой \"голос\"").file("file", "sample.wav", "audio/wav", data).finish();
        let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nМой \"голос\"\r\n")), "{text}");
        assert!(text.contains("name=\"file\"; filename=\"sample.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF"), "{text}");
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
        assert!(body.windows(data.len()).any(|w| w == data), "the file as it is");
        assert_eq!(quote("a\"b\r\nc"), "a_b__c");
        assert_eq!((audio_type("x.MP3".as_ref()), audio_type("x.wav".as_ref()), audio_type("x".as_ref())), ("audio/mpeg", "audio/wav", "audio/wav"));
    }
}
