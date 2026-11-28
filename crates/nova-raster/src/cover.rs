// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the Mac sets a string with the very face NovaOS does: Remote
//! Navision's bundle carries NovaOS's families (Inter, JetBrains Mono, the
//! same release), and a letter none of their faces has the Mac draws in a
//! font of its own, of another width and look. A sender checks each
//! `Prim::Text` against the file of the face the Mac takes for its
//! `TextStyle` (family, weight, upright or italic); a string with a letter
//! not in it goes as pixels instead, rasterized here.

use crate::text::TextShaper;
use cosmic_text::{
    fontdb,
    skrifa::{FontRef, MetadataProvider},
};
use nova_paint::{Bitmap, TextStyle};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
};

/// The families Remote Navision's bundle carries: what the Mac sets text with.
pub const BUNDLE_UI: &str = "Inter";
pub const BUNDLE_MONO: &str = "JetBrains Mono";

/// Answers kept per face; past it that face's are forgotten whole (a
/// terminal's lines are many and never come again).
const KEPT: usize = 8192;

/// The widest or tallest picture of a line, in pixels: past the Mac's GPU.
const MAX_PX: i32 = 8192;

/// One face the bundle carries: its file and the style the Mac sets with it.
#[derive(Clone, Debug)]
pub struct Face {
    pub file: PathBuf,
    pub mono: bool,
    pub weight: u16,
    pub italic: bool,
}

/// A face file of the system, as the scan found it.
struct SystemFace {
    file: PathBuf,
    families: Vec<String>,
    weight: u16,
    italic: bool,
}

/// How many times this process read the system's fonts.
static SCANS: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
thread_local! {
    /// How many warnings this thread's covers said: the tests count them
    /// here, not through `tracing`, whose call sites another test's thread
    /// may have met first with no subscriber (and then this one's are lost).
    static SAID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// One warning more of this thread's covers (counted for the tests only).
fn said() {
    #[cfg(test)]
    SAID.with(|s| s.set(s.get() + 1));
}

/// The system's face files, read once per process: reading them takes
/// long, and each window's first line would wait for it.
fn system_faces() -> &'static [SystemFace] {
    static FACES: OnceLock<Vec<SystemFace>> = OnceLock::new();
    FACES.get_or_init(|| {
        SCANS.fetch_add(1, Ordering::Relaxed);
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db.faces()
            .filter_map(|face| {
                let file = match &face.source {
                    fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path.clone(),
                    fontdb::Source::Binary(_) => return None,
                };
                let families = face.families.iter().map(|(name, _)| name.clone()).collect();
                Some(SystemFace { file, families, weight: face.weight.0, italic: face.style != fontdb::Style::Normal })
            })
            .collect()
    })
}

/// How many times this process read the system's fonts: once at most.
pub fn system_scans() -> u64 {
    SCANS.load(Ordering::Relaxed)
}

/// The faces the Mac sets text with, and what was found of strings.
pub struct Cover {
    faces: Vec<Face>,
    checked: u64,
    /// Each face's file as read, by its place in `faces`; `None`: it does
    /// not read (said once).
    files: HashMap<usize, Option<Vec<u8>>>,
    /// The answer for each string, by face.
    known: HashMap<usize, HashMap<String, bool>>,
    /// No face for a style was said.
    said_none: bool,
}

impl Cover {
    /// The system's faces of `ui_family` and `mono_family`: the families
    /// the bundle carries, of the same release.
    pub fn new(ui_family: &str, mono_family: &str) -> Self {
        let of = |face: &SystemFace, family: &str| face.families.iter().any(|name| name.eq_ignore_ascii_case(family));
        let faces: Vec<Face> = system_faces()
            .iter()
            .filter_map(|face| {
                let mono = if of(face, mono_family) {
                    true
                } else if of(face, ui_family) {
                    false
                } else {
                    return None;
                };
                Some(Face { file: face.file.clone(), mono, weight: face.weight, italic: face.italic })
            })
            .collect();
        for (family, mono) in [(ui_family, false), (mono_family, true)] {
            if !faces.iter().any(|f| f.mono == mono) {
                tracing::warn!(family, "no face of the bundle's family on this system: its coverage is unknown, its text goes as text");
                said();
            }
        }
        Self::of(faces)
    }

