// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab's work, each piece a job on a thread of its own that sends its
//! outcome back and wakes the window: a search of every catalog at once, a
//! preview, a skill made, fetched, packed for the gate, placed, removed.
//! The window takes the outcomes in [`BrainApp::take_skills`].

use super::catalog::{self, Entry, Preview};
use super::source::{self, Source};
use super::stage::{self, Found, NotPlaced, Stage};
use super::wire::Job;
use super::{make, words, Busy, Place, Said, Skills};
use crate::kit::form::Field;
use crate::kit::read::From;
use crate::BrainApp;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A job's outcome, with its number (or the search's round).
pub(crate) struct Done {
    job: u64,
    what: What,
}

enum What {
    Searched { catalog: usize, found: Result<Vec<Entry>, String> },
    Previewed(Result<Preview, String>),
    Fetched(Result<(Arc<Stage>, Vec<Found>, Fetch), String>),
    Packed(Result<Pack, String>),
    Placed(Result<String, String>, Place),
    Created(Result<(String, PathBuf), String>),
    Removed(Result<String, String>),
}

/// How a fetched source is installed: where to, chosen when it was asked
/// (the chat shown may change while it is fetched), and whether it is
/// somebody else's.
#[derive(Debug, Clone)]
pub(crate) struct Fetch {
    pub place: Place,
    to: PathBuf,
    origin: String,
    foreign: bool,
}

/// A skill staged and ready for the gate.
struct Pack {
    stage: Arc<Stage>,
    dir: PathBuf,
    name: String,
    how: Fetch,
}

impl BrainApp {
    fn sk(&mut self) -> &mut Skills {
        &mut self.projects.kit.skills
    }

    /// Run `work` on a thread of its own as job `busy` (none for a search).
    fn spawn(&mut self, busy: Option<Busy>, work: impl FnOnce(&Job) -> What + Send + 'static) -> u64 {
        let s = &mut self.projects.kit.skills;
        if busy.is_some() {
            s.job += 1;
            s.busy = busy;
            s.said = None;
        }
        let job = s.job_with(&s.cancel);
        let (tx, wake, n) = (s.tx.clone(), self.wake.clone(), s.job);
        // A job of the window's: counted until its outcome is sent and the window woken.
        let spawned = nova_jobs::spawn("nova-brain-skill", wake, move || {
            let what = work(&job);
            let _ = tx.send(Done { job: n, what });
        });
        if let Err(err) = spawned {
            let s = self.sk();
            s.busy = None;
            s.said = Some(Said::Failed(err.to_string()));
        }
        n
    }

    /// The folder `place`'s skills are in, for the shown chat.
    fn skills_dir(&self, place: Place) -> Result<PathBuf, String> {
        match place {
            Place::Mine => self.projects.kit.skills.wiring.home.clone().map(|h| h.join("skills")).ok_or_else(|| words::failed().to_string()),
            Place::Project => {
                let folder = self.session_folder();
                if folder.is_empty() || crate::remote::of(&folder).is_some() {
                    return Err(words::not_there(&folder));
                }
                Ok(Path::new(&folder).join(".claude/skills"))
            }
        }
    }

    /// The tab's search typed: the catalogs are asked, all at once.
    pub fn search_skills(&mut self) {
        let query = self.projects.kit.form.text(Field::Search).trim().to_string();
        let home = self.projects.kit.skills.wiring.home.clone();
        let s = self.sk();
        s.round += 1;
        s.preview = None;
        s.said = None;
        s.failed.clear();
        s.query = query.clone();
        if query.is_empty() {
            s.answers.clear();
            s.results.clear();
            return;
        }
        let catalogs = s.catalogs.get_or_insert_with(|| Arc::new(catalog::all(home.as_deref()))).clone();
        s.answers = vec![None; catalogs.len()];
        let round = s.round;
        for i in 0..catalogs.len() {
            let (all, query) = (catalogs.clone(), query.clone());
            let s = &mut self.projects.kit.skills;
            // The page's searches stop with the page, not with a job's «Отмена».
            let job = s.job_with(&s.page);
            let (tx, wake) = (s.tx.clone(), self.wake.clone());
            let spawned = nova_jobs::spawn("nova-brain-skill-find", wake, move || {
                let found = job.with(|cx| all[i].search(&query, cx));
                let _ = tx.send(Done { job: round, what: What::Searched { catalog: i, found } });
            });
            if let Err(err) = spawned {
                let s = self.sk();
                s.answers[i] = Some(Vec::new());
                s.failed.push((catalogs[i].name().to_string(), err.to_string()));
            }
        }
    }

