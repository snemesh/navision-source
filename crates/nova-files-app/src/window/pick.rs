// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files as another app's file chooser (`nova-files --pick`): the portal
//! backend (`nova-portal`) hands over a [`nova_pick::Pick`], the window
//! picks by its rules ([`nova_files::Picker`]), and the answer goes back as
//! one line ([`Answer`]) when the main button, Enter, «Отмена», Esc or the
//! window's closing ends it. Keys a picker has no use for (trashing,
//! renaming) do nothing.

use super::FilesWindow;
use crate::ui::PickAction;
use nova_app::{Cx, Key as K, KeyEvent, Waker};
use nova_files::{Accept, Focus, PickMode, Picker, View};
use nova_pick::{Answer, Mode, Pick};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

/// Where the picker's answer goes, once.
pub struct Session {
    out: Box<dyn Write>,
    answered: bool,
}

impl Session {
    pub fn new(out: Box<dyn Write>) -> Self {
        Self { out, answered: false }
    }

    fn answer(&mut self, answer: &Answer) {
        if std::mem::replace(&mut self.answered, true) {
            return;
        }
        if let Err(err) = answer.write(&mut self.out) {
            tracing::warn!(%err, "the asking app is gone");
        }
    }
}

/// The model's rules from the portal's request.
pub fn picker(pick: &Pick) -> Picker {
    Picker {
        mode: match pick.mode {
            Mode::Open => PickMode::Open,
            Mode::Save => PickMode::Save,
            Mode::SaveFiles => PickMode::SaveFiles,
        },
        title: pick.title.clone(),
        accept: pick.accept.clone(),
        multiple: pick.multiple,
        folders: pick.folders,
        filters: pick.filters.iter().map(|f| (f.name.clone(), f.globs.clone())).collect(),
        filter: pick.filter.filter(|&i| i < pick.filters.len()).unwrap_or(0),
        files: pick.files.clone(),
        ..Picker::default()
    }
}

/// The folder to start in: the asked one, the saved file's, else home.
pub fn start_folder(pick: &Pick, home: &Path) -> PathBuf {
    pick.folder.clone().or_else(|| pick.file.as_deref().and_then(Path::parent).map(Path::to_owned)).unwrap_or_else(|| home.to_owned())
}

/// The name to suggest for a save: the asked one, else the saved file's.
pub fn start_name(pick: &Pick) -> Option<String> {
    pick.name.clone().or_else(|| pick.file.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()))
}

impl FilesWindow {
    /// A window that picks for another app by `pick`, answering into `out`.
    pub fn picking(home: &Path, waker: Waker, pick: &Pick, out: Box<dyn Write>) -> Self {
        let mut w = Self::new(home, waker);
        w.app.set_view(View::List);
        w.app.go(&start_folder(pick, home));
        w.app.start_picking(picker(pick), start_name(pick).as_deref());
        w.pick = Some(Session::new(out));
        w
    }

    /// A glass button of the picker was let go over.
    pub(super) fn pick_button(&mut self, cx: &mut Cx, action: PickAction) {
        match action {
            PickAction::Cancel => self.answer(cx, Answer::Cancelled),
            PickAction::Accept => self.accept(cx),
            PickAction::Replace(yes) => {
                let step = self.app.answer_replace(yes);
                self.step(cx, step);
            }
            PickAction::Filters => {
                if let Some(p) = self.app.picker.as_mut() {
                    p.filter_menu = !p.filter_menu;
                }
            }
            PickAction::Filter(i) => self.app.set_pick_filter(i),
            PickAction::NewFolder => self.app.new_folder(),
        }
        cx.redraw();
    }

    /// A file was opened (a double click): picking files, it is the one.
    pub(super) fn picked_file(&mut self, cx: &mut Cx, path: PathBuf) {
        let Some(p) = &self.app.picker else { return };
        match p.mode {
            PickMode::Open if !p.folders => self.answer(cx, Answer::Picked { paths: vec![path], filter: self.filter() }),
            PickMode::Save => self.accept(cx),
            _ => {}
        }
    }