    /// These faces only.
    pub fn of(faces: Vec<Face>) -> Self {
        Self { faces, checked: 0, files: HashMap::new(), known: HashMap::new(), said_none: false }
    }

    /// The place in `faces` of the one the Mac sets `style` with: of its
    /// family, italic or upright as it is (the other when the family has
    /// none such), nearest its weight (the heavier on a tie from 400 up).
    fn pick(&self, style: &TextStyle) -> Option<usize> {
        let family = || self.faces.iter().enumerate().filter(|(_, f)| f.mono == style.mono);
        let slanted = family().any(|(_, f)| f.italic == style.italic);
        let want = style.weight;
        family()
            .filter(|(_, f)| !slanted || f.italic == style.italic)
            .min_by_key(|(_, f)| (f.weight.abs_diff(want), if want >= 400 { f.weight < want } else { f.weight > want }))
            .map(|(i, _)| i)
    }

    /// The file the Mac sets `style` with: the face of its family nearest
    /// its weight, italic or upright as it is.
    pub fn face(&self, style: &TextStyle) -> Option<&Path> {
        self.pick(style).map(|i| self.faces[i].file.as_path())
    }

    /// Every letter of `text` is in the file of [`Cover::face`]; the
    /// answer is kept per string and face. A face that is not known (none
    /// of the family, a file that does not read or is not a font) covers
    /// all: nothing is known of what the Mac draws, the string goes as
    /// text, as before T49. It is said once per face.
    pub fn covers(&mut self, text: &str, style: &TextStyle) -> bool {
        let Some(face) = self.pick(style) else {
            if !self.said_none {
                let (mono, weight, italic) = (style.mono, style.weight, style.italic);
                tracing::warn!(mono, weight, italic, "no face of the bundle for a text style: its coverage is unknown, its text goes as text");
                said();
                self.said_none = true;
            }
            return true;
        };
        if let Some(&known) = self.known.get(&face).and_then(|by| by.get(text)) {
            return known;
        }
        let file = &self.faces[face].file;
        let data = self.files.entry(face).or_insert_with(|| match std::fs::read(file) {
            Ok(data) => Some(data),
            Err(err) => {
                tracing::warn!(file = %file.display(), %err, "a face of the bundle does not read: its coverage is unknown, its text goes as text");
                said();
                None
            }
        });
        let answer = match data.as_deref().map(|data| FontRef::from_index(data, 0)) {
            Some(Ok(font)) => {
                self.checked += 1;
                let map = font.charmap();
                text.chars().all(|c| c.is_control() || map.map(c).is_some())
            }
            Some(Err(err)) => {
                tracing::warn!(file = %file.display(), %err, "a face of the bundle is not a font: its coverage is unknown, its text goes as text");
                said();
                *data = None;
                true
            }
            None => true,
        };
        let by = self.known.entry(face).or_default();
        if by.len() >= KEPT {
            by.clear();
        }
        by.insert(text.to_owned(), answer);
        answer
    }

    /// How many strings were checked against a file (not answered from
    /// what was kept).
    pub fn checked(&self) -> u64 {
        self.checked
    }
}

/// What a sender puts in place of a line the bundle does not cover: its
/// picture rasterized at the window's scale, kept while frames show it.
#[derive(Default)]
pub struct Pictures {
    /// Made on the first line: reading the system's fonts takes long.
    cover: Option<Cover>,
    shaper: Option<TextShaper>,
    /// The pictures of the last frame and of this one.
    kept: HashMap<Line, Bitmap>,
    used: HashMap<Line, Bitmap>,
}

/// A line's picture is the same for the same string, look and scale; its
/// colour is opaque, whatever the line's alpha.
#[derive(Hash, PartialEq, Eq)]
struct Line {
    text: String,
    shape: crate::text::Shape,
    color: [u8; 4],
    scale: u64,
}

