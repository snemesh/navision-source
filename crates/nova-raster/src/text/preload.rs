// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system's fonts loaded on a thread while an app comes up, instead of
//! on its first text: scanning the font folders and reading the faces of
//! the theme's families happens beside connecting to the desktop and
//! making EGL ready, not on the way to the first frame. Whoever shapes text
//! first takes them ([`take`]), waiting only for what is left of the load.

use super::Fonts;
use cosmic_text::{fontdb, FontSystem, SwashCache};
use std::{
    path::PathBuf,
    sync::Mutex,
    thread::JoinHandle,
};

/// The load under way, until the first text takes it.
static LOADING: Mutex<Option<JoinHandle<Fonts>>> = Mutex::new(None);

/// Folders of fonts besides the system's ([`add_dir`]).
static DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Fonts in `dir` too: an app's own, where the system may lack the theme's
/// families (Remote Navision's bundle on a Mac). Before the first text.
pub fn add_dir(dir: PathBuf) {
    if let Ok(mut dirs) = DIRS.lock() {
        dirs.push(dir);
    }
}

/// Weights of the faces read ahead: what NovaOS's windows set text in
/// (regular to bold); the rest are read when a text asks for them.
const WEIGHTS: std::ops::RangeInclusive<u16> = 400..=700;

/// Start loading the fonts, the faces of `families` read ahead. Once per
/// process; without a thread to be had, the first text loads them itself.
pub fn preload(families: &[&str]) {
    let Ok(mut loading) = LOADING.lock() else { return };
    if loading.is_some() {
        return;
    }
    let families: Vec<String> = families.iter().map(|f| f.to_string()).collect();
    match std::thread::Builder::new().name("fonts".into()).spawn(move || load(&families)) {
        Ok(handle) => *loading = Some(handle),
        Err(err) => tracing::debug!(%err, "fonts load with the first text"),
    }
}

/// The fonts [`preload`] loaded, waiting for them if they are not ready;
/// `None` when nothing was preloaded (or its thread died).
pub(super) fn take() -> Option<Fonts> {
    let handle = LOADING.lock().ok()?.take()?;
    handle.join().ok()
}

/// The fonts with the faces of `families` read.
pub(super) fn load(families: &[String]) -> Fonts {
    let mut system = FontSystem::new();
    for dir in DIRS.lock().map(|d| d.clone()).unwrap_or_default() {
        system.db_mut().load_fonts_dir(dir);
    }
    for (id, weight) in ahead(system.db(), families) {
        system.get_font(id, weight);
    }
    Fonts { system, swash: SwashCache::new() }
}

/// The faces of `families` in [`WEIGHTS`], upright, to read ahead.
fn ahead(db: &fontdb::Database, families: &[String]) -> Vec<(fontdb::ID, fontdb::Weight)> {
    db.faces()
        .filter(|f| f.style == fontdb::Style::Normal && WEIGHTS.contains(&f.weight.0))
        .filter(|f| f.families.iter().any(|(name, _)| families.iter().any(|fam| fam.eq_ignore_ascii_case(name))))
        .map(|f| (f.id, f.weight))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // `preload` and `take` share one process-wide slot with every other
    // test's first text, so they are not tested against each other here.
    #[test]
    fn only_the_upright_regular_to_bold_faces_of_the_families_are_read_ahead() {
        let db = FontSystem::new().into_locale_and_db().1;
        let families = ["Inter".to_string()];
        for (id, weight) in ahead(&db, &families) {
            let face = db.face(id).unwrap();
            assert!(face.families.iter().any(|(n, _)| n.eq_ignore_ascii_case("inter")), "{:?}", face.families);
            assert_eq!(face.style, fontdb::Style::Normal);
            assert!(WEIGHTS.contains(&weight.0));
        }
        assert!(ahead(&db, &["No Such Family".into()]).is_empty());
    }
}