    /// Look at the search's result `key` ([`Entry::key`]: the list
    /// reorders as catalogs answer): its `SKILL.md` and files.
    pub fn preview_skill(&mut self, key: &str) {
        let Some(entry) = self.projects.kit.skills.results.iter().find(|e| e.key() == key).cloned() else { return };
        if self.projects.kit.skills.busy.is_some() {
            return;
        }
        self.projects.kit.scroll = 0.0;
        self.spawn(Some(Busy::Looking(entry.name.clone())), move |job| What::Previewed(job.with(|cx| catalog::preview(&entry, cx))));
    }

    /// «Создать» of «Новый навык»: the name typed, in `place`.
    pub fn new_skill(&mut self, place: Place) {
        let name = super::front::slug(self.projects.kit.form.text(Field::SkillName));
        if self.projects.kit.skills.busy.is_some() {
            return;
        }
        if !super::front::valid(&name) {
            self.sk().said = Some(Said::Failed(words::bad_name().into()));
            return;
        }
        let dir = match self.skills_dir(place) {
            Ok(d) => d,
            Err(e) => return self.sk().said = Some(Said::Failed(e)),
        };
        self.spawn(Some(Busy::Creating(name.clone())), move |_| {
            What::Created(make::create(&dir, &name).map(|file| (name, file)).map_err(not_placed))
        });
    }

    /// «Установить» of «Установить навык»: from what was typed, to `place`.
    pub fn install_skill(&mut self, place: Place) {
        let text = self.projects.kit.form.text(Field::SkillSource).to_string();
        if self.projects.kit.skills.busy.is_some() {
            return;
        }
        let folder = self.session_folder();
        let to = match self.skills_dir(place) {
            Ok(d) => d,
            Err(e) => return self.sk().said = Some(Said::Failed(e)),
        };
        self.sk().back();
        self.spawn(Some(Busy::Fetching(text.trim().to_string())), move |job| {
            let fetched = (|| {
                let is_dir = |p: &Path| std::fs::metadata(p).ok().map(|m| m.is_dir());
                let src = source::parse(&text, Path::new(&folder), &is_dir)?;
                let foreign = !matches!(&src, Source::Folder(d) if own(d, &folder));
                let stage = Arc::new(Stage::new(&job.stage).map_err(|e| e.to_string())?);
                let root = stage::fetch(&src, &stage, &job.cancel)?;
                let mut found = stage::skills(&root);
                let want = match &src {
                    Source::Git(g) => g.skill.clone(),
                    _ => None,
                };
                if let Some(want) = want {
                    found.retain(|f| f.name == want);
                    if found.is_empty() {
                        return Err(words::no_such_skill(&want, &src.origin()));
                    }
                }
                if found.is_empty() {
                    return Err(words::no_skill_in(&src.origin()));
                }
                Ok((stage, found, Fetch { place, to, origin: src.origin(), foreign }))
            })();
            What::Fetched(fetched)
        });
    }

    /// «Установить» on choice `i` of a source with several skills.
    pub fn install_choice(&mut self, i: usize) {
        let s = &self.projects.kit.skills;
        let (Some(found), Some(how), Some(stage)) = (s.choices.get(i).cloned(), s.choice.clone(), s.stage.clone()) else { return };
        if s.busy.is_some() {
            return;
        }
        self.pack(found, stage, how);
    }