impl Pictures {
    /// `None`: the Mac's bundle sets `text` in `style` as NovaOS does, it
    /// goes as text. Otherwise its picture at `scale` (pixels per point),
    /// opaque (the style's alpha is the caller's to draw it at), and its
    /// size in points, to draw at the line's place.
    pub fn of(&mut self, text: &str, style: &TextStyle, scale: f64) -> Option<(Bitmap, (f32, f32))> {
        if self.cover.get_or_insert_with(|| Cover::new(BUNDLE_UI, BUNDLE_MONO)).covers(text, style) {
            return None;
        }
        // The line's alpha is not in its picture: the sender puts it over
        // the opaque picture, so a fading line is rastered once.
        let [r, g, b, _] = style.color.to_rgba8();
        let line = Line { text: text.to_owned(), shape: crate::text::Shape::of(style), color: [r, g, b, 255], scale: scale.to_bits() };
        let bitmap = match self.used.get(&line).or_else(|| self.kept.get(&line)) {
            Some(bitmap) => bitmap.clone(),
            None => {
                let shaper = self.shaper.get_or_insert_with(|| TextShaper::new(BUNDLE_UI, BUNDLE_MONO));
                let raster = shaper.rasterize(text, style, scale, Some(line.color), MAX_PX);
                Bitmap::new(raster.size.0 as u32, raster.size.1 as u32, raster.px)
            }
        };
        let size = (bitmap.width as f32 / scale as f32, bitmap.height as f32 / scale as f32);
        self.used.insert(line, bitmap.clone());
        Some((bitmap, size))
    }

    /// A frame was laid out: the pictures it did not show are dropped.
    pub fn end_frame(&mut self) {
        self.kept = std::mem::take(&mut self.used);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::fontdb;
    use nova_theme::Color;

    const UI: &str = "Inter";
    const MONO: &str = "JetBrains Mono";

    fn style(weight: u16, italic: bool, mono: bool) -> TextStyle {
        TextStyle { size: 14.0, weight, color: Color::WHITE, mono, read: 0, tracking: 0.0, italic }
    }

    fn regular() -> TextStyle {
        style(400, false, false)
    }

    /// The system's file of `family` at `weight`, as fontdb matches it.
    fn file_of(db: &fontdb::Database, family: &str, weight: u16, italic: bool) -> Option<PathBuf> {
        let query = fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: fontdb::Weight(weight),
            style: if italic { fontdb::Style::Italic } else { fontdb::Style::Normal },
            ..fontdb::Query::default()
        };
        let face = db.face(db.query(&query)?)?;
        face.families.iter().any(|(name, _)| name.eq_ignore_ascii_case(family)).then_some(())?;
        match &face.source {
            fontdb::Source::File(path) => Some(path.clone()),
            _ => None,
        }
    }

    fn system_db() -> fontdb::Database {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    }

    /// The system's Inter and JetBrains Mono, or `None` (said) on a
    /// machine without them (a CI runner): the server has both.
    fn system() -> Option<Cover> {
        let db = system_db();
        if file_of(&db, UI, 400, false).is_none() || file_of(&db, MONO, 400, false).is_none() {
            eprintln!("skipped: this system has no {UI} or {MONO}");
            return None;
        }
        Some(Cover::new(UI, MONO))
    }

    fn stem(path: Option<&Path>) -> Option<String> {
        Some(path?.file_stem()?.to_string_lossy().into_owned())
    }

    /// An emoji is in none of the bundle's faces: on the Mac it would come
    /// from Apple's emoji font. One such letter makes the whole line not
    /// covered, in either family and any weight.
    #[test]
    fn emoji_is_not_covered() {
        let Some(mut cover) = system() else { return };
        for text in ["😀", "Привет 😀", "Готово 👍🏽", "🇷🇺"] {
            for s in [regular(), style(700, false, false), style(400, true, false), style(400, false, true)] {
                assert!(!cover.covers(text, &s), "{text:?} in {s:?}: the emoji is not in the bundle's face");
            }
        }
    }

    /// Cyrillic, Latin, digits and punctuation are in every face of both
    /// families: they stay text. So do an empty string and the line breaks
    /// and tabs between letters (no face has a glyph for them, and none
    /// is drawn).
    #[test]
    fn cyrillic_is_covered() {
        let Some(mut cover) = system() else { return };
        let texts = ["Привет, мир", "Ёлка, йод, щука — «ЪЭЮЯ»", "Settings Wi-Fi 5 GHz", "Строка\nвторая\tстолбец", ""];
        for text in texts {
            for s in [regular(), style(700, false, false), style(600, true, false), style(400, false, true), style(700, true, true)] {
                assert!(cover.covers(text, &s), "{text:?} in {s:?} is in the bundle's face");
            }
        }
    }

