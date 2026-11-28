// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tray icons into pixels: the icon name when it leads to a file of the
//! icon themes ([`lookup`], [`theme`], [`raster`]), else the program's own
//! pictures ([`pixmap`]). An icon that draws nothing counts as none.

mod cache;
pub mod lookup;
pub mod pixmap;
pub mod raster;
pub mod theme;

use crate::tray::{Decode, Look};
use lookup::Lookup;
use nova_tray::Pixels;
use resvg::tiny_skia::Pixmap;

/// The real decoder.
pub struct Icons {
    lookup: Lookup,
    /// What symbolic icons are drawn in.
    ink: Option<[u8; 3]>,
}

impl Icons {
    pub fn new(lookup: Lookup) -> Self {
        Self { lookup, ink: None }
    }
}

impl Decode for Icons {
    fn decode(&mut self, look: &Look, px: u32) -> Option<Pixels> {
        let named = || {
            let path = self.lookup.find(&look.name, &look.theme_path, px)?;
            let drawn = raster::file(&path, px);
            if drawn.is_none() {
                tracing::debug!(path = %path.display(), "an icon file draws nothing");
            }
            drawn
        };
        let found = (!look.name.is_empty()).then(named).flatten();
        let inked = found.is_some() && look.symbolic();
        let mut pixmap = found.or_else(|| pixmap::draw(&look.pixmaps, px))?;
        if let Some(ink) = self.ink.filter(|_| inked) {
            recolor(pixmap.data_mut(), ink);
        }
        pixels(pixmap)
    }

    fn set_ink(&mut self, ink: Option<[u8; 3]>) {
        self.ink = ink;
    }
}

/// A one-colour picture in `ink`, its shape (alpha) kept: premultiplied RGBA.
fn recolor(rgba: &mut [u8], [r, g, b]: [u8; 3]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u16;
        px[0] = (r as u16 * a / 255) as u8;
        px[1] = (g as u16 * a / 255) as u8;
        px[2] = (b as u16 * a / 255) as u8;
    }
}

fn pixels(pixmap: Pixmap) -> Option<Pixels> {
    let size = pixmap.width();
    Pixels::new(size, pixmap.take())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::RawPixmap;

    #[test]
    fn a_name_wins_when_found_else_the_pixmap() {
        let root = std::env::temp_dir().join(format!("nova-trayd-icons-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#00FF00"/></svg>"##;
        std::fs::write(root.join("green.svg"), svg).unwrap();
        let mut icons = Icons::new(Lookup::new(Vec::new(), Vec::new(), vec![root.clone()]));
        let red = RawPixmap { width: 2, height: 2, argb: [255u8, 255, 0, 0].repeat(4) };
        let look = Look { name: "green".into(), pixmaps: vec![red.clone()], theme_path: String::new() };
        let got = icons.decode(&look, 4).unwrap();
        assert_eq!((got.size, &got.rgba[..4]), (4, &[0, 255, 0, 255][..]));
        let look = Look { name: "missing".into(), ..look };
        assert_eq!(&icons.decode(&look, 4).unwrap().rgba[..4], &[255, 0, 0, 255]);
        let look = Look { name: String::new(), pixmaps: vec![RawPixmap { width: 1, height: 1, argb: vec![0, 9, 9, 9] }], ..look };
        assert_eq!(icons.decode(&look, 4), None, "a transparent picture is none");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn symbolic_icons_take_the_ink_and_keep_their_shape() {
        let root = std::env::temp_dir().join(format!("nova-trayd-ink-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let grey = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="4" fill="#2e3436"/></svg>"##;
        std::fs::write(root.join("wifi-symbolic.svg"), grey).unwrap();
        std::fs::write(root.join("wifi.svg"), grey).unwrap();
        let mut icons = Icons::new(Lookup::new(Vec::new(), Vec::new(), vec![root.clone()]));
        icons.set_ink(Some([255, 255, 255]));
        let look = |name: &str| Look { name: name.into(), ..Default::default() };
        let got = icons.decode(&look("wifi-symbolic"), 4).unwrap();
        assert_eq!(&got.rgba[..4], &[255, 255, 255, 255], "drawn in the ink");
        assert_eq!(got.rgba[got.rgba.len() - 1], 0, "the empty half stays empty");
        assert_eq!(&icons.decode(&look("wifi"), 4).unwrap().rgba[..4], &[0x2e, 0x34, 0x36, 255], "a coloured icon keeps its colours");
        let mut half = vec![10, 20, 30, 128];
        recolor(&mut half, [255, 0, 255]);
        assert_eq!(half, [128, 0, 128, 128], "premultiplied");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
