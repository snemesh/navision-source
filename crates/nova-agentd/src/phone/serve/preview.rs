// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Placement v1 previews (docs/phone/b2-media-placement.md): a picture this scope may download, fitted into the edge the
//! phone asked for, as a PNG with its SHA-256. Made on the connection's thread, never the Hub's; one at a time; bounded
//! in pixels and bytes. Nothing is cached or written: the phone keeps what it showed by capability and hash.
use super::media_store::MediaStore;
use nova_phone::app::{media::{MediaError, MediaKind, Picture, PREVIEW_EDGE_MAX, PREVIEW_EDGE_MIN, PREVIEW_MAX}, Id};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

/// Pixels a picture may claim and still get a preview: a phone's largest photos (48 MP) fit. Decoding one holds its
/// straight RGBA (~200 MB at the bound), so previews are made one at a time (`ONE`), never one per connection.
const MAX_PIXELS: u64 = 50_000_000;
/// One preview decodes at a time: the owner's memory stays one picture's, however many connections ask.
static ONE: Mutex<()> = Mutex::new(());

/// The preview of `blob` in `scope`, or `None` when it is not a picture the owner draws (a document, a video, HEIC, a
/// picture over `MAX_PIXELS`, a preview over `PREVIEW_MAX`). NotFound: not this scope's capability.
pub(crate) fn preview(store: &MediaStore, scope: Id, blob: Id, edge: u16) -> Result<Option<Picture>, MediaError> {
    let manifest = store.resolve(scope, &[blob])?.pop().ok_or(MediaError::NotFound)?.2;
    if manifest.kind != MediaKind::Image { return Ok(None); }
    let length = u32::try_from(manifest.size).map_err(|_| MediaError::TooLarge)?;
    // `read` checks the file still has its manifest's size and never follows a link.
    let (_, bytes) = store.read(scope, blob, 0, length)?;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    Ok(picture(&bytes, edge))
}

/// `bytes` decoded (PNG, JPEG upright by its EXIF, WebP, GIF, SVG) and fitted into `edge` px on its longer side.
pub(crate) fn picture(bytes: &[u8], edge: u16) -> Option<Picture> {
    let (w, h, mut rgba) = nova_image::decode(bytes, MAX_PIXELS).ok()?;
    let side = f64::from(edge.clamp(PREVIEW_EDGE_MIN, PREVIEW_EDGE_MAX));
    let k = (side / f64::from(w.max(h))).min(1.0);
    let (tw, th) = (((f64::from(w) * k).round() as u32).max(1), ((f64::from(h) * k).round() as u32).max(1));
    let mut out = if (tw, th) == (w, h) { rgba } else {
        nova_image::premultiply(&mut rgba);
        let region = nova_image::Region { x: 0.0, y: 0.0, w: f64::from(w), h: f64::from(h) };
        let mut small = nova_image::resample(&rgba, w, h, region, tw, th);
        straighten(&mut small);
        small
    };
    out.truncate(tw as usize * th as usize * 4);
    let png = nova_image::encode_png(tw, th, &out).ok()?;
    if png.len() > PREVIEW_MAX { return None; }
    Some(Picture { width: u16::try_from(tw).ok()?, height: u16::try_from(th).ok()?, sha256: Sha256::digest(&png).into(), png })
}