    /// A box-drawing line is in JetBrains Mono, not in Inter: the family a
    /// style names is the one checked.
    #[test]
    fn box_drawing_is_in_mono_only() {
        let Some(mut cover) = system() else { return };
        assert!(cover.covers("├── src", &style(400, false, true)), "JetBrains Mono has box drawing");
        assert!(!cover.covers("├── src", &regular()), "Inter has no box drawing");
    }

    /// The face of a style is the file the Mac takes for it: the weight's
    /// own, italic when italic, of the mono family when mono; and a bold
    /// string is checked by the bold file, not the regular one.
    #[test]
    fn bold_checked_by_bold_file() {
        let Some(cover) = system() else { return };
        let named = [
            (style(400, false, false), "Inter-Regular"),
            (style(700, false, false), "Inter-Bold"),
            (style(600, true, false), "Inter-SemiBoldItalic"),
            (style(400, true, false), "Inter-Italic"),
            (style(700, false, true), "JetBrainsMono-Bold"),
            (style(400, true, true), "JetBrainsMono-Italic"),
        ];
        for (s, file) in named {
            assert_eq!(stem(cover.face(&s)).as_deref(), Some(file), "{s:?}");
        }

        // Two files of different letters as one family's regular and bold:
        // what a string is checked by follows the weight.
        let db = system_db();
        let (inter, mono) = (file_of(&db, UI, 400, false).unwrap(), file_of(&db, MONO, 700, false).unwrap());
        let face = |file: &PathBuf, weight| Face { file: file.clone(), mono: false, weight, italic: false };
        let line = "a─b";
        let mut cover = Cover::of(vec![face(&inter, 400), face(&mono, 700)]);
        assert_eq!(cover.face(&regular()), Some(inter.as_path()));
        assert_eq!(cover.face(&style(700, false, false)), Some(mono.as_path()));
        assert!(!cover.covers(line, &regular()), "the regular file has no ─");
        assert!(cover.covers(line, &style(700, false, false)), "the bold file has it");
        let mut swapped = Cover::of(vec![face(&mono, 400), face(&inter, 700)]);
        assert!(swapped.covers(line, &regular()), "the regular file has ─");
        assert!(!swapped.covers(line, &style(700, false, false)), "the bold file has not");
    }

    /// A string is checked against its face's file once: the next frame's
    /// same string is answered from what was kept, of any colour;
    /// the same string in another face is checked by that one.
    #[test]
    fn the_answer_is_kept_per_string() {
        let Some(mut cover) = system() else { return };
        assert!(cover.covers("Файлы", &regular()));
        assert_eq!(cover.checked(), 1);
        let dimmed = TextStyle { color: Color::rgba(1.0, 1.0, 1.0, 0.4), ..regular() };
        assert!(cover.covers("Файлы", &dimmed));
        assert_eq!(cover.checked(), 1, "the same string in the same face: kept");
        assert!(!cover.covers("Файлы 😀", &regular()));
        assert!(!cover.covers("Файлы 😀", &regular()));
        assert_eq!(cover.checked(), 2, "an uncovered answer is kept too");
        cover.covers("Файлы", &style(700, false, false));
        assert_eq!(cover.checked(), 3, "another face, checked anew");
    }