    /// «В проект» or «Мне» on a preview: its skill fetched and checked.
    pub fn install_preview(&mut self, place: Place) {
        let Some(p) = self.projects.kit.skills.preview.clone() else { return };
        if self.projects.kit.skills.busy.is_some() {
            return;
        }
        let to = match self.skills_dir(place) {
            Ok(d) => d,
            Err(e) => return self.sk().said = Some(Said::Failed(e)),
        };
        self.spawn(Some(Busy::Fetching(p.entry.name.clone())), move |job| {
            let packed = (|| {
                let stage = Arc::new(Stage::new(&job.stage).map_err(|e| e.to_string())?);
                let dir = job.with(|cx| catalog::fetch(&p.at, &stage, cx))?;
                // Its name as its own folder says it, never the catalog's word for it.
                let Some(name) = stage::skills(&dir).into_iter().next().map(|f| f.name) else {
                    return Err(words::no_skill_in(&p.entry.name));
                };
                let origin = match &p.at {
                    catalog::At::Github { repo, dir } => format!("{} · github.com/{repo}/{dir}", p.entry.catalog),
                    catalog::At::Named { repo, id } => format!("{} · {repo}@{id}", p.entry.catalog),
                    catalog::At::Disk(d) => format!("{} · {}", p.entry.catalog, nova_paths::xdg::tilde(d)),
                };
                Ok(Pack { stage, dir, name, how: Fetch { place, to, origin, foreign: true } })
            })();
            What::Packed(packed)
        });
    }

    /// Stage `found` as its package, for the gate.
    fn pack(&mut self, found: Found, stage: Arc<Stage>, how: Fetch) {
        self.spawn(Some(Busy::Installing(found.name.clone())), move |_| {
            What::Packed(stage::pack(&found.dir, &stage).map(|dir| Pack { stage, dir, name: found.name, how }))
        });
    }

    /// A packed skill: through the gate when it is somebody else's, then placed.
    fn admit(&mut self, p: Pack) {
        self.sk().stage = Some(p.stage.clone());
        let Pack { stage, dir, name, how } = p;
        let (place, to) = (how.place, how.to.clone());
        // What the gate checked stays on disk until it is placed: the stage goes with it.
        let then: crate::kit::gate::Then = {
            let (dir, name) = (dir.clone(), name.clone());
            Box::new(move |app: &mut BrainApp| app.place(dir, to, name, place, stage))
        };
        if how.foreign {
            let package = nova_vet::Package { root: dir, kind: nova_vet::Kind::Skill, name, origin: how.origin };
            self.guard(package, then);
        } else {
            then(self);
        }
    }

    /// Copy the package in `dir` to `to/<name>`.
    fn place(&mut self, dir: PathBuf, to: PathBuf, name: String, place: Place, stage: Arc<Stage>) {
        self.spawn(Some(Busy::Installing(name.clone())), move |_| {
            let placed = stage::place(&dir, &to, &name).map(|_| name).map_err(not_placed);
            drop(stage);
            What::Placed(placed, place)
        });
    }

    /// «Удалить» on a skill: asked to be confirmed first.
    pub fn ask_remove_skill(&mut self, path: PathBuf) {
        let s = self.sk();
        s.removing = Some(path);
        s.said = None;
    }

    /// «Нет»: the skill stays.
    pub fn keep_skill(&mut self) {
        self.sk().removing = None;
    }

    /// «Удалить» confirmed: the skill's folder (a command's file) to the
    /// trash — only the project's and the user's own.
    pub fn remove_skill(&mut self) {
        let Some(path) = self.sk().removing.take() else { return };
        let item = self.kit().and_then(|f| f.skills.iter().find(|s| s.path.as_ref() == Some(&path))).cloned();
        let Some(item) = item.filter(|i| matches!(i.from, From::Project | From::Mine)) else {
            return self.sk().said = Some(Said::Failed(words::not_removable().into()));
        };
        let target = if path.file_name().is_some_and(|n| n == "SKILL.md") { path.parent().unwrap_or(&path).to_path_buf() } else { path.clone() };
        let (name, trash) = (item.name.clone(), self.projects.kit.skills.wiring.trash);
        self.spawn(Some(Busy::Removing(name.clone())), move |_| What::Removed(trash(&target).map(|()| name)));
    }

