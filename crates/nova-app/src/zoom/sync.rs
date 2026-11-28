// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's zoom against the settings file's: which of the file's
//! readings to follow. The file is read anew for any change of the
//! settings (the theme at 20:00 too), and a key's zoom reaches it only
//! once the compositor has written it, so the window follows the file
//! only when its zoom for the app changed and no key's zoom is on its way.

/// Close enough to be the same zoom (the steps are 5 % apart or more).
const SAME: f64 = 1e-6;

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < SAME
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sync {
    /// The zoom the file said last.
    file: f64,
    /// A key's zoom on its way to the file, and what the file said when
    /// the first of the keys was pressed.
    asked: Option<Asked>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Asked {
    zoom: f64,
    file_then: f64,
}

impl Sync {
    /// The file says `file` as the window opens.
    pub(crate) fn new(file: f64) -> Sync {
        Sync { file, asked: None }
    }

    /// A key chose `zoom`, and it is sent to be kept.
    pub(crate) fn asked(&mut self, zoom: f64) {
        let file_then = self.asked.map_or(self.file, |a| a.file_then);
        self.asked = Some(Asked { zoom, file_then });
    }

    /// The file was read and says `said`: the zoom to show, if it is to
    /// change. While a key's zoom is on its way the window keeps it (an
    /// older reading must not take it back); otherwise only a change of the
    /// file's zoom is followed (Settings chose one), not a reading for some
    /// other setting.
    pub(crate) fn file(&mut self, said: f64) -> Option<f64> {
        let changed = !same(said, self.file);
        self.file = said;
        if let Some(asked) = self.asked {
            if same(said, asked.zoom) {
                self.asked = None;
            }
            return None;
        }
        changed.then_some(said)
    }

    /// The compositor answered for `zoom` (`kept`: it took it). A refusal
    /// (an older compositor, no socket) leaves the window at its zoom; if
    /// the file's changed meanwhile (Settings), that one is shown.
    pub(crate) fn sent(&mut self, zoom: f64, kept: bool) -> Option<f64> {
        let asked = self.asked.filter(|a| same(a.zoom, zoom))?;
        if kept {
            // The file may already say it; then no reading will clear it.
            if same(self.file, zoom) {
                self.asked = None;
            }
            return None;
        }
        self.asked = None;
        (!same(self.file, asked.file_then)).then_some(self.file)
    }

    /// A key's zoom is on its way.
    #[cfg(test)]
    fn waiting(&self) -> bool {
        self.asked.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_choice_is_followed() {
        let mut s = Sync::new(1.0);
        assert_eq!(s.file(1.25), Some(1.25));
        assert_eq!(s.file(1.25), None, "a reading for another setting changes nothing");
    }

    #[test]
    fn another_setting_does_not_reset_a_keys_zoom() {
        // The review's case: the compositor did not take the key (an older
        // one), and the theme turned at 20:00 twice.
        let mut s = Sync::new(1.0);
        s.asked(1.1);
        assert_eq!(s.sent(1.1, false), None, "the window keeps its zoom");
        assert_eq!(s.file(1.0), None);
        assert_eq!(s.file(1.0), None, "nor at the second reading");
    }

    #[test]
    fn an_older_reading_does_not_take_a_key_back() {
        let mut s = Sync::new(1.0);
        s.asked(1.1);
        s.asked(1.25);
        assert_eq!(s.file(1.0), None, "read before the write");
        assert_eq!(s.file(1.1), None, "an earlier key's");
        assert!(s.waiting());
        assert_eq!(s.file(1.25), None, "the key's own: nothing to change");
        assert!(!s.waiting());
        assert_eq!(s.file(1.5), Some(1.5), "Settings again after it");
    }

    #[test]
    fn a_taken_key_already_in_the_file_is_done() {
        let mut s = Sync::new(1.0);
        s.asked(1.1);
        assert_eq!(s.file(1.1), None);
        s.asked(1.0);
        s.asked(1.1);
        assert_eq!(s.sent(1.1, true), None);
        assert!(!s.waiting(), "the file says it: no reading will come to clear it");
    }

    #[test]
    fn a_refused_key_shows_what_settings_chose_meanwhile() {
        let mut s = Sync::new(1.0);
        s.asked(1.1);
        assert_eq!(s.file(1.5), None, "Settings while the key is on its way");
        assert_eq!(s.sent(1.1, false), Some(1.5));
        assert!(!s.waiting());
    }

    #[test]
    fn an_answer_for_an_older_key_waits_for_the_last() {
        let mut s = Sync::new(1.0);
        s.asked(1.1);
        s.asked(1.25);
        assert_eq!(s.sent(1.1, false), None);
        assert!(s.waiting(), "1.25 is still on its way");
        assert_eq!(s.file(1.25), None);
        assert!(!s.waiting());
    }
}