    /// T49c: no face of the family, a file that does not read, or one
    /// that is not a font: nothing is known of what the Mac draws, so the
    /// string goes as text, as before T49 (the Mac sets it with its
    /// bundle). Only what is known not covered goes as pixels. It is said
    /// once for each face, not for each string; another face is said too.
    #[test]
    fn a_missing_face_covers_all_and_is_said_once_per_face() {
        let count = || SAID.with(|s| s.get());
        {
            let mut cover = Cover::new("No Such Family", "No Such Mono");
            assert!(cover.covers("Привет", &regular()), "no face: nothing known, text");
            let said = count();
            assert!(said >= 1, "a missing face is said");
            assert!(cover.covers("Файлы 😀", &regular()), "no face: even an emoji line is not known uncovered");
            assert!(cover.covers("├── src", &style(400, false, true)), "no mono face: text");
            assert_eq!(count(), said, "not again for each string");

            let gone = |weight| Face { file: format!("/nonexistent/Inter-{weight}.ttf").into(), mono: false, weight, italic: false };
            let mut cover = Cover::of(vec![gone(400), gone(700)]);
            let before = count();
            assert!(cover.covers("Привет", &regular()), "a file that does not read: text");
            let one = count();
            assert_eq!(one, before + 1, "a file that does not read is said, once");
            assert!(cover.covers("Файлы 😀", &regular()), "the same face: text again");
            assert_eq!(count(), one, "not again for each string of the face");
            assert!(cover.covers("Привет", &style(700, false, false)), "the bold face does not read either: text");
            assert_eq!(count(), one + 1, "another face is said once more");
            assert!(cover.covers("Файлы", &style(700, false, false)));
            assert!(cover.covers("Файлы", &regular()));
            assert_eq!(count(), one + 1, "each face said once");

            let junk = std::env::temp_dir().join(format!("nova-cover-not-a-font-{}.ttf", std::process::id()));
            std::fs::write(&junk, b"not a font").unwrap();
            let mut cover = Cover::of(vec![Face { file: junk.clone(), mono: false, weight: 400, italic: false }]);
            let before = count();
            assert!(cover.covers("Привет", &regular()), "a file that is not a font: text");
            assert_eq!(count(), before + 1, "a file that is not a font is said, once");
            assert!(cover.covers("Файлы 😀", &regular()));
            assert_eq!(count(), before + 1, "not again for each string");
            std::fs::remove_file(&junk).ok();
        }
    }

    // T49b (1), (3).

    /// T49b (1): the system's fonts are read once per process, not for
    /// each `Cover` (each window's first line paused on it): a second and
    /// a third `Cover::new`, of other families too, read nothing again.
    /// What they find is still the system's own: the families of each
    /// `Cover`, not those of the first one made.
    #[test]
    fn system_fonts_are_scanned_once_per_process() {
        Cover::new(UI, MONO);
        Cover::new(UI, MONO);
        let mut none = Cover::new("No Such Family", "No Such Mono");
        assert_eq!(system_scans(), 1, "the system's fonts read once for the whole process");
        assert!(none.covers("Привет", &regular()), "another Cover's families: none here, nothing known, text (T49c)");
        if system().is_none() {
            return;
        }
        let swapped = Cover::new(MONO, UI);
        assert_eq!(stem(swapped.face(&style(700, false, false))).as_deref(), Some("JetBrainsMono-Bold"), "the families of this Cover, from the same scan");
        assert_eq!(stem(swapped.face(&style(400, false, true))).as_deref(), Some("Inter-Regular"));
        assert_eq!(system_scans(), 1, "still once");
    }

    /// The emoji line's picture asked in each `alphas`, a frame each: the
    /// pictures' numbers, and the most opaque pixel of each.
    fn faded(pictures: &mut Pictures, text: &str, alphas: &[f32]) -> Vec<(u64, u8)> {
        alphas
            .iter()
            .map(|a| {
                let s = TextStyle { color: Color::rgba(1.0, 1.0, 1.0, *a), ..regular() };
                let (bitmap, _) = pictures.of(text, &s, 2.0).unwrap_or_else(|| panic!("{text:?} at {a}: not covered, a picture"));
                pictures.end_frame();
                let top = bitmap.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).max().unwrap_or(0);
                (bitmap.id(), top)
            })
            .collect()
    }

    /// T49b (3): an emoji line fading in (its colour's alpha going up each
    /// frame, an appearing popover's) is rastered once, not anew each
    /// frame: the same picture for every alpha, opaque (the line's alpha
    /// is the sender's to put over it, not baked in), and the same as at
    /// rest. A Cyrillic line stays text at every alpha.
    #[test]
    fn a_fading_line_is_rastered_once() {
        if system().is_none() {
            return;
        }
        let mut pictures = Pictures::default();
        let alphas: Vec<f32> = (1..=16).map(|n| n as f32 / 16.0).collect();
        let fade = faded(&mut pictures, "Готово 😀", &alphas);
        let ids: std::collections::HashSet<u64> = fade.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids.len(), 1, "one raster for the whole fade, got {} pictures: {fade:?}", ids.len());
        assert!(fade.iter().all(|(_, top)| *top > 200), "the picture is opaque, whatever alpha it was asked in first: {fade:?}");
        for a in alphas {
            let s = TextStyle { color: Color::rgba(1.0, 1.0, 1.0, a), ..regular() };
            assert!(pictures.of("Привет", &s, 2.0).is_none(), "Cyrillic at {a}: text");
            pictures.end_frame();
        }
    }
}
