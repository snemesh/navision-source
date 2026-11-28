// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Copies, moves, trashing, renames and new folders: started from the
//! window, run by the workers with progress, ended with a toast and a step
//! for ⌘Z (`undo`).

use super::{
    status::{Measure, Snap},
    undo::Origin,
    FilesApp, Place,
};
use crate::{
    io::{JobKind, Req},
    ops::{self, Progress, Report, Stage},
    OBJECTS,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

impl Job {
    /// Its progress now, for the status bar.
    fn snap(&self) -> Snap {
        let (verb, measure) = match self.kind {
            JobKind::Copy { .. } => ("Копирую", Measure::Bytes),
            JobKind::Move { .. } | JobKind::MoveBack { .. } => ("Перемещаю", Measure::Bytes),
            JobKind::Trash { .. } => ("Убираю в корзину", Measure::Items),
            JobKind::EmptyTrash => ("Очищаю корзину", Measure::Items),
            JobKind::Rename { .. } => ("Переименовываю", Measure::Items),
            JobKind::MakeDirs { .. } | JobKind::NewFolder { .. } | JobKind::NewFolderWith { .. } => ("Создаю папку", Measure::Items),
            JobKind::NewFile { .. } | JobKind::Save { .. } => ("Создаю файл", Measure::Items),
            JobKind::Restore { .. } => ("Возвращаю из корзины", Measure::Items),
            JobKind::Delete { .. } => ("Удаляю", Measure::Entries),
            JobKind::Chmod { .. } => ("Меняю права", Measure::Items),
            JobKind::Compress { .. } => ("Сжимаю", Measure::Bytes),
            JobKind::Extract { .. } => ("Распаковываю", Measure::Bytes),
        };
        Snap::of(verb, measure, self.total, &self.progress)
    }
}

/// A copy, move, trash… running in the background.
pub(super) struct Job {
    id: u64,
    kind: JobKind,
    progress: Arc<Progress>,
    /// Top-level items it works on.
    total: usize,
    /// Done by the user, or undoing or redoing what was.
    origin: Origin,
}

impl FilesApp {
    pub(super) fn start_job(&mut self, kind: JobKind, total: usize) {
        self.start_job_as(kind, total, Origin::User);
    }

    /// Start a job; its id.
    pub(super) fn start_job_as(&mut self, kind: JobKind, total: usize, origin: Origin) -> u64 {
        let id = self.next_job;
        self.next_job += 1;
        let progress = Arc::new(Progress::new(Some(self.io.wake.clone())));
        self.io.job(id, kind.clone(), progress.clone());
        self.jobs.push(Job { id, kind, progress, total, origin });
        id
    }

    /// A copy, move or trash is still running.
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// Stop every running job; what is done stays done, a half-copied item
    /// is removed.
    pub fn cancel_jobs(&mut self) {
        if self.jobs.is_empty() {
            return;
        }
        for j in &self.jobs {
            j.progress.cancel();
            // One waiting its turn ends now, without starting.
            self.io.drop_waiting(j.id);
        }
        self.toast("Отменяю…");
    }

    /// Stop the job `id` alone (Esc on its question).
    pub(super) fn cancel_job(&mut self, id: u64) {
        if let Some(j) = self.jobs.iter().find(|j| j.id == id) {
            j.progress.cancel();
            self.io.drop_waiting(id);
            self.toast("Отменяю…");
        }
    }

    /// The job the status bar tells of: the first one running, else the
    /// first one waiting.
    fn shown_job(&self) -> Option<&Job> {
        self.jobs.iter().find(|j| j.progress.stage() != Stage::Queued).or(self.jobs.first())
    }

    /// Status bar line of the running job: «Копирую 1,2 из 4,8 ГБ · 25 % ·
    /// ещё ~2 мин», «Копирую · считаю…», «В очереди: копирую 3 объекта»;
    /// then how many more run and wait.
    pub fn job_status(&self) -> Option<String> {
        let j = self.shown_job()?;
        let snap = j.snap();
        // While the person decides about a taken name, the job only waits.
        let mut s = if j.progress.asking() { format!("{} · ждёт ответа", snap.verb) } else { snap.text() };
        let others = self.jobs.iter().filter(|o| o.id != j.id);
        let waiting = others.clone().filter(|o| o.progress.stage() == Stage::Queued).count();
        let running = others.count() - waiting;
        if running > 0 {
            s += &format!(" · ещё задач: {running}");
        }
        if waiting > 0 {
            s += &format!(" · в очереди: {waiting}");
        }
        Some(s + " · Esc — отмена")
    }

    /// How much of the shown job is done, 0 to 1, for the bar under the
    /// status; None when not known (counting, waiting, one quick item).
    pub fn job_fraction(&self) -> Option<f32> {
        self.shown_job()?.snap().fraction().map(|f| f as f32)
    }

    pub(super) fn finish_job(&mut self, id: u64, job: JobKind, report: Report) {
        let origin = self.jobs.iter().find(|j| j.id == id).map_or(Origin::User, |j| j.origin);
        self.jobs.retain(|j| j.id != id);
        self.forget_asks(id);
        // It may have filled or freed the disk.
        self.free_stale = true;
        let touched: Vec<&Path> = report.done.iter().chain(&report.sources).chain(report.failed.iter().map(|(p, _)| p)).map(PathBuf::as_path).collect();
        self.sizes_changed_under(&touched);
        let done = report.done.len();
        let mut text = match &job {
            JobKind::Copy { dest, .. } => format!("Скопировано: {} → {}", nova_words::count(done, OBJECTS), self.tilde(dest)),
            JobKind::Move { dest, .. } | JobKind::MoveBack { dest, .. } => format!("Перемещено: {} → {}", nova_words::count(done, OBJECTS), self.tilde(dest)),
            JobKind::Trash { .. } => format!("{} в корзине", nova_words::count(done, OBJECTS)),
            JobKind::EmptyTrash => "Корзина очищена".into(),
            JobKind::Rename { .. } | JobKind::NewFolder { .. } | JobKind::NewFile { .. } | JobKind::NewFolderWith { .. } => String::new(),
            JobKind::MakeDirs { .. } => "Созданы стандартные папки".into(),
            JobKind::Save { .. } => report.done.first().map(|p| format!("Сохранено: {}", name_of(p))).unwrap_or_default(),
            JobKind::Restore { .. } => format!("Возвращено из корзины: {}", nova_words::count(done, OBJECTS)),
            JobKind::Delete { .. } => format!("Удалено навсегда: {}", nova_words::count(done, OBJECTS)),
            JobKind::Chmod { .. } => if done > 0 { "Права изменены".into() } else { String::new() },
            JobKind::Compress { .. } => report.done.first().map(|p| format!("Сжато в «{}»", name_of(p))).unwrap_or_default(),
            JobKind::Extract { .. } => report.done.first().map(|p| format!("Распаковано в «{}»", name_of(p))).unwrap_or_default(),
        };
        // Select what came out once its folder is read again; a new item
        // gets its name typed in.
        let shown = match &job {
            JobKind::Rename { .. } | JobKind::Save { .. } | JobKind::Compress { .. } | JobKind::Extract { .. } => report.done.first(),
            JobKind::NewFolder { .. } | JobKind::NewFile { .. } | JobKind::NewFolderWith { .. } => {
                self.rename_new = report.done.first().cloned();
                if let JobKind::NewFolder { .. } = job {
                    self.pick_folder_made(report.done.first());
                }
                report.done.first()
            }
            _ => None,
        };
        if let Some(new) = shown {
            for p in &mut self.panes {
                if Some(p.cwd.as_path()) == new.parent() && !p.is_virtual() {
                    p.select_on_load(new.clone());
                }
            }
        }
        // What a paste, a duplicate or a drop brought into a folder shown
        // there is selected, as in Finder and Explorer.
        if let JobKind::Copy { dest, .. } | JobKind::Move { dest, .. } = &job {
            let came: Vec<PathBuf> = report.done.iter().filter(|d| d.parent() == Some(dest.as_path())).cloned().collect();
            for p in &mut self.panes {
                if let Some((first, rest)) = came.split_first().filter(|_| p.cwd == *dest && !p.is_virtual()) {
                    p.select_on_load(first.clone());
                    p.also_on_load = rest.to_vec();
                }
            }
        }
        if let JobKind::Chmod { paths, .. } = &job {
            self.props_changed(paths);
        }
        // Tagged files moved, renamed or gone take their place in the index along.
        let pairs = || report.sources.iter().cloned().zip(report.done.iter().cloned()).collect::<Vec<_>>();
        match &job {
            JobKind::Move { .. } | JobKind::MoveBack { .. } | JobKind::Rename { .. } | JobKind::Restore { .. } => self.tags_follow(&pairs(), &[]),
            JobKind::Trash { .. } | JobKind::Delete { .. } => self.tags_follow(&[], &[report.sources.as_slice(), report.done.as_slice()].concat()),
            _ => {}
        }
        if let (JobKind::Rename { path, name }, Origin::User, false) = (&job, origin, report.failed.is_empty()) {
            self.rename_refused(path, &name.to_string_lossy());
        }
        if let (JobKind::Rename { path, .. }, Some(new)) = (&job, report.done.first()) {
            self.pick_folder_named(path, new);
        }
        // A job stopped half way leaves a step too: what it did before the
        // stop is taken back like the rest.
        self.record(id, &job, &report, origin);
        self.chain_job_done(id, &report);
        if origin != Origin::User && report.failed.is_empty() {
            text = self.history_toast(origin);
        }
        if let JobKind::MakeDirs { .. } = job {
            self.send(Req::Places { home: self.home.clone() });
        }
        if report.cancelled {
            text = if done > 0 { format!("Отменено · {text}") } else { "Отменено".into() };
        }
        if let Some((path, err)) = report.failed.first() {
            // A refused rename is about the name typed, not the old one.
            let name = match &job {
                JobKind::Rename { name, .. } => name.to_string_lossy().into_owned(),
                _ => path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string()),
            };
            let more = if report.failed.len() > 1 { format!(" и ещё {}", report.failed.len() - 1) } else { String::new() };
            // Refused before it started: the room is the whole story.
            let fail = match ops::no_space(err) {
                Some(no) => format!("Не хватит места: нужно {}, свободно {}", nova_words::size(no.need), nova_words::size(no.free)),
                None => format!("Не удалось: «{name}» — {}{more}", err_text(err)),
            };
            text = if done > 0 { format!("{text} · {fail}") } else { fail };
        }
        if report.skipped > 0 {
            text += &format!(" · пропущено каналов и устройств: {}", report.skipped);
        }
        if !text.is_empty() {
            if self.asks.nobody() && (report.cancelled || !report.failed.is_empty()) {
                // The window is closed: the log is where this can still be read.
                tracing::warn!(%text, "a job ended after the window was closed");
            }
            self.toast(text);
        }
        self.reload();
    }

    pub fn trash_selection(&mut self) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        if self.place == Place::Trash {
            self.toast("Уже в корзине");
            return;
        }
        let n = paths.len();
        self.start_job(JobKind::Trash { paths }, n);
        self.pane_mut().clear_selection();
    }

    /// Files dragged onto «Корзина» in the sidebar: into the trash, as
    /// Finder's Dock trash takes them. What is in the trash already stays.
    pub fn trash_paths(&mut self, paths: &[PathBuf]) {
        let paths: Vec<PathBuf> = paths.iter().filter(|p| !ops::within_trash(p)).cloned().collect();
        if paths.is_empty() {
            self.toast("Уже в корзине");
            return;
        }
        let n = paths.len();
        self.start_job(JobKind::Trash { paths }, n);
        for p in &mut self.panes {
            p.clear_selection();
        }
    }

    /// «Вернуть»: the selected items of the trash go back where they were.
    pub fn restore_selection(&mut self) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() || self.place != Place::Trash {
            return;
        }
        let n = paths.len();
        self.start_job(JobKind::Restore { paths }, n);
        self.pane_mut().clear_selection();
    }

    /// Delete for good (after the question in `confirm`).
    pub(super) fn delete_forever(&mut self, paths: Vec<PathBuf>) {
        let n = paths.len();
        self.start_job(JobKind::Delete { paths }, n);
        self.pane_mut().clear_selection();
    }

    pub(super) fn empty_trash(&mut self) {
        self.start_job(JobKind::EmptyTrash, 0);
    }

    /// «Сжать»: the selection into one .zip next to it.
    pub fn compress_selection(&mut self) {
        let paths = self.pane().selected_paths();
        let Some(dest) = paths.first().and_then(|p| p.parent()).map(Path::to_owned) else { return };
        let n = paths.len();
        self.start_job(JobKind::Compress { paths, dest }, n);
    }

    /// «Распаковать»: the selected archive into a folder next to it.
    pub fn extract_selection(&mut self) {
        let Some(archive) = self.pane().selected_paths().into_iter().next() else { return };
        let Some(dest) = archive.parent().map(Path::to_owned) else { return };
        self.start_job(JobKind::Extract { archive, dest }, 1);
    }

    /// Copy or move `paths` into `dest` (drag and drop, F5 / F6).
    pub fn transfer(&mut self, paths: &[PathBuf], dest: &Path, copy: bool) {
        if ops::within_trash(dest) {
            self.toast("В папки корзины ничего не кладут");
            return;
        }
        let ok: Vec<PathBuf> = paths.iter().filter(|p| *p != dest && !dest.starts_with(p) && (copy || p.parent() != Some(dest))).cloned().collect();
        if ok.is_empty() {
            let into_itself = paths.iter().any(|p| dest.starts_with(p));
            self.toast(match (into_itself, copy) {
                (true, true) => "Нельзя скопировать папку внутрь неё самой",
                (true, false) => "Нельзя переместить папку внутрь неё самой",
                (false, _) => "Уже в этой папке",
            });
            return;
        }
        let n = ok.len();
        let dest = dest.to_owned();
        self.start_job(if copy { JobKind::Copy { paths: ok, dest } } else { JobKind::Move { paths: ok, dest } }, n);
        for p in &mut self.panes {
            p.clear_selection();
        }
    }

    /// Dual view F5 / F6: selection to the other pane's folder.
    pub fn to_other_pane(&mut self, copy: bool) {
        let paths = self.panes[self.active].selected_paths();
        if paths.is_empty() {
            self.toast("Сначала выберите файлы");
            return;
        }
        let dest = self.panes[1 - self.active].cwd.clone();
        self.transfer(&paths, &dest, copy);
    }

    pub fn create_xdg_dirs(&mut self) {
        let dirs = self.places.missing.clone();
        if !dirs.is_empty() {
            self.start_job(JobKind::MakeDirs { dirs }, 0);
        }
    }
}