/// Premultiplied pixels back to straight ones (a PNG is straight).
fn straighten(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a == 0 || a == 255 { continue; }
        for c in &mut p[..3] { *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_phone::app::media::Manifest;

    fn png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % 251) as u8, 120, 200, alpha]).collect();
        nova_image::encode_png(w, h, &rgba).unwrap()
    }

    #[test]
    fn a_big_picture_is_fitted_into_the_edge_and_its_hash_is_of_its_bytes() {
        let p = picture(&png(1200, 800, 255), 256).unwrap();
        assert_eq!((p.width, p.height), (256, 171));
        assert_eq!(p.sha256, <[u8; 32]>::from(Sha256::digest(&p.png)));
        let (w, h, _) = nova_image::decode(&p.png, 1 << 20).unwrap();
        assert_eq!((w, h), (256, 171), "the PNG is the size it says");
        assert!(p.png.len() <= PREVIEW_MAX);
    }

    #[test]
    fn a_small_picture_keeps_its_size_and_the_edge_is_clamped_to_the_contract() {
        let p = picture(&png(40, 20, 255), 512).unwrap();
        assert_eq!((p.width, p.height), (40, 20), "never enlarged");
        let p = picture(&png(2000, 1000, 255), 4000).unwrap();
        assert_eq!(p.width, PREVIEW_EDGE_MAX, "an edge over the bound is the bound");
        let p = picture(&png(2000, 1000, 255), 1).unwrap();
        assert_eq!(p.width, PREVIEW_EDGE_MIN);
    }

    #[test]
    fn a_translucent_picture_stays_straight() {
        let p = picture(&png(600, 600, 128), 64).unwrap();
        let (_, _, rgba) = nova_image::decode(&p.png, 1 << 20).unwrap();
        let px = &rgba[(32 * 64 + 32) * 4..][..4];
        assert!((126..=130).contains(&px[3]), "alpha kept: {px:?}");
        assert!((115..=125).contains(&px[1]) && (195..=205).contains(&px[2]), "colour not darkened by premultiplying: {px:?}");
    }

    /// The client's scenarios (docs/phone/evidence/placement-v1/): each source, the edge asked and what the owner answers.
    #[test]
    #[ignore = "writes the client's scenario pictures: NOVA_PLACEMENT_EVIDENCE=<dir>"]
    fn record_client_scenarios() {
        let Ok(dir) = std::env::var("NOVA_PLACEMENT_EVIDENCE") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let cases: [(&str, Vec<u8>, u16); 6] = [("photo-1600x1200.png", png(1600, 1200, 255), 256), ("shot-900x300.png", png(900, 300, 255), 256),
            ("tall-300x900.png", png(300, 900, 255), 128), ("small-40x20.png", png(40, 20, 255), 256),
            ("translucent-600x600.png", png(600, 600, 128), 64), ("plan.pdf", b"%PDF-1.7 not a picture".to_vec(), 256)];
        let mut rows = Vec::new();
        for (name, bytes, edge) in cases {
            std::fs::write(dir.join(name), &bytes).unwrap();
            let src = hex(&<[u8; 32]>::from(Sha256::digest(&bytes)));
            rows.push(match picture(&bytes, edge) {
                Some(p) => {
                    let out = format!("preview-{edge}-{name}").replace(".pdf", ".png");
                    std::fs::write(dir.join(&out), &p.png).unwrap();
                    serde_json::json!({"source": name, "source_sha256": src, "edge": edge, "preview": out, "width": p.width, "height": p.height,
                        "png_bytes": p.png.len(), "sha256": hex(&p.sha256)})
                }
                None => serde_json::json!({"source": name, "source_sha256": src, "edge": edge, "preview": null}),
            });
        }
        std::fs::write(dir.join("scenarios.json"), serde_json::to_string_pretty(&rows).unwrap() + "\n").unwrap();
    }

    #[test]
    fn not_a_picture_has_no_preview_and_another_scope_gets_not_found() {
        assert_eq!(picture(b"%PDF-1.7 not a picture", 128), None);
        let d = std::env::temp_dir().join(format!("nova-phone-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = MediaStore::open(d.join("media"), true).unwrap();
        let (shot, doc) = (d.join("shot.png"), d.join("plan.pdf"));
        std::fs::write(&shot, png(300, 100, 255)).unwrap();
        std::fs::write(&doc, b"%PDF").unwrap();
        let m = |name: &str, kind, size| Manifest { name: name.into(), kind, size, sha256: [1; 32] };
        store.publish([7; 32], [1; 32], shot.clone(), &m("shot.png", MediaKind::Image, shot.metadata().unwrap().len())).unwrap();
        store.publish([7; 32], [2; 32], doc, &m("plan.pdf", MediaKind::File, 4)).unwrap();
        let p = preview(&store, [7; 32], [1; 32], 100).unwrap().unwrap();
        assert_eq!((p.width, p.height), (100, 33));
        assert_eq!(preview(&store, [7; 32], [2; 32], 100), Ok(None), "a document is never decoded");
        assert_eq!(preview(&store, [8; 32], [1; 32], 100), Err(MediaError::NotFound), "a capability of another scope");
        std::fs::write(&shot, b"changed").unwrap();
        assert_eq!(preview(&store, [7; 32], [1; 32], 100), Err(MediaError::Storage), "a file changed since its offer is not drawn");
        let _ = std::fs::remove_dir_all(&d);
    }
}
