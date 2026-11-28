// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;

/// A PDF of `pages` (MediaBox width, height, Rotate), each with its left
/// half red, its xref counted as written.
fn pdf(pages: &[(u32, u32, u32)]) -> Vec<u8> {
    let n = pages.len();
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
    for (i, (w, h, rotate)) in pages.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Rotate {rotate} /Contents {} 0 R >>", 4 + 2 * i));
        let draw = format!("1 0 0 rg 0 0 {} {h} re f", w / 2);
        objs.push(format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for a in at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

fn px(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    rgba[i..i + 4].try_into().unwrap()
}

#[test]
fn pages_are_counted_sized_and_drawn_in_any_part() {
    let doc = open(Arc::new(pdf(&[(200, 100, 0), (300, 400, 90)])), "").unwrap();
    assert_eq!(doc.pages(), 2);
    assert_eq!(doc.size(0), Some((200.0, 100.0)));
    assert_eq!(doc.size(1), Some((400.0, 300.0)), "turned a quarter: width and height trade");
    assert_eq!(doc.size(2), None);
    let (w, h, rgba) = page(&*doc, 0, 2.0).unwrap();
    assert_eq!((w, h), (400, 200));
    assert_eq!(px(&rgba, w, 20, 100), [255, 0, 0, 255], "the red half");
    assert_eq!(px(&rgba, w, 380, 100), [255, 255, 255, 255], "white paper");
    // Only the right half, zoomed: all paper.
    let right = doc.draw(0, Area { x: 100.0, y: 0.0, w: 100.0, h: 100.0 }, 50, 50).unwrap();
    assert!(right.chunks(4).all(|p| p == [255, 255, 255, 255]));
    assert!(doc.draw(0, Area { x: 0.0, y: 0.0, w: 10.0, h: 10.0 }, 0, 10).is_none());
}

#[test]
fn locked_files_open_as_they_can_and_others_say_why_not() {
    let read = |name: &str| Arc::new(std::fs::read(format!("{}/testdata/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap());
    // Locked against printing only (an empty user password), as bank statements are.
    let doc = open(read("locked-for-print.pdf"), "").unwrap();
    assert_eq!(doc.pages(), 1);
    assert_eq!(open(read("password-secret.pdf"), "").err(), Some(OpenError::Password));
    assert_eq!(open(read("password-secret.pdf"), "wrong").err(), Some(OpenError::Password));
    assert_eq!(open(read("password-secret.pdf"), "secret").unwrap().pages(), 1);
    assert_eq!(open(Arc::new(b"hello".to_vec()), "").err(), Some(OpenError::Broken));
    assert!(is_pdf(b"%PDF-1.7\n") && is_pdf(b"\xef\xbb\xbf%PDF-1.4") && !is_pdf(b"hello"));
}