/// The last part of a path, for a toast.
fn name_of(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// An error in words for a toast.
fn err_text(err: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match err.kind() {
        K::PermissionDenied => "нет доступа".into(),
        K::NotFound => "не найден".into(),
        K::AlreadyExists => "такое имя уже есть".into(),
        K::StorageFull => ops::no_space(err).map_or_else(|| "на диске нет места".into(), ToString::to_string),
        K::ReadOnlyFilesystem => "диск только для чтения".into(),
        K::Interrupted => "отменено".into(),
        _ => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use crate::app::{
        tests::{home, opened},
        Key, Mods, View,
    };
    use std::fs;

    #[test]
    fn nothing_is_dropped_into_a_folder_of_the_trash() {
        // #490 п.5: the file went into Trash/files/<папка> with no record.
        let h = home("into-trash");
        let trash = crate::ops::tests::test_trash();
        fs::create_dir_all(trash.join("files/папка")).unwrap();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh")], &trash.join("files/папка"), false);
        assert!(!app.busy());
        assert_eq!(app.current_toast(), Some("В папки корзины ничего не кладут"));
        assert!(h.join("setup.sh").exists());
        fs::remove_dir_all(trash.join("files/папка")).unwrap();
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_folder_never_goes_into_itself_and_the_toast_says_which() {
        let h = home("intoitself");
        let mut app = opened(&h);
        let p = h.join("projects");
        app.transfer(std::slice::from_ref(&p), &p.join("NovaOS"), true);
        assert_eq!(app.current_toast(), Some("Нельзя скопировать папку внутрь неё самой"));
        app.transfer(std::slice::from_ref(&p), &p.join("NovaOS"), false);
        assert_eq!(app.current_toast(), Some("Нельзя переместить папку внутрь неё самой"));
        app.transfer(std::slice::from_ref(&p), &h, false);
        assert_eq!(app.current_toast(), Some("Уже в этой папке"));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn what_a_copy_brought_is_selected() {
        let h = home("came");
        fs::write(h.join("notes.txt"), "n").unwrap();
        let mut app = opened(&h);
        app.transfer(&[h.join("setup.sh"), h.join("notes.txt")], &h, true);
        assert_eq!(app.pane().selected_count(), 0, "the selection goes with the job");
        app.wait_idle();
        let mut names: Vec<&str> = app.pane().selected().map(|e| e.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["notes копия.txt", "setup копия.sh"], "both copies selected");
        assert_eq!(app.pane().cursor_entry().map(|e| e.name.as_str()), Some("setup копия.sh"), "the cursor on the first");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn dual_pane_f5_copies_to_the_other_folder() {
        let h = home("dual");
        let mut app = opened(&h);
        app.set_view(View::Dual);
        assert_eq!(app.panes[1].cwd, h.join("projects/NovaOS"));
        let i = app.panes[0].position("setup.sh").unwrap();
        app.click(0, i, Mods::default());
        app.key(Key::F5, Mods::default());
        assert!(app.busy(), "the copy runs in the background");
        app.wait_idle();
        assert!(h.join("projects/NovaOS/setup.sh").exists());
        assert!(app.panes[1].position("setup.sh").is_some(), "the other pane was read again");
        app.key(Key::Tab, Mods::default());
        assert_eq!(app.active, 1);
        assert_eq!(app.title(), "NovaOS");
        fs::remove_dir_all(h).unwrap();
    }
}