    /// «Отмена» of the job running.
    pub fn cancel_skill_job(&mut self) {
        self.sk().cancel();
    }

    /// Take in the jobs' outcomes; true when any came.
    pub(crate) fn take_skills(&mut self) -> bool {
        let mut changed = false;
        while let Ok(done) = self.projects.kit.skills.rx.try_recv() {
            changed |= self.took(done);
        }
        changed
    }

    fn took(&mut self, Done { job, what }: Done) -> bool {
        let s = self.sk();
        if let What::Searched { catalog, found } = what {
            if job != s.round {
                return false;
            }
            match found {
                Ok(found) => s.answers[catalog] = Some(found),
                Err(err) => {
                    s.answers[catalog] = Some(Vec::new());
                    let name = s.catalogs.as_ref().map(|c| c[catalog].name().to_string()).unwrap_or_default();
                    s.failed.push((name, err));
                }
            }
            s.merge();
            return true;
        }
        if job != s.job {
            return false;
        }
        s.busy = None;
        match what {
            What::Searched { .. } => {}
            What::Previewed(Ok(p)) => s.preview = Some(p),
            What::Fetched(Ok((stage, found, how))) => {
                s.stage = Some(stage.clone());
                if let [one] = found.as_slice() {
                    let one = one.clone();
                    self.pack(one, stage, how);
                } else {
                    s.choice = Some(how);
                    s.choices = found;
                }
            }
            What::Packed(Ok(p)) => {
                s.choices.clear();
                s.choice = None;
                self.admit(p);
            }
            What::Placed(Ok(name), place) => {
                s.stage = None;
                s.preview = None;
                s.form = super::Form::None;
                s.said = Some(Said::Installed(name, place));
                self.projects.kit.form.clear(Field::SkillSource);
                self.read_kit();
            }
            What::Created(Ok((name, file))) => {
                s.said = Some(Said::Created(name));
                s.open = Some(file);
                s.form = super::Form::None;
                self.projects.kit.form.clear(Field::SkillName);
                self.read_kit();
            }
            What::Removed(Ok(name)) => {
                s.said = Some(Said::Removed(name));
                self.read_kit();
            }
            What::Previewed(Err(e)) | What::Fetched(Err(e)) | What::Packed(Err(e)) => {
                s.said = Some(Said::Failed(e));
                s.stage = None;
            }
            What::Placed(Err(e), _) | What::Created(Err(e)) | What::Removed(Err(e)) => {
                s.said = Some(Said::Failed(e));
                s.stage = None;
            }
        }
        true
    }
}

/// Is `dir` in the chat's `folder` — the person's own, not somebody else's?
/// As the disk resolves both (`..`, links), not by their names.
fn own(dir: &Path, folder: &str) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    !folder.is_empty() && real(dir).zip(real(Path::new(folder))).is_some_and(|(d, f)| d.starts_with(f))
}

/// A skill not placed, in words.
fn not_placed(e: NotPlaced) -> String {
    match e {
        NotPlaced::Taken(at) => {
            let name = at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            words::taken(&name, &nova_paths::xdg::tilde(&at))
        }
        NotPlaced::Failed(why) => why,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_is_the_chat_s_own_only_as_the_disk_resolves_it() {
        let d = super::super::stage::tests::tmp("own");
        std::fs::create_dir_all(d.join("project/skill")).unwrap();
        std::fs::create_dir_all(d.join("evil")).unwrap();
        std::os::unix::fs::symlink(d.join("evil"), d.join("project/link")).unwrap();
        let folder = d.join("project").to_string_lossy().into_owned();
        assert!(super::own(&d.join("project/skill"), &folder));
        assert!(!super::own(&d.join("project/../evil"), &folder), "`..` leads out: through the gate");
        assert!(!super::own(&d.join("project/link"), &folder), "a link leads out: through the gate");
        assert!(!super::own(&d.join("project/skill"), ""));
        let _ = std::fs::remove_dir_all(&d);
    }
}