    /// The picker's own keys: Enter picks, Esc cancels (once nothing else
    /// is open), keys that would change files do nothing. True when the
    /// key was the picker's.
    pub(super) fn pick_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let Some(p) = &self.app.picker else { return false };
        let (menu, replacing) = (p.filter_menu, p.replace.is_some());
        let focus = self.app.focus();
        let list_or_name = matches!(focus, None | Some(Focus::Name));
        match k.key {
            K::Escape if menu => self.app.picker.as_mut().is_some_and(|p| std::mem::take(&mut p.filter_menu)),
            K::Escape if replacing => {
                self.pick_button(cx, PickAction::Replace(false));
                true
            }
            K::Escape if list_or_name && !self.app.quicklook && !self.app.busy() => {
                self.answer(cx, Answer::Cancelled);
                true
            }
            K::Enter if replacing => {
                self.pick_button(cx, PickAction::Replace(true));
                true
            }
            K::Enter if list_or_name && !k.mods.cmd() => {
                self.accept(cx);
                true
            }
            K::Delete if focus.is_none() => true,
            K::Backspace if focus.is_none() && k.mods.cmd() => true,
            K::F(5 | 6) | K::Tab if focus.is_none() => true,
            _ => false,
        }
    }

    /// The window is closing: without an answer yet, the app was cancelled.
    pub(super) fn pick_closing(&mut self) {
        if let Some(s) = &mut self.pick {
            s.answer(&Answer::Cancelled);
        }
    }

    /// The main button.
    fn accept(&mut self, cx: &mut Cx) {
        let step = self.app.accept();
        self.step(cx, step);
    }

    fn step(&mut self, cx: &mut Cx, step: Accept) {
        if let Accept::Picked(paths) = step {
            let filter = self.filter();
            self.answer(cx, Answer::Picked { paths, filter });
        }
    }

    /// The filter in use, if the app gave any.
    fn filter(&self) -> Option<usize> {
        self.app.picker.as_ref().filter(|p| !p.filters.is_empty()).map(|p| p.filter)
    }

    fn answer(&mut self, cx: &mut Cx, answer: Answer) {
        if let Some(s) = &mut self.pick {
            s.answer(&answer);
        }
        cx.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_app::{App, Button, Event, Mods, Request};
    use nova_pick::Filter;
    use std::{cell::RefCell, rc::Rc};

    /// What the window wrote, shared with the test.
    #[derive(Clone, Default)]
    struct Out(Rc<RefCell<Vec<u8>>>);
    impl Write for Out {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Out {
        fn answer(&self) -> Option<Answer> {
            let bytes = self.0.borrow();
            (!bytes.is_empty()).then(|| Answer::from_output(&bytes))
        }
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-pickwin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Pictures")).unwrap();
        std::fs::write(d.join("photo.png"), "").unwrap();
        std::fs::write(d.join("notes.txt"), "").unwrap();
        d
    }

    fn window(d: &Path, pick: Pick) -> (FilesWindow, Out) {
        let out = Out::default();
        let mut w = FilesWindow::picking(Path::new("/nonexistent-home"), std::sync::Arc::new(|| {}), &Pick { folder: Some(d.to_owned()), ..pick }, Box::new(out.clone()));
        w.app.wait_idle();
        (w, out)
    }

    fn key(w: &mut FilesWindow, key: K) -> Cx {
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Key(KeyEvent { key, mods: Mods::default(), text: None, repeat: false }));
        cx
    }

    fn closes(cx: &Cx) -> bool {
        cx.requests().contains(&Request::Close)
    }

    #[test]
    fn arrows_and_enter_pick_a_file_by_the_filter() {
        let d = folder("enter");
        let filters = vec![Filter { name: "Картинки".into(), globs: vec!["*.png".into()] }, Filter { name: "Всё".into(), globs: vec![] }];
        let (mut w, out) = window(&d, Pick { filters, filter: Some(0), ..Pick::default() });
        key(&mut w, K::Down);
        let cx = key(&mut w, K::Enter);
        assert!(!closes(&cx) && out.answer().is_none(), "a folder is gone into, not picked");
        w.app.wait_idle();
        assert_eq!(w.app.pane().cwd, d.join("Pictures"));
        key(&mut w, K::Backspace);
        w.app.wait_idle();
        key(&mut w, K::Down);
        key(&mut w, K::Down);
        let cx = key(&mut w, K::Enter);
        assert!(closes(&cx));
        assert_eq!(out.answer(), Some(Answer::Picked { paths: vec![d.join("photo.png")], filter: Some(0) }));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn esc_cancels_and_closing_does_too_once() {
        let d = folder("esc");
        let (mut w, out) = window(&d, Pick::default());
        let cx = key(&mut w, K::Escape);
        assert!(closes(&cx));
        assert_eq!(out.answer(), Some(Answer::Cancelled));
        w.closing(&mut Cx::default());
        assert_eq!(out.0.borrow().iter().filter(|&&b| b == b'\n').count(), 1, "one answer only");
        let (mut w, out) = window(&d, Pick::default());
        w.closing(&mut Cx::default());
        assert_eq!(out.answer(), Some(Answer::Cancelled), "the window closed from outside");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn save_types_a_name_and_asks_before_replacing() {
        let d = folder("save");
        let (mut w, out) = window(&d, Pick { mode: Mode::Save, name: Some("notes.txt".into()), ..Pick::default() });
        assert_eq!(w.app.focus(), Some(Focus::Name));
        let cx = key(&mut w, K::Enter);
        assert!(!closes(&cx), "it exists: the window asks");
        assert!(w.app.picker.as_ref().unwrap().replace.is_some());
        key(&mut w, K::Escape);
        assert!(w.app.picker.as_ref().unwrap().replace.is_none() && out.answer().is_none(), "Esc says no");
        for c in "-2".chars() {
            key(&mut w, K::Char(c));
        }
        let cx = key(&mut w, K::Enter);
        assert!(closes(&cx));
        assert_eq!(out.answer(), Some(Answer::Picked { paths: vec![d.join("-2.txt")], filter: None }), "typing replaced the selected stem");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_double_click_on_a_file_picks_it_and_nothing_is_dragged_or_trashed() {
        let d = folder("dbl");
        let (mut w, out) = window(&d, Pick::default());
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        struct Mono;
        impl nova_app::Measure for Mono {
            fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
                text.chars().count() as f32 * style.size * 0.55
            }
        }
        let look = nova_app::Look { size: (1000.0, 600.0), theme: &theme, mode: nova_theme::Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: false, strip: None };
        w.draw(&look, &mut Mono, &mut Vec::new());
        let hit = w.hits.iter().find(|h| matches!(&h.action, crate::ui::FileAction::Item { path, .. } if path.ends_with("notes.txt"))).unwrap();
        let at = (hit.rect.x + 5.0, hit.rect.y + 5.0);
        key(&mut w, K::Delete);
        assert!(d.join("notes.txt").exists());
        for clicks in [1, 2] {
            let mut cx = Cx::default();
            w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks, mods: Mods::default() });
            w.event(&mut cx, Event::Release { pos: at, button: Button::Left, mods: Mods::default() });
            if clicks == 2 {
                assert!(closes(&cx));
            }
        }
        assert_eq!(out.answer(), Some(Answer::Picked { paths: vec![d.join("notes.txt")], filter: None }));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_saved_file_starts_where_it_is() {
        let pick = Pick { mode: Mode::Save, file: Some("/home/u/Документы/отчёт.odt".into()), ..Pick::default() };
        assert_eq!(start_folder(&pick, Path::new("/home/u")), PathBuf::from("/home/u/Документы"));
        assert_eq!(start_name(&pick).as_deref(), Some("отчёт.odt"));
        assert_eq!(start_folder(&Pick::default(), Path::new("/home/u")), PathBuf::from("/home/u"));
        assert_eq!(picker(&Pick { filter: Some(7), ..Pick::default() }).filter, 0, "a filter out of range is the first");
    }
}
